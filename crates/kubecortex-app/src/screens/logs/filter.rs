//! What the logs view hides, and the level hint it colours by.
//!
//! Both are display hints over text the cluster sent: a level word is read from the start of a
//! line and never changes the line (rule C5: the view derives no cluster state). A line whose
//! level cannot be read is never hidden by a level toggle.

use regex::{Regex, RegexBuilder};
use std::ops::Range;

/// The most compiled regex memory a filter may use: a pattern is untrusted input like any other
/// (rule D5), so a huge one is refused instead of allocated.
const REGEX_SIZE_LIMIT: usize = 1 << 20;

/// How many leading words of a line are searched for a level word.
const LEVEL_WORDS: usize = 4;

/// A level word read from a line, as a display hint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Level {
    Fatal,
    Error,
    Warn,
    Info,
    Debug,
}

impl Level {
    /// The toggle that shows or hides lines of this level (the mock's Error, Warn, Info, Debug
    /// segment; FATAL shares the Error toggle).
    pub(super) fn toggle(self) -> Toggle {
        match self {
            Self::Fatal | Self::Error => Toggle::Error,
            Self::Warn => Toggle::Warn,
            Self::Info => Toggle::Info,
            Self::Debug => Toggle::Debug,
        }
    }

    pub(super) fn of_word(word: &str, case_blind: bool) -> Option<Self> {
        let word = if case_blind {
            word.to_ascii_uppercase()
        } else {
            word.to_owned()
        };
        match word.as_str() {
            "FATAL" => Some(Self::Fatal),
            "ERROR" => Some(Self::Error),
            "WARN" | "WARNING" => Some(Self::Warn),
            "INFO" => Some(Self::Info),
            "DEBUG" => Some(Self::Debug),
            _ => None,
        }
    }
}

/// One of the four level toggles of the toolbar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Toggle {
    Error,
    Warn,
    Info,
    Debug,
}

impl Toggle {
    /// Every toggle, in the mock's order.
    pub(super) const ALL: [Self; 4] = [Self::Error, Self::Warn, Self::Info, Self::Debug];

    /// The toggle's label.
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Error => "Error",
            Self::Warn => "Warn",
            Self::Info => "Info",
            Self::Debug => "Debug",
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Error => 0,
            Self::Warn => 1,
            Self::Info => 2,
            Self::Debug => 3,
        }
    }
}

/// A level word and where it sits in the line (a byte range on char boundaries).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LevelHit {
    pub(super) level: Level,
    pub(super) range: Range<usize>,
}

/// Reads a level from the first words of `text`: an upper-case word (`INFO`), a bracketed word in
/// any case (`[warn]`), or a `level=error` style pair. Nothing else counts, so prose that starts
/// with "Error" is not coloured as one.
pub(super) fn detect_level(text: &str) -> Option<LevelHit> {
    let mut words = 0;
    let mut start = None;
    // A sentinel space ends the last word.
    for (at, c) in text
        .char_indices()
        .chain(std::iter::once((text.len(), ' ')))
    {
        if c.is_whitespace() {
            if let Some(begin) = start.take() {
                let word = text.get(begin..at)?;
                if let Some(hit) = hit_in_word(word, begin) {
                    return Some(hit);
                }
                words += 1;
                if words >= LEVEL_WORDS {
                    return None;
                }
            }
        } else if start.is_none() {
            start = Some(at);
        }
    }
    None
}

fn hit_in_word(word: &str, offset: usize) -> Option<LevelHit> {
    let (value, value_at, assigned) = match word.split_once('=') {
        Some((key, rest))
            if ["level", "lvl", "severity"].contains(&key.to_ascii_lowercase().as_str()) =>
        {
            (rest, offset + key.len() + 1, true)
        }
        _ => (word, offset, false),
    };
    let opened = value.starts_with(['[', '(']);
    let inner = value.trim_start_matches(['[', '(']);
    let skipped = value.len() - inner.len();
    let inner = inner.trim_end_matches([']', ')', ':', ',']);
    let level = Level::of_word(inner, opened || assigned)?;
    let begin = value_at + skipped;
    Some(LevelHit {
        level,
        range: begin..begin + inner.len(),
    })
}

/// The text part of the filter.
#[derive(Debug, Clone)]
enum TextFilter {
    Nothing,
    /// Lower-case needle; lines are compared lower-cased.
    Substring(String),
    Regex(Regex),
}

/// The line filter and the level toggles together.
#[derive(Debug, Clone)]
pub(super) struct Filter {
    text: TextFilter,
    levels: [bool; 4],
}

impl Filter {
    /// No text filter; Error, Warn and Info shown, Debug hidden (the mock's defaults).
    pub(super) fn new() -> Self {
        Self {
            text: TextFilter::Nothing,
            levels: [true, true, true, false],
        }
    }

