//! Small readers over an object's JSON, shared by the Gateway API and admission parsers
//! (Wave 13, task 13a). They never panic and never guess: a missing field is `None` or empty.

use super::convert::parse_time;
use kubecortex_core::{CondState, GwCondition, Known};
use kubecortex_kube::k8s_openapi::serde_json::Value;
use std::time::SystemTime;

/// A string field.
pub(super) fn text<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key).and_then(Value::as_str)
}

/// A string field as owned text, empty when absent.
pub(super) fn text_or_empty(v: &Value, key: &str) -> String {
    text(v, key).unwrap_or_default().to_owned()
}

/// An integer field.
pub(super) fn int(v: &Value, key: &str) -> Option<i64> {
    v.get(key).and_then(Value::as_i64)
}

/// An array field, empty when absent or not an array.
pub(super) fn items<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    v.get(key)
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
}

/// An array of strings; non-string entries are skipped.
pub(super) fn strings(v: &Value, key: &str) -> Vec<String> {
    items(v, key)
        .iter()
        .filter_map(|s| s.as_str().map(str::to_owned))
        .collect()
}

/// An object field, or `Null` when absent (so chained reads stay simple).
pub(super) fn obj<'a>(v: &'a Value, key: &str) -> &'a Value {
    v.get(key).unwrap_or(&Value::Null)
}

/// `metadata.name`, `metadata.namespace` and `metadata.creationTimestamp` of an object.
pub(super) struct Meta {
    pub(super) namespace: Option<String>,
    pub(super) name: String,
    pub(super) created: Option<SystemTime>,
}

/// Reads the metadata; a missing name or a timestamp that is not RFC 3339 is an error naming
/// what is wrong (a guessed row would be a wrong value).
pub(super) fn meta(v: &Value) -> Result<Meta, String> {
    let m = obj(v, "metadata");
    let name = text(m, "name")
        .ok_or("an object has no metadata.name")?
        .to_owned();
    let created = match text(m, "creationTimestamp") {
        Some(t) => Some(
            parse_time(t)
                .ok_or_else(|| format!("{name}: creationTimestamp '{t}' is not a valid time"))?,
        ),
        None => None,
    };
    Ok(Meta {
        namespace: text(m, "namespace").map(str::to_owned),
        name,
        created,
    })
}

/// `conditions` of an object with the status parsed closed (`True`, `False`, `Unknown`); the
/// reason and message stay as written.
pub(super) fn conditions(v: &Value) -> Vec<GwCondition> {
    items(v, "conditions")
        .iter()
        .map(|c| GwCondition {
            kind: text_or_empty(c, "type"),
            status: match text(c, "status") {
                Some(s) => CondState::parse("condition status", s),
                None => Known::Unsupported {
                    reason: "condition has no status".to_owned(),
                },
            },
            reason: text_or_empty(c, "reason"),
            message: text_or_empty(c, "message"),
        })
        .collect()
}
