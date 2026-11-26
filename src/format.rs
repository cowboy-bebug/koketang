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
