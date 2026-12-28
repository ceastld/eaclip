//! Log repeated failures independently for each operation and resource.
//! Reporting never changes when the operation itself is retried.
use std::time::{Duration, Instant};

const REMINDER_INTERVAL: Duration = Duration::from_secs(60 * 60);

#[derive(Clone, Debug, Default)]
pub struct RetryLog {
    last: Option<Failure>,
}

#[derive(Clone, Debug)]
struct Failure {
    message: String,
    reported: Instant,
    attempts: u64,
}

impl RetryLog {
    /// Return the consecutive failure count on the first failure, on a
    /// different error, and at most once an hour for the same ongoing error.
    pub fn failure(&mut self, message: &str) -> Option<u64> {
        self.failure_at(message, Instant::now())
    }

    fn failure_at(&mut self, message: &str, now: Instant) -> Option<u64> {
        if let Some(last) = &mut self.last {
            if last.message == message {
                last.attempts = last.attempts.saturating_add(1);
                if now.saturating_duration_since(last.reported) < REMINDER_INTERVAL {
                    return None;
                }
                last.reported = now;
                return Some(last.attempts);
            }
        }
        self.last = Some(Failure {
            message: message.to_owned(),
            reported: now,
            attempts: 1,
        });
        Some(1)
    }

    /// Call only after a successful retry. Idle polls are not recoveries.
    pub fn recovered(&mut self) -> Option<u64> {
        self.last.take().map(|last| last.attempts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ten_second_retries_report_hourly_and_recover_once() {
        let start = Instant::now();
        let mut log = RetryLog::default();
        let reports: Vec<_> = (0..=720)
            .filter_map(|n| log.failure_at("10022", start + Duration::from_secs(n * 10)))
            .collect();
        assert_eq!(reports, [1, 361, 721]);
        assert_eq!(log.recovered(), Some(721));
        assert_eq!(log.recovered(), None);
        assert_eq!(log.failure("10022"), Some(1));
    }

    #[test]
    fn new_errors_are_visible_during_suppression() {
        let mut log = RetryLog::default();
        assert_eq!(log.failure("busy"), Some(1));
        assert_eq!(log.failure("busy"), None);
        assert_eq!(log.failure("denied"), Some(1));
        assert_eq!(log.failure("busy"), Some(1));
    }
}
