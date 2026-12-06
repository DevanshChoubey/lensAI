//! A release's rendered manifest as objects (rules A1, D5, D7).
//!
//! The manifest is untrusted YAML: `serde_yaml` has its own nesting limit, so a deeply nested
//! document is a parse failure and never a stack overflow. A failure names no content.

use kubecortex_core::ObjectKey;
use serde::Deserialize;
use serde_yaml::{Deserializer, Value};
use std::collections::BTreeMap;

/// Why a manifest could not be turned into objects. Each is a fixed sentence (rule D7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ManifestError {
    /// A document is not valid YAML, or is not an object with a `kind` and a name.
    Invalid,
    /// Two documents have the same kind, namespace and name.
    Duplicate,
}

impl ManifestError {
    pub(super) fn reason(self) -> &'static str {
        match self {
            Self::Invalid => {
                "the stored manifest has a document that is not a Kubernetes object with a kind \
                 and a name"
            }
            Self::Duplicate => {
                "the stored manifest has two objects with the same kind, namespace and name"
            }
        }
    }
}

/// The objects of a manifest by identity, sorted (rule A7).
pub(super) type Objects = BTreeMap<ObjectKey, Value>;

fn text_at<'a>(value: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut at = value;
    for part in path {
        at = at.get(*part)?;
    }
    at.as_str()
}

fn key_of(doc: &Value) -> Option<ObjectKey> {
    let kind = text_at(doc, &["kind"])?;
    let name = text_at(doc, &["metadata", "name"])?;
    if kind.is_empty() || name.is_empty() {
        return None;
    }
    Some(ObjectKey {
        kind: kind.to_owned(),
        namespace: text_at(doc, &["metadata", "namespace"]).map(str::to_owned),
        name: name.to_owned(),
    })
}

/// Splits a multi-document manifest into objects. Empty documents (a lone `---`, comments only)
/// are skipped.
pub(super) fn parse(text: &str) -> Result<Objects, ManifestError> {
    let mut objects = Objects::new();
    for document in Deserializer::from_str(text) {
        let value = Value::deserialize(document).map_err(|_| ManifestError::Invalid)?;
        if value.is_null() {
            continue;
        }
        let key = key_of(&value).ok_or(ManifestError::Invalid)?;
        if objects.insert(key, value).is_some() {
            return Err(ManifestError::Duplicate);
        }
    }
    Ok(objects)
}

/// Whether the object carries `helm.sh/resource-policy: keep` (Helm compares trimmed and
/// lower-cased).
pub(super) fn is_kept(object: &Value) -> bool {
    text_at(
        object,
        &["metadata", "annotations", "helm.sh/resource-policy"],
    )
    .is_some_and(|v| v.trim().eq_ignore_ascii_case("keep"))
}
