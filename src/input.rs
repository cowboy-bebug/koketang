use std::path::Path;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_width::UnicodeWidthChar;

#[derive(Debug, Clone, PartialEq, Default)]
pub struct LineInput {
    pub text: String,
    pub cursor: usize,
}

impl LineInput {
    pub fn new(text: impl Into<String>) -> LineInput {
        let text = text.into();
        let cursor = text.chars().count();
        LineInput { text, cursor }
    }

    fn byte(&self, char_idx: usize) -> usize {
        self.text
            .char_indices()
            .nth(char_idx)
            .map_or(self.text.len(), |(b, _)| b)
    }

    fn len(&self) -> usize {
        self.text.chars().count()
    }

    fn remove_range(&mut self, from: usize, to: usize) {
        let (a, b) = (self.byte(from), self.byte(to));
        self.text.replace_range(a..b, "");
        self.cursor = from;
    }

    pub fn visible(&self, width: usize) -> (String, usize) {
        if width == 0 {
            return (String::new(), 0);
        }
        let chars: Vec<char> = self.text.chars().collect();
        let w = |cs: &[char]| cs.iter().map(|c| c.width().unwrap_or(0)).sum::<usize>();
        let mut start = 0;
        while start < self.cursor && w(&chars[start..self.cursor]) > width - 1 {
            start += 1;
        }
        let mut shown = String::new();
        let mut used = 0;
        for c in &chars[start..] {
            let cw = c.width().unwrap_or(0);
            if used + cw > width {
                break;
            }
            used += cw;
            shown.push(*c);
        }
        (shown, w(&chars[start..self.cursor]))
    }

    pub fn insert(&mut self, c: char) {
        let b = self.byte(self.cursor);
        self.text.insert(b, c);
        self.cursor += 1;
    }

    pub fn wrapped(&self, width: usize) -> (Vec<String>, (usize, usize)) {
        let width = width.max(1);
        let mut rows = vec![String::new()];
        let mut used = 0;
        let mut at = (0, 0);
        for (i, c) in self.text.chars().enumerate() {
            if i == self.cursor {
                at = (rows.len() - 1, used);
            }
            if c == '\n' {
                rows.push(String::new());
                used = 0;
                continue;
            }
            let cw = c.width().unwrap_or(0);
            if used + cw > width {
                rows.push(String::new());
                used = 0;
                if i == self.cursor {
                    at = (rows.len() - 1, 0);
                }
            }
            rows.last_mut().unwrap().push(c);
            used += cw;
        }
        if self.cursor >= self.len() {
            if used >= width {
                rows.push(String::new());
                used = 0;
            }
            at = (rows.len() - 1, used);
        }
        (rows, at)
    }

    pub fn handle(&mut self, key: KeyEvent) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('u') if ctrl => self.remove_range(0, self.cursor),
            KeyCode::Char('w') if ctrl => {
                let chars: Vec<char> = self.text.chars().collect();
                let mut i = self.cursor;
                while i > 0 && chars[i - 1].is_whitespace() {
                    i -= 1;
                }
                while i > 0 && !chars[i - 1].is_whitespace() {
                    i -= 1;
                }
                self.remove_range(i, self.cursor);
            }
            KeyCode::Char('a') if ctrl => self.cursor = 0,
            KeyCode::Char('e') if ctrl => self.cursor = self.len(),
            KeyCode::Char(_) if ctrl => return false,
            KeyCode::Char(c) => self.insert(c),
            KeyCode::Backspace if self.cursor > 0 => {
                self.remove_range(self.cursor - 1, self.cursor)
            }
            KeyCode::Backspace => {}
            KeyCode::Delete if self.cursor < self.len() => {
                let c = self.cursor;
                self.remove_range(c, c + 1);
            }
            KeyCode::Delete => {}
            KeyCode::Left => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Right => self.cursor = (self.cursor + 1).min(self.len()),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.len(),
            _ => return false,
        }
        true
    }
}

