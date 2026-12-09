//! Small text helpers for what a command prints: untrusted bytes (rule D5).

/// `text` without terminal escape sequences (colour, cursor, title) and carriage returns. A
/// sequence that never ends is dropped to the end of the text.
pub(crate) fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\u{1b}' => match chars.next() {
                // CSI: parameters, then one final byte in 0x40..=0x7e.
                Some('[') => {
                    for n in chars.by_ref() {
                        if ('\u{40}'..='\u{7e}').contains(&n) {
                            break;
                        }
                    }
                }
                // OSC: up to BEL or ESC \.
                Some(']') => {
                    while let Some(n) = chars.next() {
                        if n == '\u{7}' {
                            break;
                        }
                        if n == '\u{1b}' {
                            chars.next();
                            break;
                        }
                    }
                }
                // Any other escape: the one character after it.
                Some(_) | None => {}
            },
            '\r' => {}
            other => out.push(other),
        }
    }
    out
}

/// `text` on one line: runs of whitespace become one space, cut to `max` characters (not bytes).
pub(crate) fn one_line(text: &str, max: usize) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.chars().take(max).collect()
}
