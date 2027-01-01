//! Monotonic update-check deadlines. Missed periods coalesce to one check.

use std::time::{Duration, Instant};
use tokio::sync::watch;

pub(super) const STARTUP_DELAY: Duration = Duration::from_secs(60);
pub(super) const CHECK_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const READINESS_POLL: Duration = Duration::from_millis(250);

struct CheckSchedule {
    interval: Duration,
    next: Instant,
}

impl CheckSchedule {
    fn new(start: Instant, startup_delay: Duration, interval: Duration) -> Self {
        assert!(!interval.is_zero());
        Self {
            interval,
            next: start + startup_delay,
        }
    }

    fn claim_due(&mut self, now: Instant, ready: bool) -> bool {
        if !ready || now < self.next {
            return false;
        }
        self.next = now + self.interval;
        true
    }

    fn delay(&self, now: Instant) -> Duration {
        if self.next > now {
            self.next - now
        } else {
            READINESS_POLL
        }
    }
}

/// Both callbacks run briefly on the host executor. The check callback dispatches
/// bounded network work to a worker; aborting this task stops future dispatches.
pub(super) async fn run(
    mut enabled: watch::Receiver<bool>,
    mut ready: impl FnMut() -> bool,
    mut check: impl FnMut(),
    startup_delay: Duration,
    interval: Duration,
) {
    let mut schedule = CheckSchedule::new(Instant::now(), startup_delay, interval);
    loop {
        // Disabling checks cancels the timer (including readiness retries).
        // Keep the deadline so toggling the switch cannot trigger a burst.
        let active = *enabled.borrow_and_update();
        tokio::select! {
            biased;
            changed = enabled.changed() => {
                if changed.is_err() {
                    return;
                }
            }
            _ = tokio::time::sleep(schedule.delay(Instant::now())), if active => {
                if schedule.claim_due(Instant::now(), ready()) && *enabled.borrow() {
                    check();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    };

    #[test]
    fn first_check_waits_one_minute_then_repeats_every_day() {
        let start = Instant::now();
        let mut schedule = CheckSchedule::new(start, STARTUP_DELAY, CHECK_INTERVAL);
        assert_eq!(schedule.delay(start), Duration::from_secs(60));
        assert!(!schedule.claim_due(start, true));
        let first = start + Duration::from_secs(60);
        assert!(!schedule.claim_due(first - Duration::from_millis(1), true));
        assert!(schedule.claim_due(first, true));
        assert!(!schedule.claim_due(first, true));
        let second = first + Duration::from_secs(86_400);
        assert!(!schedule.claim_due(second - Duration::from_millis(1), true));
        assert!(schedule.claim_due(second, true));
    }

    #[test]
    fn initialization_does_not_consume_startup_and_resume_does_not_burst() {
        let start = Instant::now();
        let mut schedule = CheckSchedule::new(start, STARTUP_DELAY, CHECK_INTERVAL);
        assert!(!schedule.claim_due(start, false));
        assert!(!schedule.claim_due(start + STARTUP_DELAY, false));
        assert_eq!(schedule.delay(start + STARTUP_DELAY), READINESS_POLL);
        let initialized = start + STARTUP_DELAY + Duration::from_secs(1);
        assert!(schedule.claim_due(initialized, true));
        let resumed = initialized + CHECK_INTERVAL * 4;
        assert!(schedule.claim_due(resumed, true));
        for _ in 0..5 {
            assert!(!schedule.claim_due(resumed, true));
        }
        assert_eq!(schedule.delay(resumed), CHECK_INTERVAL);
    }

    #[test]
    fn disabled_schedule_suspends_readiness_and_resumes_only_once() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let (enabled, preference) = watch::channel(false);
            let (sent, mut events) = tokio::sync::mpsc::unbounded_channel();
            let probe = sent.clone();
            let task = tokio::spawn(run(
                preference,
                move || {
                    probe.send("ready").unwrap();
                    true
                },
                move || sent.send("check").unwrap(),
                Duration::from_millis(10),
                CHECK_INTERVAL,
            ));
            tokio::task::yield_now().await;
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert!(events.try_recv().is_err());
            enabled.send(true).unwrap();
            for event in ["ready", "check"] {
                let next = tokio::time::timeout(Duration::from_secs(5), events.recv())
                    .await
                    .unwrap();
                assert_eq!(next, Some(event));
            }
            enabled.send(false).unwrap();
            drop(enabled);
            tokio::time::timeout(Duration::from_secs(5), task)
                .await
                .unwrap()
                .unwrap();
            assert!(events.try_recv().is_err());
        });
    }

    #[test]
    fn executor_waits_until_ready_and_stops_dispatching_when_aborted() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let ready = Arc::new(AtomicBool::new(false));
            let count = Arc::new(AtomicUsize::new(0));
            let (sent, mut received) = tokio::sync::mpsc::unbounded_channel();
            let ready_for_task = ready.clone();
            let count_for_task = count.clone();
            let (_enabled, preference) = watch::channel(true);
            let task = tokio::spawn(run(
                preference,
                move || ready_for_task.load(Ordering::Acquire),
                move || {
                    let _ = sent.send(count_for_task.fetch_add(1, Ordering::AcqRel));
                },
                Duration::from_millis(20),
                Duration::from_millis(20),
            ));
            tokio::task::yield_now().await;
            assert_eq!(count.load(Ordering::Acquire), 0);
            ready.store(true, Ordering::Release);
            for expected in [0, 1] {
                let event = tokio::time::timeout(Duration::from_secs(5), received.recv())
                    .await
                    .unwrap();
                assert_eq!(event, Some(expected));
            }
            task.abort();
            assert!(task.await.unwrap_err().is_cancelled());
            let stopped_count = count.load(Ordering::Acquire);
            tokio::time::sleep(Duration::from_millis(60)).await;
            assert_eq!(count.load(Ordering::Acquire), stopped_count);
        });
    }
}
