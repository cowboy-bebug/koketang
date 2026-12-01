use std::time::{SystemTime, UNIX_EPOCH};

use unicode_width::UnicodeWidthChar;

pub fn ago(secs: i64) -> String {
    let s = secs.max(0);
    match s {
        0..60 => "<1m".to_string(),
        60..3600 => format!("{}m", s / 60),
        3600..86_400 => format!("{}h", s / 3600),
        _ => format!("{}d", s / 86_400),
    }
}

pub fn clock_in(unix_secs: i64, tz: &jiff::tz::TimeZone) -> String {
    jiff::Timestamp::from_second(unix_secs)
        .map(|t| t.to_zoned(tz.clone()).strftime("%H:%M").to_string())
        .unwrap_or_default()
}

pub fn clock(unix_secs: i64) -> String {
    clock_in(unix_secs, &jiff::tz::TimeZone::system())
}

pub fn day_clock_in(unix_secs: i64, tz: &jiff::tz::TimeZone) -> String {
    jiff::Timestamp::from_second(unix_secs)
        .map(|t| t.to_zoned(tz.clone()).strftime("%a %H:%M").to_string())
        .unwrap_or_default()
}

pub fn day_clock(unix_secs: i64) -> String {
    day_clock_in(unix_secs, &jiff::tz::TimeZone::system())
}

pub fn truncate(s: &str, width: usize) -> String {
    if unicode_width::UnicodeWidthStr::width(s) <= width {
        return s.to_string();
    }
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for c in s.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > width - 1 {
            break;
        }
        used += w;
        out.push(c);
    }
    out.push('…');
    out
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock_shows_the_hour_and_minute_in_the_given_zone() {
        let noon_utc = 1_796_040_000;
        assert_eq!(clock_in(noon_utc, &jiff::tz::TimeZone::UTC), "12:00");
        let plus_13 = jiff::tz::TimeZone::fixed(jiff::tz::offset(13));
        assert_eq!(clock_in(noon_utc, &plus_13), "01:00");
        assert_eq!(
            clock_in(noon_utc + 5 * 60 + 59, &jiff::tz::TimeZone::UTC),
            "12:05"
        );
        assert_eq!(
            day_clock_in(noon_utc, &jiff::tz::TimeZone::UTC),
            "Mon 12:00"
        );
        assert_eq!(day_clock_in(noon_utc, &plus_13), "Tue 01:00");
    }

    #[test]
    fn ago_units() {
        assert_eq!(ago(0), "<1m");
        assert_eq!(ago(59), "<1m");
        assert_eq!(ago(60), "1m");
        assert_eq!(ago(3599), "59m");
        assert_eq!(ago(3600), "1h");
        assert_eq!(ago(86_399), "23h");
        assert_eq!(ago(86_400), "1d");
        assert_eq!(ago(-5), "<1m");
    }

    #[test]
    fn truncate_by_width() {
        assert_eq!(truncate("vet partner", 20), "vet partner");
        assert_eq!(truncate("vet partner", 6), "vet p…");
        assert_eq!(truncate("蟹鍋かにかに", 5), "蟹鍋…");
        assert_eq!(truncate("abc", 0), "");
    }
}
