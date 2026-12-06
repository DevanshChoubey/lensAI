//! The detail panel of a generic list's row (Wave 4): facts, then sections (Service endpoints,
//! Ingress rules and TLS, Job pods, `CronJob` runs, HPA target, PVC volume, `RoleBinding` subjects).
//! Built in `kubecortex-api`; the UI only draws it (rule C5).

use crate::{Cell, KindRow, ObjectRef, Tone};
use serde::{Deserialize, Serialize};

/// A link from a detail to another object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObjectLink {
    /// The object it opens.
    pub target: ObjectRef,
    /// The text shown.
    pub label: String,
    /// A colour, when the link carries a status (a ready or not-ready endpoint).
    pub tone: Option<Tone>,
    /// A muted word after the label: a service endpoint's IP address, how long a TLS certificate
    /// has left. `None` when the backend has no exact figure (never a guess).
    pub detail: Option<String>,
}

/// The body of one detail section.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SectionBody {
    /// A small table.
    Rows {
        /// The column headings.
        columns: Vec<String>,
        /// One row of cells per line, in column order.
        rows: Vec<Vec<Cell>>,
    },
    /// Links to other objects.
    Links(Vec<ObjectLink>),
    /// Coloured words.
    Pills(Vec<(Tone, String)>),
    /// One sentence of prose.
    Note(String),
}

/// A titled part of a detail panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetailSection {
    /// The heading.
    pub title: String,
    /// What it shows.
    pub body: SectionBody,
}

/// What the detail panel of one row shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindDetail {
    /// The row the panel was opened from, as it is now.
    pub row: KindRow,
    /// The facts under the title: a label and a cell each.
    pub facts: Vec<(String, Cell)>,
    /// The sections under the facts, in order.
    pub sections: Vec<DetailSection>,
}