    /// Replaces the text filter with what `input` says: empty is nothing, `/pattern/` is a regex
    /// (case-sensitive, as written; `(?i)` makes it blind), anything else is a case-insensitive
    /// substring. A pattern that does not compile filters nothing and returns why.
    pub(super) fn set_text(&mut self, input: &str) -> Result<(), String> {
        self.text = TextFilter::Nothing;
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Ok(());
        }
        let pattern = trimmed
            .strip_prefix('/')
            .and_then(|rest| rest.strip_suffix('/'));
        match pattern {
            None => {
                self.text = TextFilter::Substring(trimmed.to_lowercase());
                Ok(())
            }
            Some("") => Ok(()),
            Some(pattern) => {
                let regex = RegexBuilder::new(pattern)
                    .size_limit(REGEX_SIZE_LIMIT)
                    .build()
                    .map_err(|e| one_line(&e.to_string()))?;
                self.text = TextFilter::Regex(regex);
                Ok(())
            }
        }
    }

    /// Whether `toggle` shows its lines.
    pub(super) fn shows(&self, toggle: Toggle) -> bool {
        self.levels.get(toggle.index()).copied().unwrap_or(true)
    }

    /// Shows or hides the lines of `toggle`'s level.
    pub(super) fn set_shows(&mut self, toggle: Toggle, shown: bool) {
        if let Some(slot) = self.levels.get_mut(toggle.index()) {
            *slot = shown;
        }
    }

    /// Whether a line with this text and level hint stays visible.
    pub(super) fn keeps(&self, text: &str, level: Option<Level>) -> bool {
        if let Some(level) = level
            && !self.shows(level.toggle())
        {
            return false;
        }
        match &self.text {
            TextFilter::Nothing => true,
            TextFilter::Substring(needle) => text.to_lowercase().contains(needle.as_str()),
            TextFilter::Regex(regex) => regex.is_match(text),
        }
    }
}

/// The last non-empty line of a regex error: the library prints the pattern and a caret first and
/// ends with `error: unclosed group`.
fn one_line(message: &str) -> String {
    let last = message
        .lines()
        .rev()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("the pattern does not compile");
    last.strip_prefix("error: ").unwrap_or(last).to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn level_of(text: &str) -> Option<(Level, &str)> {
        detect_level(text).map(|hit| (hit.level, text.get(hit.range).unwrap_or("?")))
    }

    // provenance: derived from the rule written in `detect_level`'s doc comment (task J, item 3:
    // "a leading or bracketed level word"). The sample lines are the shapes the mock's `logLines()`
    // and common loggers print: time then level, `[level]`, logfmt.
    #[test]
    fn a_level_is_read_from_a_leading_upper_case_bracketed_or_logfmt_word() {
        assert_eq!(
            level_of("14:06:41.002 FATAL dial tcp: refused"),
            Some((Level::Fatal, "FATAL"))
        );
        assert_eq!(level_of("ERROR boom"), Some((Level::Error, "ERROR")));
        assert_eq!(
            level_of("2026-11-29T14:06:41Z [warn] slow"),
            Some((Level::Warn, "warn"))
        );
        assert_eq!(
            level_of("time=x level=info msg=ok"),
            Some((Level::Info, "info"))
        );
        assert_eq!(
            level_of("[DEBUG]: cache miss"),
            Some((Level::Debug, "DEBUG"))
        );
        assert_eq!(level_of("WARNING: disk"), Some((Level::Warn, "WARNING")));
    }

    #[test]
    fn prose_and_late_words_are_not_levels() {
        // A lower-case word outside brackets is prose; a level word after the fourth word is
        // part of the message.
        assert_eq!(level_of("Error handling is hard"), None);
        assert_eq!(level_of("info about the weather"), None);
        assert_eq!(level_of("a b c d ERROR"), None);
        assert_eq!(level_of(""), None);
        assert_eq!(level_of("   "), None);
    }

    #[test]
    fn a_level_range_is_always_on_char_boundaries() {
        // Multibyte text before the word must not split a character.
        let text = "日本語 [ERROR] 失敗";
        let hit = detect_level(text).expect("a level");
        assert_eq!(text.get(hit.range), Some("ERROR"));
    }

    // provenance: derived from item 3 of the task: substring is case-insensitive, `/regex/` is a
    // regex, an invalid one filters nothing and says why.
    #[test]
    fn substring_ignores_case_and_a_regex_is_a_regex() {
        let mut f = Filter::new();
        f.set_text("PAYments").unwrap();
        assert!(f.keeps("payments-gateway: 503", None));
        assert!(!f.keeps("GET /healthz", None));
        f.set_text(r"/retry [13] of 3/").unwrap();
        assert!(f.keeps("503, retry 3 of 3", None));
        assert!(!f.keeps("503, retry 2 of 3", None));
        // As written: a regex is case-sensitive unless it says (?i).
        f.set_text("/RETRY/").unwrap();
        assert!(!f.keeps("retry", None));
        f.set_text("/(?i)RETRY/").unwrap();
        assert!(f.keeps("retry", None));
    }

    #[test]
    fn an_invalid_regex_filters_nothing_and_says_why() {
        let mut f = Filter::new();
        f.set_text("zzz").unwrap();
        let why = f.set_text("/(unclosed/").unwrap_err();
        assert!(!why.is_empty() && !why.contains('\n'), "{why:?}");
        assert!(f.keeps("anything at all", None));
    }

    #[test]
    fn an_empty_or_bare_slash_pair_filters_nothing() {
        let mut f = Filter::new();
        f.set_text("  ").unwrap();
        assert!(f.keeps("x", None));
        f.set_text("//").unwrap();
        assert!(f.keeps("x", None));
    }

    #[test]
    fn a_huge_pattern_is_refused_not_allocated() {
        let mut f = Filter::new();
        assert!(f.set_text("/(a{1000}){1000}/").is_err());
    }

    #[test]
    fn level_toggles_hide_by_hint_and_never_hide_unread_lines() {
        let mut f = Filter::new();
        assert!(f.keeps("x", Some(Level::Info)));
        assert!(!f.keeps("x", Some(Level::Debug)), "Debug starts hidden");
        assert!(f.keeps("x", None), "no hint, no hiding");
        f.set_shows(Toggle::Error, false);
        assert!(!f.keeps("x", Some(Level::Fatal)));
        assert!(!f.keeps("x", Some(Level::Error)));
    }
}
