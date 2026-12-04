//! A log line that is one JSON object, read as a message, a level and fields (Wave 24).
//!
//! Every value is kept as the text it had in the line: a number is never parsed, so a large id
//! or a long fraction is shown exactly (rule A8). A line that is not one whole JSON object is not
//! JSON here, and nothing is invented about it.

use serde::Deserialize;
use serde::de::{MapAccess, Visitor};
use serde_json::value::RawValue;
use std::fmt;

/// The keys that hold the message, the level and the time, in the order they are looked for.
const MESSAGE: [&str; 4] = ["msg", "message", "@message", "event"];
const LEVEL: [&str; 4] = ["level", "severity", "lvl", "@level"];
const TIME: [&str; 5] = ["time", "ts", "timestamp", "@timestamp", "datetime"];

/// One JSON log line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JsonLog {
    /// The message, when the line has one.
    pub message: Option<String>,
    /// The level as the line writes it, when it has one as text.
    pub level: Option<String>,
    /// The time as the line writes it, when it has one as text.
    pub time: Option<String>,
    /// The other fields, in the line's order: text without its quotes, anything else as written.
    pub fields: Vec<(String, String)>,
}

/// The members of an object in their order, duplicates included, values as written.
struct Members<'a>(Vec<(String, &'a RawValue)>);

impl<'de: 'a, 'a> Deserialize<'de> for Members<'a> {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Read;
        impl<'de> Visitor<'de> for Read {
            type Value = Vec<(String, &'de RawValue)>;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
                let mut members = Vec::new();
                while let Some(member) = map.next_entry()? {
                    members.push(member);
                }
                Ok(members)
            }
        }
        deserializer.deserialize_map(Read).map(Members)
    }
}

/// A value for the screen: text without its quotes, anything else as written.
fn shown(value: &RawValue) -> String {
    serde_json::from_str::<String>(value.get()).unwrap_or_else(|_| value.get().to_owned())
}

fn text(value: &RawValue) -> Option<String> {
    serde_json::from_str(value.get()).ok()
}

/// Reads `line` as one JSON object; `None` when it is anything else, or an empty object.
pub fn read_json_log(line: &str) -> Option<JsonLog> {
    let line = line.trim();
    if !line.starts_with('{') || !line.ends_with('}') {
        return None;
    }
    let Members(mut members) = serde_json::from_str(line).ok()?;
    if members.is_empty() {
        return None;
    }
    let mut take = |keys: &[&str]| {
        keys.iter().find_map(|key| {
            let at = members
                .iter()
                .position(|(k, v)| k == key && text(v).is_some())?;
            text(members.remove(at).1)
        })
    };
    let message = take(&MESSAGE);
    let level = take(&LEVEL);
    let time = take(&TIME);
    Some(JsonLog {
        message,
        level,
        time,
        fields: members.iter().map(|(k, v)| (k.clone(), shown(v))).collect(),
    })
}

/// The object over several lines, two spaces a step. Only the white space between its parts
/// changes: every key and value stays as it was written.
pub fn pretty_json(line: &str) -> String {
    let mut out = String::with_capacity(line.len().saturating_mul(2));
    let mut depth = 0_usize;
    let (mut in_text, mut escaped) = (false, false);
    let mut chars = line.trim().chars().peekable();
    let new_line = |out: &mut String, depth: usize| {
        out.push('\n');
        // A line from a container may nest very deep; the indent stays readable.
        out.extend(std::iter::repeat_n(' ', depth.min(20).saturating_mul(2)));
    };
    while let Some(c) = chars.next() {
        if in_text {
            out.push(c);
            in_text = escaped || c != '"';
            escaped = !escaped && c == '\\';
            continue;
        }
        match c {
            '"' => {
                in_text = true;
                out.push(c);
            }
            '{' | '[' => {
                while chars.next_if(|n| n.is_whitespace()).is_some() {}
                out.push(c);
                let close = if c == '{' { '}' } else { ']' };
                if let Some(end) = chars.next_if_eq(&close) {
                    out.push(end);
                } else {
                    depth = depth.saturating_add(1);
                    new_line(&mut out, depth);
                }
            }
            '}' | ']' => {
                depth = depth.saturating_sub(1);
                new_line(&mut out, depth);
                out.push(c);
            }
            ',' => {
                out.push(c);
                new_line(&mut out, depth);
            }
            ':' => out.push_str(": "),
            c if c.is_whitespace() => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    //! provenance: derived by hand from RFC 8259 and the approved Wave 24 mock (rows L2). The
    //! lines are fictional.
    use super::*;

    #[test]
    fn a_json_line_is_a_message_a_level_and_fields_in_order() {
        let got = read_json_log(
            r#"{"time":"2026-12-05T14:06:40Z","level":"info","msg":"order queued","order":7731,"upstream":"pay","attempt":{"n":1}}"#,
        )
        .expect("json");
        assert_eq!(got.message.as_deref(), Some("order queued"));
        assert_eq!(got.level.as_deref(), Some("info"));
        assert_eq!(got.time.as_deref(), Some("2026-12-05T14:06:40Z"));
        let fields: Vec<(&str, &str)> = got.fields.iter().map(|(k, v)| (&**k, &**v)).collect();
        assert_eq!(
            fields,
            [
                ("order", "7731"),
                ("upstream", "pay"),
                ("attempt", r#"{"n":1}"#)
            ]
        );
    }

    #[test]
    fn a_number_is_shown_as_it_was_written() {
        // derived: 2^64 + 1 and a 20-digit fraction do not survive a 64-bit float.
        let got = read_json_log(r#"{"id":18446744073709551617,"ratio":0.12345678901234567890}"#)
            .expect("json");
        let values: Vec<&str> = got.fields.iter().map(|(_, v)| v.as_str()).collect();
        assert_eq!(values, ["18446744073709551617", "0.12345678901234567890"]);
        assert_eq!((got.message, got.level), (None, None));
    }

    #[test]
    fn what_is_not_one_whole_object_is_not_json() {
        for line in [
            r#"{"msg":"cut off in the mid"#,
            r#"{"msg":"a"} {"msg":"b"}"#,
            "[1,2]",
            "{}",
            "plain text",
            "",
        ] {
            assert_eq!(read_json_log(line), None, "{line}");
        }
    }

    #[test]
    fn a_numeric_level_stays_a_field() {
        // derived: some loggers write a number; which word it stands for differs, so none is given.
        let got = read_json_log(r#"{"level":30,"msg":"x"}"#).expect("json");
        assert_eq!(got.level, None);
        assert_eq!(got.fields, [("level".to_owned(), "30".to_owned())]);
    }

    #[test]
    fn the_expanded_object_changes_white_space_only() {
        let line = r#"{"a":"x, {y}: \"z\"","n":1e400, "e":[],"o":{"k":[1,2]}}"#;
        let want = "{\n  \"a\": \"x, {y}: \\\"z\\\"\",\n  \"n\": 1e400,\n  \"e\": [],\n  \"o\": {\n    \"k\": [\n      1,\n      2\n    ]\n  }\n}";
        assert_eq!(pretty_json(line), want);
    }
}
