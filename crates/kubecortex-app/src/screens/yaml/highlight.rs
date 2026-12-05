//! YAML colouring for the editor and the diff (`.code .k .s .n .c` in `design/mock/index.html`):
//! keys in the info colour, strings in ok, numbers in the accent, comments dim. It only styles
//! text; the text of every job is exactly the text it was given (rule A9), and no line is ever
//! parsed as YAML here (the cluster and `kubecortex-api` decide what is valid, rule C5).

use crate::theme::Palette;
use egui::text::{LayoutJob, TextFormat};
use egui::{Color32, FontId};

/// How a stretch of a line is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Class {
    /// Indentation, dashes, colons, brackets.
    Plain,
    /// A mapping key (`.k`).
    Key,
    /// A string scalar (`.s`).
    Str,
    /// A number, boolean or null (`.n`).
    Num,
    /// A `# comment` (`.c`).
    Comment,
}

impl Class {
    fn color(self, p: &Palette) -> Color32 {
        match self {
            Self::Plain => p.ink,
            Self::Key => p.info,
            Self::Str => p.ok,
            Self::Num => p.accent,
            Self::Comment => p.ink_3,
        }
    }
}

/// Splits `line` into (start, end, class) stretches that cover it exactly, in order. Works on
/// byte offsets that are always char boundaries.
pub(super) fn spans(line: &str) -> Vec<(usize, usize, Class)> {
    let mut out: Vec<(usize, usize, Class)> = Vec::new();
    let len = line.len();
    if len == 0 {
        return out;
    }
    let indent = len - line.trim_start().len();
    if line.get(indent..).is_some_and(|b| b.starts_with('#')) {
        out.push((0, len, Class::Comment));
        return out;
    }
    let mut pos = indent;
    while line.get(pos..).is_some_and(|rest| rest.starts_with("- ")) {
        pos += 2;
        pos += line
            .get(pos..)
            .map_or(0, |r| r.len() - r.trim_start_matches(' ').len());
    }
    if pos > 0 {
        out.push((0, pos, Class::Plain));
    }
    if let Some(key) = line.get(pos..).and_then(key_len) {
        out.push((pos, pos + key, Class::Key));
        pos += key;
    }
    scan_value(line, pos, &mut out);
    merge(out)
}

/// The length of a plain block key at the start of `rest` (`name` of `name: x`), or `None`.
fn key_len(rest: &str) -> Option<usize> {
    if rest.starts_with(['"', '\'', '{', '[', '#']) {
        return None;
    }
    let colon = rest.find(':')?;
    let key = rest.get(..colon)?;
    let after = rest.get(colon + 1..)?;
    (!key.is_empty() && !key.contains(' ') && (after.is_empty() || after.starts_with(' ')))
        .then_some(colon)
}

fn is_delimiter(c: char) -> bool {
    matches!(c, ' ' | ',' | '{' | '}' | '[' | ']')
}

/// Scans a value (block scalar or flow collection) from `start` to the end of the line.
fn scan_value(line: &str, start: usize, out: &mut Vec<(usize, usize, Class)>) {
    let len = line.len();
    let mut i = start;
    while i < len {
        let Some(rest) = line.get(i..) else { break };
        let Some(c) = rest.chars().next() else { break };
        let prev_space = i == 0 || line.get(..i).is_some_and(|b| b.ends_with(' '));
        if c == '#' && prev_space {
            out.push((i, len, Class::Comment));
            return;
        }
        if is_delimiter(c) || (c == ':' && next_is_break(rest)) {
            out.push((i, i + c.len_utf8(), Class::Plain));
            i += c.len_utf8();
            continue;
        }
        let end = if c == '"' || c == '\'' {
            quoted_end(rest, c)
        } else {
            scalar_end(rest)
        };
        let token = rest.get(..end).unwrap_or(rest);
        let after = rest.get(end..).unwrap_or("");
        let class = if c == '"' || c == '\'' {
            Class::Str
        } else if after.starts_with(':') && next_is_break(after) {
            Class::Key
        } else {
            scalar_class(token)
        };
        out.push((i, i + end.max(c.len_utf8()), class));
        i += end.max(c.len_utf8());
    }
}

/// Whether the char after the first one of `s` is a space or the end (so `:` is a separator).
fn next_is_break(s: &str) -> bool {
    s.get(1..)
        .is_some_and(|r| r.is_empty() || r.starts_with(' '))
}

/// The byte length of the quoted scalar at the start of `s` (up to and including the closing
/// quote, or the whole of `s` when it is never closed).
fn quoted_end(s: &str, quote: char) -> usize {
    let mut escaped = false;
    for (index, c) in s.char_indices().skip(1) {
        if c == '\\' && quote == '"' && !escaped {
            escaped = true;
            continue;
        }
        if c == quote && !escaped {
            return index + c.len_utf8();
        }
        escaped = false;
    }
    s.len()
}

