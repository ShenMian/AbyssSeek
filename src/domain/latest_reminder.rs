use jiff::{Timestamp, ZonedDateTime, civil::Weekday, tz::TimeZone};
use nsh_core::platform::Locale;

use super::settings::Settings;

fn weekday_name(weekday: Weekday, locale: Locale) -> String {
    let key = match weekday {
        Weekday::Monday => "weekday.monday",
        Weekday::Tuesday => "weekday.tuesday",
        Weekday::Wednesday => "weekday.wednesday",
        Weekday::Thursday => "weekday.thursday",
        Weekday::Friday => "weekday.friday",
        Weekday::Saturday => "weekday.saturday",
        Weekday::Sunday => "weekday.sunday",
    };
    crate::translate(locale, key)
}

pub fn local_zoned(ms: i64) -> ZonedDateTime {
    Timestamp::from_millisecond(ms)
        .map(|timestamp| timestamp.to_zoned_datetime(TimeZone::system()))
        .unwrap_or_else(|_| ZonedDateTime::now())
}

/// Whole calendar days elapsed from `ts_ms` to `now_ms` in the local time zone
/// (DST-safe: spring-forward 23h days and fall-back 25h days both count as 1 day).
pub fn local_calendar_day_diff(now_ms: i64, ts_ms: i64) -> i64 {
    let now_date = local_zoned(now_ms).date();
    let ts_date = local_zoned(ts_ms).date();
    now_date
        .since(ts_date)
        .map(|span| i64::from(span.get_days()))
        .unwrap_or(0)
}

/// The five-part reminder snapshot inserted before a user turn.
pub fn create_latest_reminder(settings: &Settings, now: i64) -> String {
    let zoned = local_zoned(now);
    let date = format!("{:04}-{:02}-{:02}", zoned.year(), zoned.month(), zoned.day());
    [
        date,
        weekday_name(zoned.weekday(), settings.locale),
        super::location::location_input_text(settings.location.as_ref(), settings.locale),
        "Web".to_owned(),
        crate::translate(settings.locale, "latest.reminder.language"),
    ]
    .join(",")
}

pub fn format_local_date(now: i64) -> String {
    let zoned = local_zoned(now);
    format!("{:04}-{:02}-{:02}", zoned.year(), zoned.month(), zoned.day())
}

pub fn month_key(now: i64) -> String {
    let zoned = local_zoned(now);
    format!("{:04}-{:02}", zoned.year(), zoned.month())
}

#[cfg(test)]
pub fn start_of_local_day(now: i64) -> i64 {
    let Ok(timestamp) = Timestamp::from_millisecond(now) else {
        return now;
    };
    let zoned = timestamp.to_zoned_datetime(TimeZone::system());
    zoned
        .start_of_day()
        .map(|start| start.timestamp().as_millisecond())
        .unwrap_or(now)
}

pub fn timestamp_string(ms: i64) -> String {
    let Ok(timestamp) = Timestamp::from_millisecond(ms) else {
        return "1970-01-01T00:00:00.000Z".to_owned();
    };
    timestamp.to_string()
}

pub fn parse_timestamp(value: &str) -> Option<i64> {
    value
        .parse::<Timestamp>()
        .ok()
        .map(|timestamp| timestamp.as_millisecond())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::settings::{Settings, zh_cn};

    #[test]
    fn reminder_has_five_parts() {
        let settings = Settings::defaults(zh_cn());
        let reminder = create_latest_reminder(&settings, 0);
        let parts: Vec<&str> = reminder.split(',').collect();
        assert_eq!(parts.len(), 5);
        assert_eq!(parts[3], "Web");
        assert_eq!(parts[4], "中文");
    }

    #[test]
    fn round_trips_timestamps_and_handles_invalid_values() {
        let ms = 1_700_000_000_123_i64;
        assert_eq!(parse_timestamp(&timestamp_string(ms)), Some(ms));
        assert!(timestamp_string(0).starts_with("1970-01-01T00:00:00"));
        assert_eq!(
            timestamp_string(i64::MIN),
            "1970-01-01T00:00:00.000Z"
        );
        assert_eq!(parse_timestamp("not a timestamp"), None);
        assert_eq!(parse_timestamp(""), None);
    }

    #[test]
    fn formats_local_dates_and_start_of_day() {
        let now = 1_700_000_000_123_i64;
        let date = format_local_date(now);
        assert_eq!(date.len(), 10);
        assert_eq!(&date[4..5], "-");
        assert_eq!(&date[7..8], "-");
        assert_eq!(month_key(now), date[..7]);
        let start = start_of_local_day(now);
        assert!(start <= now);
        assert!(now - start < 86_400_000);
        assert_eq!(format_local_date(start), date);
        assert_eq!(start_of_local_day(i64::MIN), i64::MIN);
    }

    #[test]
    fn creates_reminder_with_location_and_weekday() {
        let mut settings = Settings::defaults(zh_cn());
        settings.location = Some(crate::domain::settings::UserLocation {
            region: "CN".into(),
            province: Some("110000".into()),
            city: Some("110100".into()),
        });
        let now = 1_700_000_000_000_i64;
        let reminder = create_latest_reminder(&settings, now);
        let parts: Vec<&str> = reminder.split(',').collect();
        assert_eq!(parts.len(), 5);
        assert_eq!(parts[0], format_local_date(now));
        assert!(!parts[1].is_empty());
        assert_ne!(parts[1], "weekday.monday");
        assert_eq!(
            parts[2],
            crate::translate(zh_cn(), "location.city.110100")
        );
        assert_eq!(parts[3], "Web");
        assert_eq!(
            parts[4],
            crate::translate(zh_cn(), "latest.reminder.language")
        );

        let mut english = Settings::defaults(Locale::EN_US);
        english.location = None;
        let reminder = create_latest_reminder(&english, now);
        let parts: Vec<&str> = reminder.split(',').collect();
        assert_eq!(parts.len(), 5);
        assert_eq!(parts[2], "");
        assert_eq!(
            parts[4],
            crate::translate(Locale::EN_US, "latest.reminder.language")
        );
    }
}
