//! Time windows of the view counters (docs/decisions.md, "Counting views", docs/adr/0002-view-counters.md). All in UTC, all derived from one instant, so the
//! application passes plain parameters to SQL and the database never reads its own clock or time zone.

use time::{Duration, OffsetDateTime, Time, UtcOffset, util};

/// Boundaries of the rolling windows for an instant, they slide with the hour and do not restart at midnight. A window counts the hourly rows with `hour >= start`. Charts of days need `start_of_day`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Windows {
    /// Start of the current hour; also the value of `profile_view_counters.windows_hour`.
    pub hour: OffsetDateTime,
    /// 24 hours before the current hour.
    pub day_from: OffsetDateTime,
    /// 7 days before the current hour.
    pub week_from: OffsetDateTime,
    /// One calendar month before the current hour: the same hours as in `stats.json`.
    pub month_from: OffsetDateTime,
}

impl Windows {
    pub fn at(now: OffsetDateTime) -> Self {
        let hour = truncate_to_hour(now);
        Self {
            hour,
            day_from: hour - Duration::days(1),
            week_from: hour - Duration::days(7),
            month_from: series_start(hour),
        }
    }
}

/// Midnight (UTC) of the day of an instant.
pub fn start_of_day(time: OffsetDateTime) -> OffsetDateTime {
    time.to_offset(UtcOffset::UTC).replace_time(Time::MIDNIGHT)
}

/// Rounds down to a whole hour, in UTC. Zero is a valid minute, second and nanosecond, so the fallback is unreachable.
pub fn truncate_to_hour(time: OffsetDateTime) -> OffsetDateTime {
    let time = time.to_offset(UtcOffset::UTC);
    time.replace_minute(0)
        .and_then(|t| t.replace_second(0))
        .and_then(|t| t.replace_nanosecond(0))
        .unwrap_or(time)
}

/// Start of the hourly series shown by `stats.json`: one calendar month back (the day is clamped to the length of that
/// month: March 31 -> February 28).
pub fn series_start(hour: OffsetDateTime) -> OffsetDateTime {
    let date = hour.date();
    let (year, month) = match date.month() {
        time::Month::January => (date.year() - 1, time::Month::December),
        month => (date.year(), month.previous()),
    };
    let day = date.day().min(util::days_in_month(month, year));
    time::Date::from_calendar_date(year, month, day)
        .map(|date| hour.replace_date(date))
        .unwrap_or(hour)
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::{Date, Month, PrimitiveDateTime};

    fn utc(y: i32, m: u8, d: u8, h: u8, mi: u8, s: u8) -> OffsetDateTime {
        let date = Date::from_calendar_date(y, Month::try_from(m).unwrap(), d).unwrap();
        PrimitiveDateTime::new(date, Time::from_hms(h, mi, s).unwrap()).assume_utc()
    }

    #[test]
    fn windows_slide_with_the_hour() {
        let w = Windows::at(utc(2026, 12, 3, 14, 37, 59));
        assert_eq!(w.hour, utc(2026, 12, 3, 14, 0, 0));
        assert_eq!(w.day_from, utc(2026, 12, 2, 14, 0, 0));
        assert_eq!(w.week_from, utc(2026, 11, 26, 14, 0, 0));
        assert_eq!(w.month_from, utc(2026, 11, 3, 14, 0, 0));
    }

    #[test]
    fn windows_do_not_restart_at_midnight() {
        let w = Windows::at(utc(2026, 3, 1, 0, 0, 0));
        assert_eq!(w.day_from, utc(2026, 2, 28, 0, 0, 0));
        assert_eq!(w.week_from, utc(2026, 2, 22, 0, 0, 0));
        assert_eq!(w.month_from, utc(2026, 2, 1, 0, 0, 0));
    }

    #[test]
    fn the_month_is_the_widest_window_even_after_february() {
        // the queries read only the hours of the month and sum the other windows from them
        let w = Windows::at(utc(2026, 3, 31, 5, 0, 0));
        assert_eq!(w.month_from, utc(2026, 2, 28, 5, 0, 0));
        assert!(w.month_from < w.week_from && w.week_from < w.day_from && w.day_from < w.hour);
    }

    #[test]
    fn a_day_starts_at_midnight_in_utc() {
        assert_eq!(
            start_of_day(utc(2026, 12, 3, 14, 37, 59)),
            utc(2026, 12, 3, 0, 0, 0)
        );
        let in_kyiv = utc(2026, 12, 2, 23, 30, 0).to_offset(UtcOffset::from_hms(2, 0, 0).unwrap());
        assert_eq!(start_of_day(in_kyiv), utc(2026, 12, 2, 0, 0, 0));
    }

    #[test]
    fn exact_hour_is_kept() {
        let t = utc(2026, 1, 1, 0, 0, 0);
        assert_eq!(truncate_to_hour(t), t);
    }

    #[test]
    fn another_offset_is_converted_to_utc() {
        let t = utc(2026, 1, 1, 10, 30, 0).to_offset(UtcOffset::from_hms(2, 0, 0).unwrap());
        let truncated = truncate_to_hour(t);
        assert_eq!(truncated, utc(2026, 1, 1, 10, 0, 0));
        assert_eq!(truncated.offset(), UtcOffset::UTC);
    }

    #[test]
    fn series_starts_one_calendar_month_back() {
        assert_eq!(
            series_start(utc(2026, 3, 31, 5, 0, 0)),
            utc(2026, 2, 28, 5, 0, 0)
        );
        assert_eq!(
            series_start(utc(2026, 12, 3, 12, 0, 0)),
            utc(2026, 11, 3, 12, 0, 0)
        );
        assert_eq!(
            series_start(utc(2027, 1, 15, 0, 0, 0)),
            utc(2026, 12, 15, 0, 0, 0)
        );
        assert_eq!(
            series_start(utc(2028, 3, 30, 0, 0, 0)),
            utc(2028, 2, 29, 0, 0, 0)
        );
    }
}
