//! Clock widget text, kept pure so it is testable everywhere.

use crate::config::ClockConfig;

/// Local wall-clock time as the OS reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalTime {
    pub year: u16,
    /// 1 to 12.
    pub month: u8,
    pub day: u8,
    /// 0 is Sunday.
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

/// The time line and, if enabled, the date line.
pub fn clock_lines(t: LocalTime, cfg: &ClockConfig) -> (String, Option<String>) {
    let time = if cfg.hour_24 {
        format!("{:02}:{:02}", t.hour, t.minute)
    } else {
        let h = match t.hour % 12 {
            0 => 12,
            h => h,
        };
        let ampm = if t.hour < 12 { "AM" } else { "PM" };
        format!("{h}:{:02} {ampm}", t.minute)
    };
    let date = cfg.show_date.then(|| {
        let wd = WEEKDAYS.get(t.weekday as usize).copied().unwrap_or("");
        let mo = MONTHS.get(t.month.saturating_sub(1) as usize).copied().unwrap_or("");
        format!("{wd}, {} {mo}", t.day)
    });
    (time, date)
}

/// Seconds until the minute changes, so the clock wakes once a minute.
pub fn secs_to_next_minute(t: LocalTime) -> u64 {
    60 - u64::from(t.second.min(59))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(hour: u8, minute: u8) -> LocalTime {
        LocalTime { year: 2026, month: 12, day: 14, weekday: 1, hour, minute, second: 30 }
    }

    #[test]
    fn formats_24h() {
        let (time, date) = clock_lines(t(7, 5), &ClockConfig::default());
        assert_eq!(time, "07:05");
        assert_eq!(date.as_deref(), Some("Monday, 14 December"));
    }

    #[test]
    fn formats_12h() {
        let cfg = ClockConfig { hour_24: false, show_date: false, ..Default::default() };
        assert_eq!(clock_lines(t(0, 0), &cfg), ("12:00 AM".into(), None));
        assert_eq!(clock_lines(t(12, 30), &cfg).0, "12:30 PM");
        assert_eq!(clock_lines(t(23, 59), &cfg).0, "11:59 PM");
    }

    #[test]
    fn next_minute() {
        assert_eq!(secs_to_next_minute(t(1, 1)), 30);
    }
}
