//! A secret as the lists and the reveal check read it: names and sizes, never values (D7).
//!
//! The typed `k8s_openapi` `Secret` decodes every value into memory and prints them in its
//! `Debug`, so the list, the detail and the reveal check read this shape instead. Its value type
//! keeps only the decoded length, worked out from the base64 text without decoding it, and has
//! no way to hand the text back.

use crate::kube_backend::convert::RowError;
use crate::kube_backend::raw_watch::{Converted, Key};
use kubecortex_core::{SecretKey, SecretRow};
use kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::{ObjectMeta, Time};
use kubecortex_kube::k8s_openapi::{Metadata, NamespaceResourceScope, Resource};
use serde::de::{self, Deserialize, Deserializer, Visitor};
use std::collections::BTreeMap;
use std::fmt;

/// The decoded size of a base64 value in bytes, or `None` when the text is not standard padded
/// base64 (RFC 4648 section 4: groups of four characters from `A-Za-z0-9+/`, with at most two
/// `=` at the end, as the API server writes a `[]byte` field). Integer arithmetic only.
pub(super) fn base64_decoded_len(text: &str) -> Option<u64> {
    let bytes = text.as_bytes();
    let length = bytes.len();
    if !length.is_multiple_of(4) {
        return None;
    }
    let padding = bytes.iter().rev().take_while(|b| **b == b'=').count();
    if padding > 2 {
        return None;
    }
    let body = bytes.get(..length - padding)?;
    let valid = body
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || *b == b'+' || *b == b'/');
    if !valid {
        return None;
    }
    let groups = u64::try_from(length / 4).ok()?;
    groups
        .checked_mul(3)?
        .checked_sub(u64::try_from(padding).ok()?)
}

/// The size of one value; `None` when the API sent text that is not base64.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct ValueSize(pub(super) Option<u64>);

struct SizeVisitor;

impl Visitor<'_> for SizeVisitor {
    type Value = ValueSize;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a base64 string")
    }

    // Nothing here puts the text into an error: only its length is read.
    fn visit_str<E: de::Error>(self, text: &str) -> Result<ValueSize, E> {
        Ok(ValueSize(base64_decoded_len(text)))
    }
}

impl<'de> Deserialize<'de> for ValueSize {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(SizeVisitor)
    }
}

/// A secret without its values: the metadata, the type and the size of every value.
#[derive(Clone, serde::Deserialize)]
pub(super) struct SecretMeta {
    pub(super) metadata: ObjectMeta,
    #[serde(default)]
    pub(super) data: Option<BTreeMap<String, ValueSize>>,
    #[serde(default, rename = "type")]
    pub(super) type_: Option<String>,
}

// Hand-written so that nothing which formats a `SecretMeta` can show more than names and sizes.
impl fmt::Debug for SecretMeta {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let keys: Vec<(&String, Option<u64>)> =
            self.data.iter().flatten().map(|(k, v)| (k, v.0)).collect();
        f.debug_struct("SecretMeta")
            .field("name", &self.metadata.name)
            .field("namespace", &self.metadata.namespace)
            .field("keys_and_sizes", &keys)
            .finish_non_exhaustive()
    }
}

impl Resource for SecretMeta {
    const API_VERSION: &'static str = "v1";
    const GROUP: &'static str = "";
    const KIND: &'static str = "Secret";
    const VERSION: &'static str = "v1";
    const URL_PATH_SEGMENT: &'static str = "secrets";
    type Scope = NamespaceResourceScope;
}

impl Metadata for SecretMeta {
    type Ty = ObjectMeta;

    fn metadata(&self) -> &ObjectMeta {
        &self.metadata
    }

    fn metadata_mut(&mut self) -> &mut ObjectMeta {
        &mut self.metadata
    }
}

/// The row of one secret: key names and sizes, sorted by name (`BTreeMap` order, rule A7). A
/// value that is not base64 fails the row naming the key, never a size of 0.
pub(super) fn secret_row(secret: &SecretMeta) -> Result<SecretRow, String> {
    let name = secret.metadata.name.clone().ok_or("it has no name")?;
    let namespace = secret
        .metadata
        .namespace
        .clone()
        .ok_or("it has no namespace")?;
    let mut keys = Vec::new();
    for (key, size) in secret.data.iter().flatten() {
        let bytes = size
            .0
            .ok_or_else(|| format!("the value of key {key:?} is not base64"))?;
        keys.push(SecretKey {
            name: key.clone(),
            bytes,
        });
    }
    let created = match secret.metadata.creation_timestamp.as_ref() {
        None => None,
        Some(Time(ts)) => Some(
            crate::kube_backend::convert::system_time(*ts)
                .ok_or_else(|| format!("creation time {ts} is not a usable time"))?,
        ),
    };
    Ok(SecretRow {
        name,
        namespace,
        // `type` "Defaults to Opaque" (Secret v1 reference).
        type_: secret.type_.clone().unwrap_or_else(|| "Opaque".to_owned()),
        keys,
        created,
    })
}

/// A secret's key and row.
pub(super) fn convert(secret: &SecretMeta) -> Converted<SecretRow> {
    let namespace = secret.metadata.namespace.clone().unwrap_or_default();
    let name = secret.metadata.name.clone().unwrap_or_default();
    let key: Key = (namespace.clone(), name.clone());
    let row = secret_row(secret).map_err(|problem| RowError {
        kind: "Secret",
        name: format!("{namespace}/{name}"),
        problem,
    });
    (key, row)
}
