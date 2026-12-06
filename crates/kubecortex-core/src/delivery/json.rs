//! Small readers over `serde_json::Value`, so the parsers never index.

use crate::CustomObject;
use serde_json::Value;
use std::time::SystemTime;

/// The value at `path` below a top-level `field` of `object` (`spec`, `status`, ...).
pub(super) fn field<'a>(object: &'a CustomObject, name: &str, path: &[&str]) -> Option<&'a Value> {
    walk(object.fields.get(name)?, path)
}

/// The value at `path` below `value`.
pub(super) fn walk<'a>(value: &'a Value, path: &[&str]) -> Option<&'a Value> {
    let mut at = value;
    for key in path {
        at = at.get(*key)?;
    }
    Some(at)
}

/// A non-empty string at `path`.
pub(super) fn text<'a>(value: &'a Value, path: &[&str]) -> Option<&'a str> {
    walk(value, path)?.as_str().filter(|s| !s.is_empty())
}

/// A non-empty string below a top-level field of the object.
pub(super) fn field_text<'a>(
    object: &'a CustomObject,
    name: &str,
    path: &[&str],
) -> Option<&'a str> {
    field(object, name, path)?
        .as_str()
        .filter(|s| !s.is_empty())
}

/// An array at `path` (empty when absent or not an array).
pub(super) fn items<'a>(value: &'a Value, path: &[&str]) -> &'a [Value] {
    walk(value, path)
        .and_then(Value::as_array)
        .map_or(&[], Vec::as_slice)
}

/// An unsigned count at `path`; a negative or non-integer value is `None`, never clamped.
pub(super) fn count(value: &Value, path: &[&str]) -> Option<u32> {
    walk(value, path)?
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
}

/// An RFC 3339 timestamp at `path`. `None` when absent; a value that does not parse is also
/// `None`, because a time we cannot read is not shown (rule A1).
pub(super) fn time(value: &Value, path: &[&str]) -> Option<SystemTime> {
    let text = text(value, path)?;
    let stamp: jiff::Timestamp = text.parse().ok()?;
    SystemTime::try_from(stamp).ok()
}

#[cfg(test)]
pub(super) mod tests {
    use crate::CustomObject;
    use serde_json::Value;
    use std::collections::BTreeMap;

    /// A custom object with the given top-level fields, for the parsers' tests.
    pub(crate) fn object(ns: &str, name: &str, rv: &str, fields: Value) -> CustomObject {
        CustomObject {
            namespace: Some(ns.to_owned()),
            name: name.to_owned(),
            resource_version: rv.to_owned(),
            created: None,
            labels: BTreeMap::new(),
            annotations: BTreeMap::new(),
            fields: match fields {
                Value::Object(map) => map.into_iter().collect(),
                Value::Null
                | Value::Bool(_)
                | Value::Number(_)
                | Value::String(_)
                | Value::Array(_) => BTreeMap::new(),
            },
            lifecycle: crate::operators::ObjectLifecycle::default(),
        }
    }
}
