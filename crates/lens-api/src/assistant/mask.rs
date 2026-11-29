//! Masking credentials in pod logs before they can reach a request (rule D7, Wave 7 O5).
//!
//! Logs are untrusted text that often holds credentials. This is a **heuristic over a named
//! list**, not a guarantee, and the Settings pane says so. It fails closed: a line it cannot be
//! sure of is withheld whole. The rules, each case-insensitive:
//!
//! 1. `Bearer <token>`: the token.
//! 2. `Authorization` followed by `:` or `=`: the rest of the line.
//! 3. `password`, `passwd`, `secret`, `token`, `apikey`, `api_key`, `api-key` followed by `=`,
//!    `:` or `=>` (quotes and backslashes around either side allowed): the value, up to the
//!    closing quote, or up to whitespace, `&`, a quote or `}` when it has none. A key whose value
//!    is missing from the line withholds that line and the next one.
//! 4. URL user info: `scheme://user:pass@host` loses `user:pass`.
//! 5. PEM blocks (`-----BEGIN ...` to `-----END ...`): every line, whatever the block holds. A
//!    window that starts inside a block (an `END` with no `BEGIN` above it) withholds everything
//!    down to that `END`; a `BEGIN` with no `END` withholds to the end of the window.
//! 6. JWTs: a word that starts with `eyJ` and is at least ten characters long.
//!
//! No regular-expression crate is used: every rule is a plain scan over the line, so no input
//! can make it backtrack (rule D5).

/// What replaces a masked value.
pub(crate) const MASK: &str = "[masked]";

/// The key names rule 3 looks for, lower case.
const KEYS: [&str; 7] = [
    "password", "passwd", "secret", "token", "apikey", "api_key", "api-key",
];

/// Characters a value can be wrapped in or escaped with.
fn is_quote(c: char) -> bool {
    matches!(c, '"' | '\'' | '\\')
}

/// Characters that end an unquoted value.
fn ends_value(c: char) -> bool {
    c.is_whitespace() || matches!(c, '&' | '"' | '\'' | '}')
}

/// Characters a token (a JWT, a PEM-free base64 word) is made of.
fn is_token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '=' | '+' | '/')
}

/// The result of masking one window of lines.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Masked {
    /// The lines that may be shown, masked, in order.
    pub lines: Vec<String>,
    /// How many lines were left out because masking could not be sure of them.
    pub withheld: usize,
}

/// One line's ranges to mask, and whether its credential's value is on the next line.
#[derive(Default)]
struct Found {
    ranges: Vec<(usize, usize)>,
    value_follows: bool,
}

/// The byte offset in `line` after skipping `skip` characters from `from`.
fn skip_while(line: &str, from: usize, skip: impl Fn(char) -> bool) -> usize {
    let mut at = from;
    for (offset, c) in line.get(from..).unwrap_or_default().char_indices() {
        if !skip(c) {
            return from.saturating_add(offset);
        }
        at = from.saturating_add(offset).saturating_add(c.len_utf8());
    }
    at
}

/// Rule 3 for one occurrence of a key that ends at `key_end`.
fn key_value(line: &str, key_end: usize, found: &mut Found) {
    let after_key = skip_while(line, key_end, |c| is_quote(c) || c == ' ' || c == '\t');
    let Some(sep) = line.get(after_key..).and_then(|r| r.chars().next()) else {
        return;
    };
    if sep != '=' && sep != ':' {
        return;
    }
    let mut start = after_key.saturating_add(1);
    if line.get(start..).is_some_and(|r| r.starts_with('>')) {
        start = start.saturating_add(1);
    }
    let start = skip_while(line, start, |c| c == ' ' || c == '\t');
    let open = skip_while(line, start, is_quote);
    let quoted = open > start;
    if open >= line.len() {
        found.value_follows = true;
        return;
    }
    let value = line.get(open..).unwrap_or_default();
    let length = value
        .char_indices()
        .find(|(_, c)| if quoted { is_quote(*c) } else { ends_value(*c) })
        .map_or(value.len(), |(i, _)| i);
    if length > 0 {
        found.ranges.push((open, open.saturating_add(length)));
    }
}

/// Rule 1.
fn bearer(lower: &str, line: &str, found: &mut Found) {
    for (at, _) in lower.match_indices("bearer") {
        let start = skip_while(line, at.saturating_add(6), |c| c == ' ' || c == '\t');
        if start == at.saturating_add(6) {
            continue;
        }
        let rest = line.get(start..).unwrap_or_default();
        let length = rest
            .char_indices()
            .find(|(_, c)| ends_value(*c))
            .map_or(rest.len(), |(i, _)| i);
        if length > 0 {
            found.ranges.push((start, start.saturating_add(length)));
        }
    }
}