pub fn complete_path(input: &str, home: &Path) -> String {
    if input == "~" {
        return "~/".into();
    }
    let (dir_part, prefix) = match input.rfind('/') {
        Some(i) => (&input[..=i], &input[i + 1..]),
        None => ("", input),
    };
    let dir = if dir_part.is_empty() {
        std::path::PathBuf::from(".")
    } else {
        crate::config::expand_tilde(dir_part, home)
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return input.to_string();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n.starts_with(prefix) && (prefix.starts_with('.') || !n.starts_with('.')))
        .collect();
    names.sort();
    match names.as_slice() {
        [] => input.to_string(),
        [one] => format!("{dir_part}{one}/"),
        [first, rest @ ..] => {
            let mut common: String = first.clone();
            for n in rest {
                let len = common
                    .chars()
                    .zip(n.chars())
                    .take_while(|(a, b)| a == b)
                    .map(|(a, _)| a.len_utf8())
                    .sum();
                common.truncate(len);
            }
            format!("{dir_part}{common}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    fn ctrl(c: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    fn typed(text: &str) -> LineInput {
        let mut i = LineInput::new("");
        for c in text.chars() {
            assert!(i.handle(key(KeyCode::Char(c))));
        }
        i
    }

    #[test]
    fn visible_window_keeps_cursor_in_view() {
        let i = LineInput::new("~/code/a/very/long/path");
        assert_eq!(i.visible(10), ("long/path".to_string(), 9));
        assert_eq!(i.visible(40), ("~/code/a/very/long/path".to_string(), 23));
        let mut j = LineInput::new("蟹蟹蟹蟹蟹");
        j.cursor = 0;
        assert_eq!(j.visible(4), ("蟹蟹".to_string(), 0));
        assert_eq!(LineInput::new("abc").visible(0), (String::new(), 0));
    }

    #[test]
    fn new_puts_cursor_at_end() {
        let i = LineInput::new("蟹鍋");
        assert_eq!(i.cursor, 2);
    }

    #[test]
    fn typing_and_backspace() {
        let mut i = typed("vet partnr");
        i.handle(key(KeyCode::Left));
        i.handle(key(KeyCode::Char('e')));
        assert_eq!(i.text, "vet partner");
        i.handle(key(KeyCode::End));
        i.handle(key(KeyCode::Backspace));
        assert_eq!(i.text, "vet partne");
        i.handle(key(KeyCode::Home));
        i.handle(key(KeyCode::Delete));
        assert_eq!(i.text, "et partne");
        i.handle(key(KeyCode::Right));
        i.handle(key(KeyCode::Char('X')));
        assert_eq!(i.text, "eXt partne");
    }

    #[test]
    fn unicode_editing() {
        let mut i = typed("蟹🦀");
        i.handle(key(KeyCode::Backspace));
        assert_eq!(i.text, "蟹");
        i.handle(key(KeyCode::Left));
        i.handle(key(KeyCode::Char('a')));
        assert_eq!(i.text, "a蟹");
    }

    #[test]
    fn ctrl_u_and_ctrl_w() {
        let mut i = typed("fix the  login bug");
        i.handle(ctrl('w'));
        assert_eq!(i.text, "fix the  login ");
        i.handle(ctrl('w'));
        assert_eq!(i.text, "fix the  ");
        i.handle(key(KeyCode::Left));
        i.handle(ctrl('u'));
        assert_eq!(i.text, " ");
        assert_eq!(i.cursor, 0);
    }

    #[test]
    fn unrelated_keys_not_handled() {
        let mut i = typed("a");
        assert!(!i.handle(key(KeyCode::Enter)));
        assert!(!i.handle(key(KeyCode::Esc)));
        assert!(!i.handle(key(KeyCode::Tab)));
        assert!(!i.handle(ctrl('x')));
        assert_eq!(i.text, "a");
    }

    fn tree() -> (tempfile::TempDir, String) {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("alpha")).unwrap();
        std::fs::create_dir(d.path().join("alpine")).unwrap();
        std::fs::write(d.path().join("alps"), "").unwrap();
        std::fs::write(d.path().join("alphabet"), "").unwrap();
        let root = d.path().to_string_lossy().into_owned();
        (d, root)
    }

    #[test]
    fn completes_common_prefix() {
        let (d, root) = tree();
        assert_eq!(
            complete_path(&format!("{root}/al"), d.path()),
            format!("{root}/alp")
        );
    }

    #[test]
    fn completes_single_dir_with_slash() {
        let (d, root) = tree();
        assert_eq!(
            complete_path(&format!("{root}/alph"), d.path()),
            format!("{root}/alpha/")
        );
    }

    #[test]
    fn files_are_ignored() {
        let (d, root) = tree();
        assert_eq!(
            complete_path(&format!("{root}/alps"), d.path()),
            format!("{root}/alps")
        );
        assert_eq!(
            complete_path(&format!("{root}/zzz"), d.path()),
            format!("{root}/zzz")
        );
    }

    #[test]
    fn tilde_is_kept() {
        let (d, _root) = tree();
        assert_eq!(complete_path("~/alph", d.path()), "~/alpha/");
        assert_eq!(complete_path("~", d.path()), "~/");
    }

    #[test]
    fn wrapped_splits_on_newlines_and_width_and_tracks_the_cursor() {
        let mut i = LineInput::new("ab\ncdefg");
        assert_eq!(
            i.wrapped(3),
            (vec!["ab".into(), "cde".into(), "fg".into()], (2, 2))
        );
        i.cursor = 2;
        assert_eq!(i.wrapped(3).1, (0, 2));
        i.cursor = 6;
        assert_eq!(i.wrapped(3).1, (2, 0));
        let full = LineInput::new("abc");
        assert_eq!(full.wrapped(3), (vec!["abc".into(), String::new()], (1, 0)));
        assert_eq!(
            LineInput::default().wrapped(3),
            (vec![String::new()], (0, 0))
        );
    }

    #[test]
    fn insert_puts_a_newline_at_the_cursor() {
        let mut i = LineInput::new("ab");
        i.cursor = 1;
        i.insert('\n');
        assert_eq!((i.text.as_str(), i.cursor), ("a\nb", 2));
    }
}
