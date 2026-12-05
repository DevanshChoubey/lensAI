//! Kubernetes fields as words (Wave 25). Every field has some rendering, so a field the app has
//! no words for is still listed (rules A1, A9).

use super::{Place, obj};
use kubecortex_core::{DetailsFact, DetailsSection, DetailsValue, ObjectRef, ResourceKind};
use kubecortex_core::{DetailsPart, Tone};
use kubecortex_kube::k8s_openapi::serde_json::{Map, Value};

/// The annotation `kubectl apply` keeps a copy of the whole object in, for a Secret with its
/// values (rule D7).
pub(super) const LAST_APPLIED: &str = "kubectl.kubernetes.io/last-applied-configuration";

pub(super) fn text(value: impl Into<String>) -> DetailsValue {
    DetailsValue::Text(value.into())
}

pub(super) fn fact(label: impl Into<String>, lines: Vec<DetailsValue>) -> DetailsFact {
    DetailsFact {
        label: label.into(),
        lines,
    }
}

/// A closed section with a count as its gist.
pub(super) fn section(
    title: &str,
    gist: impl Into<String>,
    parts: Vec<DetailsPart>,
) -> DetailsSection {
    DetailsSection {
        title: title.to_owned(),
        gist: gist.into(),
        tone: None,
        open: false,
        parts,
    }
}

impl SectionExt for DetailsSection {}

/// Small changes to a [`DetailsSection`] as it is built.
pub(super) trait SectionExt: Into<DetailsSection> {
    fn opened(self) -> DetailsSection {
        DetailsSection {
            open: true,
            ..self.into()
        }
    }

    fn toned(self, tone: Option<Tone>) -> DetailsSection {
        DetailsSection {
            tone,
            ..self.into()
        }
    }
}

/// An API field name as a heading: `terminationGracePeriodSeconds` is "Termination grace period
/// seconds". Words written in capitals stay so (`podIP` is "Pod IP").
pub(super) fn heading(field: &str) -> String {
    let chars: Vec<char> = field.chars().collect();
    let mut words: Vec<String> = Vec::new();
    for (i, c) in chars.iter().enumerate() {
        let before = i.checked_sub(1).and_then(|p| chars.get(p));
        let next_is_lower = chars
            .get(i + 1)
            .is_some_and(|n| n.is_lowercase() && *n != 's');
        let starts = c.is_uppercase() && before.is_some_and(|b| !b.is_uppercase() || next_is_lower);
        match words.last_mut() {
            Some(word) if !starts => word.push(*c),
            Some(_) | None => words.push(c.to_string()),
        }
    }
    let mut out = String::new();
    for word in words {
        let lower = word.to_lowercase();
        let first = out.is_empty();
        if !first {
            out.push(' ');
        }
        if word.chars().filter(|c| c.is_uppercase()).count() > 1 {
            out.push_str(&word);
        } else if [
            "api", "dns", "ip", "uid", "id", "os", "pid", "ipc", "tls", "csi",
        ]
        .contains(&lower.as_str())
        {
            out.push_str(&lower.to_uppercase());
        } else if first {
            let mut rest = lower.chars();
            out.extend(rest.next().into_iter().flat_map(char::to_uppercase));
            out.push_str(rest.as_str());
        } else {
            out.push_str(&lower);
        }
    }
    out
}

/// The parts of a value that hold something, each with its path (`rollingUpdate.maxSurge`). An
/// empty object or list is a leaf: in Kubernetes `podSelector: {}` selects every pod.
fn leaves(path: &str, value: &Value, out: &mut Vec<(String, String)>) {
    match value {
        Value::Null => {}
        Value::Object(map) if !map.is_empty() => {
            for (key, inner) in map {
                let path = if path.is_empty() {
                    key.clone()
                } else {
                    format!("{path}.{key}")
                };
                if key == LAST_APPLIED {
                    out.push((path, "not shown".to_owned()));
                } else {
                    leaves(&path, inner, out);
                }
            }
        }
        Value::Object(_)
        | Value::Array(_)
        | Value::String(_)
        | Value::Bool(_)
        | Value::Number(_) => {
            out.push((path.to_owned(), inline(value)));
        }
    }
}

/// A value on one line.
pub(super) fn inline(value: &Value) -> String {
    match value {
        Value::Null => String::new(),
        Value::String(s) if s.is_empty() => "\"\"".to_owned(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => if *b { "yes" } else { "no" }.to_owned(),
        Value::Number(n) => n.to_string(),
        Value::Array(list) if list.is_empty() => "[] (empty)".to_owned(),
        Value::Array(list) => list
            .iter()
            .map(|item| {
                if item.is_object() {
                    format!("({})", inline(item))
                } else {
                    inline(item)
                }
            })
            .collect::<Vec<_>>()
            .join(", "),
        Value::Object(map) if map.is_empty() => "{} (empty)".to_owned(),
        Value::Object(_) => {
            let mut all = Vec::new();
            leaves("", value, &mut all);
            all.into_iter()
                .map(|(path, value)| format!("{path}: {value}"))
                .collect::<Vec<_>>()
                .join("; ")
        }
    }
}

/// A value on as many lines as it has parts.
pub(super) fn lines(value: &Value) -> Vec<DetailsValue> {
    match value {
        Value::Array(list) if !list.is_empty() => list.iter().map(|v| text(inline(v))).collect(),
        Value::Object(map) if !map.is_empty() => {
            let mut all = Vec::new();
            leaves("", value, &mut all);
            all.into_iter()
                .map(|(path, value)| text(format!("{path}: {value}")))
                .collect()
        }
        Value::Null
        | Value::Bool(_)
        | Value::Number(_)
        | Value::String(_)
        | Value::Array(_)
        | Value::Object(_) => {
            vec![text(inline(value))]
        }
    }
}

/// Every field of `object` except `shown`, which the caller draws itself.
pub(super) fn rest(object: &Value, shown: &[&str]) -> Vec<DetailsFact> {
    object
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, value)| !value.is_null() && !shown.contains(&key.as_str()))
        .map(|(key, value)| fact(heading(key), lines(value)))
        .collect()
}