/// The byte length of the plain scalar at the start of `s`: up to a delimiter, a `: ` or a
/// ` #` comment.
fn scalar_end(s: &str) -> usize {
    for (index, c) in s.char_indices() {
        if is_delimiter(c) {
            return index;
        }
        if c == ':' && s.get(index..).is_some_and(next_is_break) {
            return index;
        }
    }
    s.len()
}

fn scalar_class(token: &str) -> Class {
    let numeric = token
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit() || matches!(c, '-' | '+' | '.'))
        && token.parse::<f64>().is_ok();
    if numeric || matches!(token, "true" | "false" | "null" | "~") {
        Class::Num
    } else {
        Class::Str
    }
}

/// Joins neighbouring stretches of the same class.
fn merge(spans: Vec<(usize, usize, Class)>) -> Vec<(usize, usize, Class)> {
    let mut out: Vec<(usize, usize, Class)> = Vec::with_capacity(spans.len());
    for (start, end, class) in spans {
        match out.last_mut() {
            Some(last) if last.2 == class && last.1 == start => last.1 = end,
            Some(_) | None => out.push((start, end, class)),
        }
    }
    out
}

/// Appends `line` to `job`, coloured. The appended text is `line` unchanged.
pub(super) fn append_line(job: &mut LayoutJob, line: &str, font: &FontId, p: &Palette) {
    let spans = spans(line);
    if spans.is_empty() {
        return;
    }
    for (start, end, class) in spans {
        if let Some(text) = line.get(start..end) {
            job.append(
                text,
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: class.color(p),
                    ..TextFormat::default()
                },
            );
        }
    }
}

/// One line as a job (for the diff's rows).
pub(super) fn line_job(line: &str, font: &FontId, p: &Palette) -> LayoutJob {
    let mut job = LayoutJob::default();
    append_line(&mut job, line.trim_end_matches('\r'), font, p);
    job
}

/// The whole buffer as one job (for the editor). No wrapping: a YAML line is one row.
pub(super) fn text_job(text: &str, font: &FontId, p: &Palette) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    for piece in text.split_inclusive('\n') {
        let line = piece.strip_suffix('\n').unwrap_or(piece);
        append_line(&mut job, line, font, p);
        if line.len() != piece.len() {
            job.append(
                "\n",
                0.0,
                TextFormat {
                    font_id: font.clone(),
                    color: p.ink,
                    ..TextFormat::default()
                },
            );
        }
    }
    job
}

#[cfg(test)]
mod tests {
    use super::*;

    fn classes(line: &str) -> Vec<(&str, Class)> {
        spans(line)
            .into_iter()
            .filter_map(|(s, e, c)| line.get(s..e).map(|t| (t, c)))
            .collect()
    }

    // provenance: derived from the mock's `yamlCode` (design/mock/index.html): keys `.k`, string
    // values `.s`, numbers `.n`, the trailing `# unknown field ...` comment `.c`.
    #[test]
    fn a_key_with_a_string_a_number_and_a_comment_has_the_mocks_classes() {
        assert_eq!(
            classes("  replicas: 3"),
            [
                ("  ", Class::Plain),
                ("replicas", Class::Key),
                (": ", Class::Plain),
                ("3", Class::Num)
            ]
        );
        assert_eq!(
            classes("  x-team-notes: kept  # note"),
            [
                ("  ", Class::Plain),
                ("x-team-notes", Class::Key),
                (": ", Class::Plain),
                ("kept", Class::Str),
                ("  ", Class::Plain),
                ("# note", Class::Comment)
            ]
        );
    }

    // provenance: derived from YAML 1.2 flow mappings, as the mock writes `{ cpu: 250m, ... }`.
    #[test]
    fn a_flow_mapping_colours_its_keys_and_values() {
        let got = classes("requests: { cpu: 250m, memory: 256Mi }");
        assert!(got.contains(&("cpu", Class::Key)));
        assert!(got.contains(&("250m", Class::Str)));
        assert!(got.contains(&("memory", Class::Key)));
    }

    #[test]
    fn a_colon_inside_a_scalar_does_not_split_it() {
        let got = classes("image: registry.example.com:5000/app:1.0");
        assert!(got.contains(&("registry.example.com:5000/app:1.0", Class::Str)));
    }

    #[test]
    fn quoted_scalars_are_strings_and_a_comment_line_is_one_comment() {
        assert!(classes("limits: { cpu: \"1\" }").contains(&("\"1\"", Class::Str)));
        assert_eq!(classes("# whole line"), [("# whole line", Class::Comment)]);
        assert_eq!(classes("  - name: gateway")[0], ("  - ", Class::Plain));
    }

    // provenance: derived from the rule stated in the module doc (rule A9): colouring never
    // changes the text, whatever the line holds.
    #[test]
    fn colouring_never_changes_the_text() {
        let p = Palette::light();
        let font = FontId::monospace(12.0);
        let text = "a: b\n\n  # c\n- x: [1, \"y\n日本: 語 # é\nk:v: w\n{ a: 1 }\n";
        assert_eq!(text_job(text, &font, &p).text, text);
        for line in text.lines() {
            assert_eq!(line_job(line, &font, &p).text, line);
        }
    }
}
