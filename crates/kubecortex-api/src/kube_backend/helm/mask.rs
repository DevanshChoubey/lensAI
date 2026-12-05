//! Screening an object before its lines can reach a diff (rule D7).
//!
//! Masking works on the parsed YAML of both revisions, before any line diff, so a hidden value
//! cannot come back through a removed line, an unchanged line, a block scalar or an added object.
//! It is a name heuristic and the screen says so: other values appear as the chart rendered
//! them. A hidden value is replaced by one of three markers; which one tells the diff whether
//! the value differs between the two revisions, without carrying the value.

use serde_yaml::Value;

/// The value is hidden and differs from (or is absent in) the other revision, old side.
pub(super) const OLD: &str = "__lens_hidden_old__";
/// The same, new side.
pub(super) const NEW: &str = "__lens_hidden_new__";
/// The value is hidden and the same in both revisions.
pub(super) const SAME: &str = "__lens_hidden_same__";

/// Words that make an env or `ConfigMap` name sensitive, matched case-insensitively.
const SENSITIVE: [&str; 8] = [
    "pass",
    "secret",
    "token",
    "key",
    "credential",
    "auth",
    "cert",
    "private",
];

/// Past this depth a subtree is hidden whole. `serde_yaml` refuses deeper documents, so this is a
/// second guard on the recursion.
const MAX_DEPTH: usize = 160;

/// Which revision a tree is.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Old,
    New,
}

#[derive(Clone, Copy, Default)]
struct Ctx {
    cm_data: bool,
    env_seq: bool,
    env_item: bool,
}

pub(super) fn sensitive_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    SENSITIVE.iter().any(|word| lower.contains(word))
}

/// Whether a string holds a URL with userinfo (`scheme://user:pass@host`).
pub(in crate::kube_backend) fn has_userinfo(text: &str) -> bool {
    text.match_indices("://").any(|(at, _)| {
        text.get(at.saturating_add(3)..).is_some_and(|rest| {
            let authority = rest
                .split(|c: char| c == '/' || c == '?' || c == '#' || c.is_whitespace())
                .next()
                .unwrap_or_default();
            authority.contains('@')
        })
    })
}

/// `object` with every sensitive value replaced by a marker. `other` is the same object in the
/// other revision, when there is one.
pub(super) fn mask(object: &Value, other: Option<&Value>, side: Side) -> Value {
    let cm = object.get("kind").and_then(Value::as_str) == Some("ConfigMap");
    Walker { side, cm }.walk(object, other, Ctx::default(), 0)
}

struct Walker {
    side: Side,
    cm: bool,
}

impl Walker {
    fn hide(&self, value: &Value, other: Option<&Value>) -> Value {
        let marker = match other {
            Some(o) if o == value => SAME,
            Some(_) | None => match self.side {
                Side::Old => OLD,
                Side::New => NEW,
            },
        };
        Value::String(marker.to_owned())
    }

    fn walk(&self, value: &Value, other: Option<&Value>, ctx: Ctx, depth: usize) -> Value {
        if depth > MAX_DEPTH {
            return self.hide(value, other);
        }
        match value {
            Value::String(text) if has_userinfo(text) => self.hide(value, other),
            Value::Mapping(map) => {
                let env_name = ctx
                    .env_item
                    .then(|| value.get("name").and_then(Value::as_str))
                    .flatten();
                let mut out = serde_yaml::Mapping::new();
                for (key, child) in map {
                    let key_text = key.as_str().unwrap_or_default();
                    let other_child = other.and_then(|o| o.get(key));
                    let hidden = (ctx.cm_data && sensitive_name(key_text))
                        || (key_text == "value" && env_name.is_some_and(sensitive_name));
                    let next = if hidden {
                        self.hide(child, other_child)
                    } else {
                        let ctx = Ctx {
                            cm_data: self.cm
                                && depth == 0
                                && matches!(key_text, "data" | "binaryData"),
                            env_seq: key_text == "env",
                            env_item: false,
                        };
                        self.walk(child, other_child, ctx, depth.saturating_add(1))
                    };
                    out.insert(key.clone(), next);
                }
                Value::Mapping(out)
            }
            Value::Sequence(items) => Value::Sequence(
                items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| {
                        let other_item = other.and_then(|o| o.get(i));
                        let ctx = Ctx {
                            env_item: ctx.env_seq,
                            ..Ctx::default()
                        };
                        self.walk(item, other_item, ctx, depth.saturating_add(1))
                    })
                    .collect(),
            ),
            Value::Null
            | Value::Bool(_)
            | Value::Number(_)
            | Value::String(_)
            | Value::Tagged(_) => value.clone(),
        }
    }
}
