//! How a line is shown (Wave 24): a line of a whole workload with its time and its pod, and a
//! JSON line as its level, message and fields. The line itself is kept as it came.

use super::filter::{Level, LevelHit, detect_level};
use crate::shell::{ClockZone, format_hms};
use kubecortex_core::{JsonLog, LogLine, read_json_log};
use std::ops::Range;
use std::time::{SystemTime, UNIX_EPOCH};

/// How many characters of a pod's name and a container's name stand in front of a line.
const POD: usize = 16;
const CONTAINER: usize = 8;

/// A line as the list draws it, where that is not the line as it came.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Shown {
    pub(super) text: String,
    /// How many bytes of `text` are the time, the pod and the container.
    pub(super) lead: usize,
    /// Where the pod's name is in it, and which of the series colours it has.
    pub(super) pod: Option<(Range<usize>, usize)>,
    /// Whether the line is JSON, so a click opens it.
    pub(super) json: bool,
}

/// What the lines of a buffer are drawn with.
#[derive(Debug, Clone)]
pub(super) struct Look {
    /// Whether a JSON line is shown as a message and fields.
    pub(super) json: bool,
    /// The zone of a line's time.
    pub(super) zone: ClockZone,
    /// Pod and container by a line's source.
    pub(super) sources: Vec<(String, String)>,
    /// Only this container's lines.
    pub(super) only: Option<String>,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            json: true,
            zone: ClockZone::Local,
            sources: Vec::new(),
            only: None,
        }
    }
}

/// `name` in exactly `width` characters: its end, where it is longer.
fn fitted(name: &str, width: usize) -> String {
    let long = name.chars().count();
    if long <= width {
        return format!("{name:<width$}");
    }
    let cut = long.saturating_sub(width.saturating_sub(1));
    let end: String = name.chars().skip(cut).collect();
    format!("\u{2026}{end}")
}

/// `14:06:38.120`.
fn clock(at: SystemTime, zone: ClockZone) -> String {
    let millis = at
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.subsec_millis());
    format!("{}.{millis:03}", format_hms(at, zone))
}

impl Look {
    /// The source of `line`, when it has one that is known.
    fn source(&self, line: &LogLine) -> Option<&(String, String)> {
        self.sources.get(usize::from(line.from?.source))
    }

    /// Whether the container's filter lets `line` through.
    pub(super) fn keeps(&self, line: &LogLine) -> bool {
        let source = self.source(line);
        self.only
            .as_ref()
            .is_none_or(|only| source.is_none_or(|(_, container)| container == only))
    }

    /// What a copied line starts with: its time and its full source.
    pub(super) fn copied(&self, line: &LogLine) -> String {
        let at = line.from.and_then(|from| from.at);
        let at = at.map(|at| format!("{} ", clock(at, self.zone)));
        let source = self
            .source(line)
            .map(|(pod, name)| format!("{pod}/{name} "));
        at.unwrap_or_default() + &source.unwrap_or_default()
    }

    /// How `line` is drawn, and the level read from it.
    pub(super) fn of(&self, line: &LogLine) -> (Option<Box<Shown>>, Option<LevelHit>) {
        let json = read_json_log(&line.text);
        let is_json = json.is_some();
        if line.from.is_none() && !is_json {
            return (None, detect_level(&line.text));
        }
        let mut text = String::new();
        let mut pod = None;
        if let Some(from) = line.from {
            match from.at {
                Some(at) => text.push_str(&clock(at, self.zone)),
                None => text.push_str("--:--:--    "),
            }
            text.push(' ');
            if let Some((name, container)) = self.source(line) {
                let start = text.len();
                text.push_str(&fitted(name, POD));
                let pods = self.sources.iter().map(|(pod, _)| pod);
                pod = Some((start..text.len(), colour(pods, name)));
                text.push(' ');
                text.push_str(&fitted(container, CONTAINER));
                text.push(' ');
            }
        }
        let lead = text.len();
        let level = if let Some(json) = json.filter(|_| self.json) {
            fields(&mut text, json, line.from.is_none())
        } else {
            text.push_str(&line.text);
            detect_level(&line.text).map(|hit| LevelHit {
                level: hit.level,
                range: hit.range.start.saturating_add(lead)..hit.range.end.saturating_add(lead),
            })
        };
        let shown = Shown {
            text,
            lead,
            pod,
            json: is_json,
        };
        (Some(Box::new(shown)), level)
    }
}

