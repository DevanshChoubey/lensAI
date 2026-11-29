//! Custom resources (Wave 4): what discovery finds and what an instance list looks like.
//! `ResourceKind` stays closed (rule A3), so a custom kind travels as a [`CrdKind`].

use crate::KindRow;
use serde::{Deserialize, Serialize};

/// Whether the user may list a discovered kind. Decided by a `SelfSubjectAccessReview` or by a
/// 403 on list, never guessed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Access {
    /// The list is allowed.
    Listable,
    /// RBAC refuses the list. Shown as "forbidden", not as an empty kind.
    Forbidden,
}

/// One kind served by a custom resource definition.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CrdKind {
    /// The API group, for example `cert-manager.io`.
    pub group: String,
    /// The served version, for example `v1`.
    pub version: String,
    /// The kind, for example `Certificate`.
    pub kind: String,
    /// The plural resource name used in URLs, for example `certificates`.
    pub plural: String,
    /// Whether instances live in namespaces.
    pub namespaced: bool,
    /// Whether the user may list instances.
    pub access: Access,
}

/// The kinds of one API group, as discovery found them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiGroupKinds {
    /// The API group.
    pub group: String,
    /// Its kinds, sorted by kind (rule A7).
    pub kinds: Vec<CrdKind>,
}

/// The instances of one custom kind, with the columns the server printed for them. The columns
/// travel with the rows because they differ per kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomList {
    /// The column headings, `Name` first. When the server could not give printer columns these
    /// are `Name`, `Namespace`, `Age` only.
    pub columns: Vec<String>,
    /// One row per instance; `cells` follow `columns`. `kind` is `None` on each row.
    pub rows: Vec<KindRow>,
}
