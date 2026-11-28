//! Log lines and the state of a log stream (rules D2, D3, D5).

use crate::QueryError;
use serde::{Deserialize, Serialize};

/// One log line. `seq` counts lines of one stream from 1, so a screen can ask for "lines after
/// the last one I drew" and learn how many were dropped in between.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLine {
    /// Position in the stream, starting at 1, with no gaps among delivered lines.
    pub seq: u64,
    /// The line, with control characters other than tab removed (rule D5).
    pub text: String,
}

/// Removes every control character except tab (rule D5): log bytes are untrusted, and an escape
/// sequence must never reach a terminal-like surface. Covers C0 (including ESC, CR, NUL, DEL) and
/// C1 controls. Printable text between the removed characters stays, so a stripped `ESC [31m`
/// leaves the harmless text `[31m`.
pub fn sanitize_log_text(mut text: String) -> String {
    text.retain(|c| c == '\t' || !c.is_control());
    text
}

/// Where a log stream is in its life.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StreamState {
    /// Asked for; nothing received yet.
    Connecting,
    /// Connected and delivering lines.
    Open,
    /// The server ended the stream, for example the container exited.
    Ended,
    /// The stream failed and will not recover by itself.
    Failed(QueryError),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_and_line_breaks_are_removed_but_tabs_stay() {
        // provenance: derived from rule D5 and the Unicode General Category Cc definition
        // (U+0000..U+001F, U+007F..U+009F): ESC (U+001B), CR (U+000D), BEL (U+0007), NUL and the
        // C1 CSI (U+009B) are controls and go; TAB (U+0009) is kept by the rule's exception.
        let raw = "a\u{1b}[31mred\u{1b}[0m\tb\r\u{7}\u{0}\u{9b}c";
        assert_eq!(sanitize_log_text(raw.to_owned()), "a[31mred[0m\tbc");
    }

    #[test]
    fn printable_unicode_is_kept() {
        // provenance: derived from rule D5: only control characters are removed.
        assert_eq!(
            sanitize_log_text("naïve 日本語 ✓".to_owned()),
            "naïve 日本語 ✓"
        );
    }
}