/// Which series colour the pod `name` has: the order the pods were found in.
pub(super) fn colour<'a>(pods: impl Iterator<Item = &'a String>, name: &str) -> usize {
    let mut seen: Vec<&str> = Vec::new();
    for pod in pods {
        if pod == name {
            return seen.len();
        }
        if !seen.contains(&pod.as_str()) {
            seen.push(pod);
        }
    }
    seen.len()
}

/// Writes a JSON line as its level, message and fields. `time` writes its own time first.
fn fields(text: &mut String, json: JsonLog, time: bool) -> Option<LevelHit> {
    if let Some(at) = json.time.filter(|_| time) {
        text.push_str(&at);
        text.push(' ');
    }
    let mut hit = None;
    let mut parts = Vec::new();
    if let Some(word) = json.level {
        // A level this view does not know stays a field.
        match Level::of_word(&word, true) {
            Some(level) => {
                let start = text.len();
                text.push_str(&word.to_ascii_uppercase());
                let range = start..text.len();
                hit = Some(LevelHit { level, range });
                text.push(' ');
            }
            None => parts.push(format!("level={word}")),
        }
    }
    parts.splice(0..0, json.message);
    parts.extend(json.fields.iter().map(|(k, v)| format!("{k}={v}")));
    text.push_str(&parts.join("  "));
    hit
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::LineFrom;
    use std::time::Duration;

    fn line(text: &str, from: Option<LineFrom>) -> LogLine {
        LogLine {
            seq: 1,
            text: text.to_owned(),
            from,
        }
    }

    // derived: L2 of Wave 24 (design/mock/NOTES.md): the message, then the fields; the values as
    // the line has them.
    #[test]
    fn a_json_line_is_its_level_message_and_fields() {
        let look = Look::default();
        let (shown, level) = look.of(&line(
            r#"{"level":"warn","msg":"upstream slow","ms":2104,"host":"a"}"#,
            None,
        ));
        let shown = shown.unwrap();
        assert_eq!(shown.text, "WARN upstream slow  ms=2104  host=a");
        assert_eq!(level.unwrap().range, 0..4);
        assert!(shown.json);
        let odd = look.of(&line(r#"{"level":"notice","msg":"x"}"#, None));
        assert_eq!(odd.0.unwrap().text, "x  level=notice");
        assert_eq!(odd.1, None);
    }

    // derived: a line that is not one whole JSON object is shown as it came (L2).
    #[test]
    fn a_line_that_is_cut_off_is_shown_as_it_came() {
        assert_eq!(
            Look::default().of(&line(r#"{"msg":"cut"#, None)),
            (None, None)
        );
    }

    // derived: 1,000 s and 120 ms after the epoch is 00:16:40.120 UTC; a name over 16 characters
    // keeps its last 15 after the ellipsis.
    #[test]
    fn a_workload_line_has_its_time_and_pod_in_front() {
        let look = Look {
            zone: ClockZone::Utc,
            sources: vec![("checkout-api-7d9f8c6b5-2xkqp".into(), "api".into())],
            ..Look::default()
        };
        let at = UNIX_EPOCH + Duration::from_millis(1_000_120);
        let line = line(
            "INFO up",
            Some(LineFrom {
                source: 0,
                at: Some(at),
            }),
        );
        let (shown, level) = look.of(&line);
        let shown = shown.unwrap();
        assert_eq!(
            shown.text,
            "00:16:40.120 \u{2026}7d9f8c6b5-2xkqp api      INFO up"
        );
        assert_eq!(shown.text.get(shown.lead..), Some("INFO up"));
        assert_eq!(shown.text.get(level.unwrap().range), Some("INFO"));
        assert_eq!(
            look.copied(&line),
            "00:16:40.120 checkout-api-7d9f8c6b5-2xkqp/api "
        );
    }
}
