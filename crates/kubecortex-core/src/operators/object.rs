//! A custom object as the generic watcher reports it, and the address of a gated patch.

use crate::ContextId;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::SystemTime;

/// One instance of a custom kind. Every task of Wave 10 reads its own fields from `fields`
/// (`spec`, `status`, `operation`, ...), so the watcher stays generic.
///
/// Top-level `data`, `stringData` and `binaryData` are dropped by the watcher (rule D7): the
/// watcher reads custom kinds, and a payload that looks like a Secret's never reaches a screen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomObject {
    /// The namespace; `None` for a cluster-scoped kind.
    pub namespace: Option<String>,
    /// The name.
    pub name: String,
    /// `metadata.resourceVersion`, the version a gated patch binds to (rule A5).
    pub resource_version: String,
    /// `metadata.creationTimestamp`, when the server sent one that parses.
    pub created: Option<SystemTime>,
    /// `metadata.labels`.
    pub labels: BTreeMap<String, String>,
    /// `metadata.annotations`.
    pub annotations: BTreeMap<String, String>,
    /// The other top-level fields of the object by name (not `apiVersion`, `kind`, `metadata`).
    pub fields: BTreeMap<String, Value>,
    /// Wave 29: `metadata.deletionTimestamp`, `finalizers` and `ownerReferences`, for a deletion
    /// in progress and an owning `ApplicationSet`. Empty when the server sent none.
    #[serde(default)]
    pub lifecycle: ObjectLifecycle,
}

/// The parts of `metadata` that say whether an object is going away and who owns it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectLifecycle {
    /// `metadata.deletionTimestamp`: set once a delete was asked for and finalizers still hold
    /// the object.
    pub deleting_since: Option<SystemTime>,
    /// `metadata.finalizers`, in the server's order.
    pub finalizers: Vec<String>,
    /// `metadata.ownerReferences`, as kind and name, in the server's order.
    pub owners: Vec<OwnerMark>,
}

/// One owner reference: the owner's kind and name.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct OwnerMark {
    /// The owner's kind, for example `ApplicationSet`.
    pub kind: String,
    /// The owner's name.
    pub name: String,
}

/// What a gated merge patch is aimed at: one custom (or any) object by group, version, kind,
/// plural, namespace and name. The plural is required because the URL is built from it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct GatedPatchTarget {
    /// The context.
    pub context: ContextId,
    /// The API group (empty for the core group).
    pub group: String,
    /// The version.
    pub version: String,
    /// The kind, for example `Application`.
    pub kind: String,
    /// The plural resource name, for example `applications`.
    pub plural: String,
    /// The namespace; `None` for a cluster-scoped kind.
    pub namespace: Option<String>,
    /// The object's name.
    pub name: String,
}