/// `, ` and the remaining fields of `object` on one line, or nothing.
pub(super) fn and_rest(object: &Value, shown: &[&str]) -> String {
    let left: Map<String, Value> = object
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, value)| !value.is_null() && !shown.contains(&key.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    if left.is_empty() {
        String::new()
    } else {
        format!(", {}", inline(&Value::Object(left)))
    }
}

/// A named object, linked when the app has its kind.
pub(super) fn reference(
    of: &ObjectRef,
    kind: ResourceKind,
    before: &str,
    name: &str,
    after: String,
) -> DetailsValue {
    let place = (&of.context, of.namespace.as_ref());
    reference_in(place, kind, before, name, after)
}

/// The same, from where the object that names it is.
pub(super) fn reference_in(
    (context, namespace): Place<'_>,
    kind: ResourceKind,
    before: &str,
    name: &str,
    after: String,
) -> DetailsValue {
    let namespace = if kind.is_namespaced() {
        namespace.cloned()
    } else {
        None
    };
    let target =
        (!name.is_empty() && kind.is_namespaced() == namespace.is_some()).then(|| ObjectRef {
            context: context.clone(),
            namespace,
            kind,
            name: name.to_owned(),
        });
    DetailsValue::Ref {
        before: before.to_owned(),
        name: name.to_owned(),
        target,
        after,
    }
}

/// The kind the app knows under this `apiVersion` and `kind`.
pub(super) fn known_kind(api_version: &str, kind: &str) -> Option<ResourceKind> {
    ResourceKind::ALL
        .into_iter()
        .find(|k| k.as_str() == kind && k.api_version() == api_version)
}

/// Keys and values the user wrote, the copy `kubectl apply` keeps left out. `secret` withholds
/// every value: a Secret's annotations can hold what its data holds.
pub(super) fn pairs(map: &Value, secret: bool) -> Vec<DetailsFact> {
    map.as_object()
        .into_iter()
        .flatten()
        .map(|(key, value)| {
            let shown = value.as_str().map_or_else(|| inline(value), str::to_owned);
            let line = if secret || key == LAST_APPLIED {
                DetailsValue::Withheld {
                    bytes: u64::try_from(shown.len()).unwrap_or(u64::MAX),
                    reason: if secret {
                        "it can hold the Secret's values"
                    } else {
                        "it is a copy of the object"
                    }
                    .to_owned(),
                }
            } else {
                value_or_empty(&shown)
            };
            fact(key.clone(), vec![line])
        })
        .collect()
}

pub(super) fn value_or_empty(value: &str) -> DetailsValue {
    if value.is_empty() {
        DetailsValue::Unset("empty".to_owned())
    } else {
        text(value)
    }
}

/// `1 container`, `2 containers`.
pub(super) fn count(n: usize, one: &str) -> String {
    let s = if n == 1 { "" } else { "s" };
    format!("{n} {one}{s}")
}

/// A Kubernetes quantity with its resource, the number as it was written: `250m CPU`, `256 MiB`.
pub(super) fn quantity(resource: &str, amount: &str) -> String {
    let binary = amount.ends_with('i').then(|| {
        let cut = amount.len().saturating_sub(2);
        let (number, unit) = amount.split_at_checked(cut).unwrap_or((amount, ""));
        format!("{number} {unit}B")
    });
    match (resource, binary) {
        ("cpu", _) => format!("{amount} CPU"),
        ("memory", Some(size)) => size,
        ("memory", None) => format!("{amount} memory"),
        (other, Some(size)) => format!("{size} {other}"),
        (other, None) => format!("{amount} {other}"),
    }
}

/// `requests` or `limits` on one line; `None` when nothing is set.
pub(super) fn quantities(map: &Value) -> Option<String> {
    let all: Vec<String> = map
        .as_object()?
        .iter()
        .map(|(resource, amount)| quantity(resource, &inline(amount)))
        .collect();
    (!all.is_empty()).then(|| all.join(", "))
}

/// The length of an object or list field.
pub(super) fn len(value: &Value, key: &str) -> usize {
    match obj(value, key) {
        Value::Array(list) => list.len(),
        Value::Object(map) => map.len(),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => 0,
    }
}
