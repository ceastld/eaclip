//! The gallery stores the confirmed choice separately from the open picker.
//! A relative preset is re-evaluated on entry, never during ordinary painting.
use chrono::{DateTime, Datelike, Local, Months, NaiveDate, NaiveTime, TimeZone, Utc};
use cliphost_core::{clip_filter, i18n::tr};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Creation time in [start, end). Both bounds are optional.
pub(super) type TimeRange = (Option<SystemTime>, Option<SystemTime>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Preset {
    Today,
    Last(u32),
    All,
}

impl Preset {
    pub(super) const ALL: [Self; 7] = [
        Self::Today,
        Self::Last(1),
        Self::Last(2),
        Self::Last(7),
        Self::Last(14),
        Self::Last(30),
        Self::All,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Today => tr("今天", "Today"),
            Self::Last(1) => tr("24 小时", "24h"),
            Self::Last(2) => tr("2 天", "2d"),
            Self::Last(7) => tr("7 天", "7d"),
            Self::Last(14) => tr("14 天", "14d"),
            Self::Last(30) => tr("30 天", "30d"),
            Self::Last(_) => tr("最近", "Recent"),
            Self::All => tr("全部", "All"),
        }
    }

    pub(super) fn code(self) -> i32 {
        match self {
            Self::Today => -2,
            Self::Last(days) => days as i32,
            Self::All => 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Endpoint {
    Start,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum DateFilter {
    Preset(Preset),
    Custom { range: TimeRange, follow_now: bool },
}

impl Default for DateFilter {
    fn default() -> Self {
        Self::Preset(Preset::All)
    }
}

impl DateFilter {
    pub(super) fn is_active(&self) -> bool {
        *self != Self::default()
    }

    pub(super) fn code(&self) -> i32 {
        match self {
            Self::Preset(preset) => preset.code(),
            Self::Custom { .. } => -1,
        }
    }

    pub(super) fn range(&self) -> TimeRange {
        self.range_at(Utc::now())
    }

    fn range_at(&self, now: DateTime<Utc>) -> TimeRange {
        match *self {
            Self::Preset(Preset::All) => (None, None),
            Self::Preset(Preset::Today) => {
                let today = now.with_timezone(&Local).date_naive();
                let start = day_start(today);
                let end = today.succ_opt().and_then(day_start);
                (start.map(Into::into), end.map(Into::into))
            }
            Self::Preset(Preset::Last(days)) => {
                // Keep the clipboard's rolling 24-hour presets. The two-week
                // shortcut is specific to the gallery.
                let start = match days {
                    14 => Some(now - chrono::Duration::weeks(2)),
                    _ => clip_filter::recent_start(days as i32, now),
                };
                (start.map(Into::into), None)
            }
            Self::Custom { range, .. } => range,
        }
    }

    pub(super) fn draft(&self) -> DateDraft {
        let now = Utc::now();
        let (start, end) = self.range_at(now);
        let (preset, follow_now) = match *self {
            Self::Preset(preset) => (Some(preset), false),
            Self::Custom { follow_now, .. } => (None, follow_now),
        };
        let end = if follow_now || matches!(preset, Some(Preset::Last(_))) {
            Some(now.into())
        } else {
            end.and_then(|t| t.checked_sub(Duration::from_secs(1)))
        };
        let fields = |stamp: Option<SystemTime>| {
            stamp
                .map(|t| {
                    let local = DateTime::<Local>::from(t);
                    [
                        local.format("%Y-%m-%d").to_string(),
                        local.format("%H:%M").to_string(),
                    ]
                })
                .unwrap_or_default()
        };
        let [first, from] = fields(start);
        let [last, to] = fields(end);
        let anchor = start
            .or(end)
            .map(DateTime::<Local>::from)
            .unwrap_or_else(|| now.with_timezone(&Local));
        DateDraft {
            fields: [first, from, last, to],
            active: Endpoint::Start,
            month: month_start(anchor.date_naive()),
            follow_now,
            preset,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct DateDraft {
    /// Start date, start time, end date, end time.
    pub fields: [String; 4],
    pub active: Endpoint,
    pub month: NaiveDate,
    pub follow_now: bool,
    pub preset: Option<Preset>,
}

impl DateDraft {
    pub(super) fn select_preset(&mut self, preset: Preset) {
        *self = DateFilter::Preset(preset).draft();
    }

    pub(super) fn dates(&self) -> [Option<NaiveDate>; 2] {
        let end = if self.follow_now {
            Some(Local::now().date_naive())
        } else {
            parse_date(&self.fields[2])
        };
        [parse_date(&self.fields[0]), end]
    }

    /// A stable six-week grid including adjacent months, Sunday first.
    pub(super) fn days(&self) -> [NaiveDate; 42] {
        let offset = i64::from(self.month.weekday().num_days_from_sunday());
        std::array::from_fn(|i| self.month + chrono::Duration::days(i as i64 - offset))
    }

    pub(super) fn shift_month(&mut self, delta: i32) {
        let months = Months::new(delta.unsigned_abs());
        let next = if delta < 0 {
            self.month.checked_sub_months(months)
        } else {
            self.month.checked_add_months(months)
        };
        if let Some(next) = next.filter(|day| (1..=9999).contains(&day.year())) {
            self.month = next;
        }
    }

    pub(super) fn set_active(&mut self, endpoint: Endpoint) {
        if endpoint == Endpoint::End && self.follow_now {
            return;
        }
        self.active = endpoint;
        let index = if endpoint == Endpoint::Start { 0 } else { 2 };
        if let Some(date) = parse_date(&self.fields[index]) {
            self.month = month_start(date);
        }
    }

    pub(super) fn edit(&mut self, index: usize, text: String) {
        if index >= self.fields.len()
            || (index >= 2 && self.follow_now)
            || self.fields[index] == text
        {
            return;
        }
        self.preset = None;
        self.fields[index] = text;
        self.set_active(if index < 2 {
            Endpoint::Start
        } else {
            Endpoint::End
        });
    }

    pub(super) fn select_day(&mut self, day: NaiveDate) {
        if !(1..=9999).contains(&day.year()) {
            return;
        }
        self.preset = None;
        self.month = month_start(day);
        let [start, end] = self.dates();
        let date = day.to_string();
        if self.active == Endpoint::Start {
            self.fields[0] = date.clone();
            if self.fields[1].is_empty() {
                self.fields[1] = "00:00".into();
            }
            if !self.follow_now {
                // One click from All selects one whole day. A second click
                // extends it without requiring another trip to the input.
                if end.is_none_or(|last| day > last) {
                    self.fields[2] = date;
                    self.fields[3] = "23:59".into();
                }
                self.active = Endpoint::End;
            }
        } else {
            if let Some(first) = start.filter(|first| day < *first) {
                self.fields[0] = date;
                self.fields[2] = first.to_string();
            } else {
                self.fields[2] = date;
            }
            if self.fields[3].is_empty() {
                self.fields[3] = "23:59".into();
            }
            self.active = Endpoint::Start;
        }
    }

    pub(super) fn toggle_follow(&mut self) {
        self.follow_now = !self.follow_now;
        self.preset = None;
        if self.follow_now {
            self.active = Endpoint::Start;
        }
    }

    pub(super) fn confirm(&self) -> Result<DateFilter, &'static str> {
        if let Some(preset) = self.preset {
            return Ok(DateFilter::Preset(preset));
        }
        let start = boundary(&self.fields[0], &self.fields[1], false)?;
        let end = if self.follow_now {
            // No fixed upper bound. Fresh captures should match immediately.
            None
        } else {
            boundary(&self.fields[2], &self.fields[3], true)?
        };
        if start.is_none() && end.is_none() {
            return Err(tr("请先选择日期", "Choose a date first"));
        }
        if self.follow_now && start.is_some_and(|s| s > SystemTime::now()) {
            return Err(tr(
                "开始时间不能晚于当前时间",
                "Start time cannot be in the future",
            ));
        }
        if matches!((start, end), (Some(a), Some(b)) if a >= b) {
            return Err(tr(
                "结束时间不能早于开始时间",
                "End time must be on or after start",
            ));
        }
        Ok(DateFilter::Custom {
            range: (start, end),
            follow_now: self.follow_now,
        })
    }
}

fn month_start(day: NaiveDate) -> NaiveDate {
    day.with_day(1).unwrap()
}

// A transition at midnight can skip 00:00 or even a whole calendar day.
// A missing boundary must not turn "Today" into an unbounded query.
fn day_start(day: NaiveDate) -> Option<DateTime<Utc>> {
    clip_filter::local_day_start(day).or_else(|| {
        let midnight = day.and_time(NaiveTime::MIN);
        (1..=1440).find_map(|minute| {
            let time = midnight + chrono::Duration::minutes(minute);
            Local
                .from_local_datetime(&time)
                .earliest()
                .map(|t| t.to_utc())
        })
    })
}

fn parse_date(text: &str) -> Option<NaiveDate> {
    let text = text.trim();
    let date = NaiveDate::parse_from_str(text, "%Y-%m-%d").ok()?;
    (date.year() > 0 && text.len() == 10 && date.to_string() == text).then_some(date)
}

fn boundary(date: &str, time: &str, end: bool) -> Result<Option<SystemTime>, &'static str> {
    let time = time.trim();
    if date.trim().is_empty() && time.is_empty() {
        return Ok(None);
    }
    let day = parse_date(date).ok_or(tr(
        "请填写有效日期 YYYY-MM-DD",
        "Enter a valid date (YYYY-MM-DD)",
    ))?;
    let time = if !time.is_empty() {
        time
    } else if end {
        "23:59"
    } else {
        "00:00"
    };
    let invalid = tr("请填写有效时间 HH:MM", "Enter a valid time (HH:MM)");
    let clock = NaiveTime::parse_from_str(time, "%H:%M").map_err(|_| invalid)?;
    if time.len() != 5 || clock.format("%H:%M").to_string() != time {
        return Err(invalid);
    }
    let local = Local.from_local_datetime(&day.and_time(clock));
    // During a repeated hour, include both occurrences of the requested minute.
    let instant = if end {
        local.latest()
    } else {
        local.earliest()
    }
    .ok_or(tr("此本地时间不存在", "This local time does not exist"))?;
    let seconds = instant.timestamp() + if end { 60 } else { 0 };
    // Typed dates can predate the Windows SystemTime epoch.
    let offset = Duration::from_secs(seconds.unsigned_abs());
    let time = if seconds < 0 {
        UNIX_EPOCH.checked_sub(offset)
    } else {
        UNIX_EPOCH.checked_add(offset)
    };
    time.map(Some)
        .ok_or(tr("日期超出支持范围", "Date out of range"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(month: u32, date: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(2024, month, date).unwrap()
    }

    fn local(month: u32, date: u32, hour: u32, minute: u32) -> Option<SystemTime> {
        Some(
            Local
                .with_ymd_and_hms(2024, month, date, hour, minute, 0)
                .unwrap()
                .into(),
        )
    }

    #[test]
    fn calendar_has_six_sunday_first_weeks_and_crosses_years() {
        let mut draft = DateFilter::default().draft();
        draft.month = day(2, 1);
        let weeks = draft.days();
        assert_eq!(weeks[0], day(1, 28));
        assert_eq!(weeks[32], day(2, 29));
        assert_eq!(weeks[41], day(3, 9));
        draft.shift_month(-2);
        assert_eq!(draft.month.to_string(), "2023-12-01");
        draft.shift_month(1);
        assert_eq!(draft.month, day(1, 1));
        assert_eq!(draft.confirm(), Ok(DateFilter::default()));
    }

    #[test]
    fn calendar_selects_whole_days_in_either_click_order() {
        let mut draft = DateFilter::default().draft();
        draft.select_day(day(2, 29));
        assert_eq!(draft.active, Endpoint::End);
        assert_eq!(
            draft.confirm().unwrap().range(),
            (local(2, 29, 0, 0), local(3, 1, 0, 0))
        );
        draft.select_day(day(2, 28));
        assert_eq!(draft.dates(), [Some(day(2, 28)), Some(day(2, 29))]);
        draft.set_active(Endpoint::End);
        draft.select_day(day(3, 1));
        assert_eq!(
            draft.confirm().unwrap().range(),
            (local(2, 28, 0, 0), local(3, 2, 0, 0))
        );
        assert_eq!(draft.month, day(3, 1));
        draft.set_active(Endpoint::Start);
        assert_eq!(draft.month, day(2, 1));
    }

    #[test]
    fn typed_dates_support_open_bounds_and_include_the_last_minute() {
        let mut draft = DateFilter::default().draft();
        draft.edit(2, " 2024-02-29 ".into());
        assert_eq!(draft.confirm().unwrap().range(), (None, local(3, 1, 0, 0)));
        draft.edit(0, "2024-02-29".into());
        draft.edit(1, "14:30".into());
        draft.edit(3, "14:30".into());
        let filter = draft.confirm().unwrap();
        assert_eq!(filter.range(), (local(2, 29, 14, 30), local(2, 29, 14, 31)));
        assert_eq!(filter.draft().confirm().unwrap(), filter);
        draft.edit(2, String::new());
        draft.edit(3, String::new());
        assert_eq!(
            draft.confirm().unwrap().range(),
            (local(2, 29, 14, 30), None)
        );
    }

    #[test]
    fn invalid_or_reversed_inputs_do_not_replace_a_confirmed_preset() {
        let filter = DateFilter::Preset(Preset::Last(7));
        let mut draft = filter.draft();
        for date in ["", "2026-10-1", "2026-02-29", "yesterday"] {
            draft.edit(0, date.into());
            assert!(draft.confirm().is_err());
        }
        draft.edit(0, "2024-02-29".into());
        draft.edit(2, "2024-02-29".into());
        draft.edit(3, "20:15".into());
        for clock in ["9:30", "09:60", "24:00", "20:16"] {
            draft.edit(1, clock.into());
            assert!(draft.confirm().is_err());
        }
        draft.edit(1, "08:05".into());
        draft.edit(2, "2024-02-28".into());
        assert!(draft.confirm().is_err());
        assert_eq!(filter.draft().confirm().unwrap().code(), 7);
    }

    #[test]
    fn today_uses_calendar_boundaries_and_recent_days_roll() {
        let now = Local
            .with_ymd_and_hms(2024, 2, 29, 12, 1, 2)
            .unwrap()
            .to_utc();
        let mut draft = DateFilter::default().draft();
        draft.select_preset(Preset::Today);
        assert_eq!(
            draft.confirm().unwrap().range_at(now),
            (local(2, 29, 0, 0), local(3, 1, 0, 0))
        );
        for days in [1, 2, 7, 14, 30] {
            draft.select_preset(Preset::Last(days));
            let filter = draft.confirm().unwrap();
            assert_eq!(
                filter.range_at(now),
                (
                    Some(SystemTime::from(now) - Duration::from_secs(u64::from(days) * 86400)),
                    None
                )
            );
        }
        draft.select_preset(Preset::All);
        assert!(!draft.confirm().unwrap().is_active());
        assert_eq!(draft.confirm().unwrap().range(), (None, None));
    }

    #[test]
    fn following_now_keeps_the_selected_start_and_accepts_new_captures() {
        let mut draft = DateFilter::default().draft();
        draft.select_day(day(2, 29));
        let original = draft.confirm().unwrap();
        draft.toggle_follow();
        draft.toggle_follow();
        assert_eq!(draft.confirm().unwrap(), original);
        draft.toggle_follow();
        let applied = draft.confirm().unwrap();
        assert_eq!(applied.range(), (local(2, 29, 0, 0), None));
        let mut reopened = applied.draft();
        assert!(reopened.follow_now);
        reopened.edit(2, "2024-03-02".into());
        assert_eq!(reopened.confirm().unwrap(), applied);
        reopened.toggle_follow();
        assert!(reopened.confirm().unwrap().range().1.is_some());
        reopened.toggle_follow();
        reopened.edit(0, "2099-02-01".into());
        assert!(reopened.confirm().is_err());
    }
}