/// Rule 2.
fn authorization(lower: &str, line: &str, found: &mut Found) {
    for (at, _) in lower.match_indices("authorization") {
        let key_end = at.saturating_add("authorization".len());
        let sep = skip_while(line, key_end, |c| is_quote(c) || c == ' ' || c == '\t');
        if !line
            .get(sep..)
            .is_some_and(|r| r.starts_with(':') || r.starts_with('='))
        {
            continue;
        }
        let value = skip_while(line, sep.saturating_add(1), |c| {
            is_quote(c) || c == ' ' || c == '\t'
        });
        if value < line.len() {
            found.ranges.push((value, line.len()));
        } else {
            found.value_follows = true;
        }
    }
}

/// Rule 4.
fn userinfo(line: &str, found: &mut Found) {
    for (at, _) in line.match_indices("://") {
        let start = at.saturating_add(3);
        let rest = line.get(start..).unwrap_or_default();
        let authority = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '/' | '?' | '#' | '"' | '\''))
            .map_or(rest, |end| rest.get(..end).unwrap_or_default());
        if let Some(at_sign) = authority.rfind('@').filter(|at| *at > 0) {
            found.ranges.push((start, start.saturating_add(at_sign)));
        }
    }
}

/// Rule 6.
fn jwt(line: &str, found: &mut Found) {
    for (at, _) in line.match_indices("eyJ") {
        let starts_word = line
            .get(..at)
            .and_then(|head| head.chars().next_back())
            .is_none_or(|c| !c.is_ascii_alphanumeric());
        if !starts_word {
            continue;
        }
        let rest = line.get(at..).unwrap_or_default();
        let length = rest
            .char_indices()
            .find(|(_, c)| !is_token_char(*c))
            .map_or(rest.len(), |(i, _)| i);
        if length >= 10 {
            found.ranges.push((at, at.saturating_add(length)));
        }
    }
}

/// Everything rules 1 to 4 and 6 find in one line.
fn scan(line: &str) -> Found {
    let lower = line.to_ascii_lowercase();
    let mut found = Found::default();
    bearer(&lower, line, &mut found);
    authorization(&lower, line, &mut found);
    for key in KEYS {
        for (at, _) in lower.match_indices(key) {
            key_value(line, at.saturating_add(key.len()), &mut found);
        }
    }
    userinfo(line, &mut found);
    jwt(line, &mut found);
    found
}

/// `line` with `ranges` replaced by [`MASK`]. Overlapping ranges are merged.
fn apply(line: &str, mut ranges: Vec<(usize, usize)>) -> String {
    ranges.sort_unstable();
    let mut out = String::with_capacity(line.len());
    let mut done = 0usize;
    for (start, end) in ranges {
        if end <= done {
            continue;
        }
        let start = start.max(done);
        out.push_str(line.get(done..start).unwrap_or_default());
        out.push_str(MASK);
        done = end;
    }
    out.push_str(line.get(done..).unwrap_or_default());
    out
}

/// Which lines rule 5 withholds.
fn in_pem(lines: &[String]) -> Vec<bool> {
    let mut hidden = vec![false; lines.len()];
    let mut inside = false;
    let mut opened_at: Option<usize> = None;
    for (n, line) in lines.iter().enumerate() {
        let has_begin = line.contains("-----BEGIN ");
        let has_end = line.contains("-----END ");
        if has_begin {
            inside = true;
            opened_at.get_or_insert(n);
        }
        if let Some(h) = hidden.get_mut(n).filter(|_| inside || has_end) {
            *h = true;
        }
        if has_end {
            if !inside && opened_at.is_none() {
                // The window began inside a block: everything above this END is its body.
                hidden.iter_mut().take(n).for_each(|h| *h = true);
            }
            inside = false;
            opened_at = None;
        }
    }
    hidden
}

/// Masks a window of log lines. See the module doc for the rules and what they cannot promise.
pub(crate) fn mask_lines(raw: &[String]) -> Masked {
    let hidden = in_pem(raw);
    let mut out = Masked::default();
    let mut previous_wants_next = false;
    for (line, hide) in raw.iter().zip(hidden) {
        if hide || previous_wants_next {
            out.withheld = out.withheld.saturating_add(1);
            // A value on the next line is withheld along with the key's line; a withheld line
            // does not start a new chain.
            previous_wants_next = false;
            continue;
        }
        let found = scan(line);
        if found.value_follows {
            out.withheld = out.withheld.saturating_add(1);
            previous_wants_next = true;
            continue;
        }
        out.lines.push(apply(line, found.ranges));
    }
    out
}

/// Masks one piece of free text from the cluster (an event or condition message, an image
/// reference) with the same rules. Text with a credential whose value is missing, or inside a PEM
/// block, is withheld whole.
pub(crate) fn mask_text(text: &str) -> String {
    let lines: Vec<String> = text.lines().map(str::to_owned).collect();
    let masked = mask_lines(&lines);
    let mut out = masked.lines.join(" ");
    if masked.withheld > 0 {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str("(part withheld)");
    }
    out
}
