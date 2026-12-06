//! What every delivery action shares: the subresource a patch is sent to, the reason an action
//! is refused, and the warnings a confirmation shows.

use serde::{Deserialize, Serialize};

/// Where a merge patch is sent. A custom resource with a `status` subresource ignores `status`
/// changes sent to the main resource, and ignores everything but `status` sent to the
/// subresource (Kubernetes docs, "Custom Resources: Status subresource"), so each action names
/// the one it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum PatchSubresource {
    /// The object itself (`spec`, `metadata`, and `operation` for an Argo CD Application).
    Main,
    /// The `status` subresource.
    Status,
}

impl PatchSubresource {
    /// The word shown in a confirmation: where the patch lands.
    pub fn label(self) -> &'static str {
        match self {
            Self::Main => "the object",
            Self::Status => "the status subresource",
        }
    }
}

/// An action that cannot be requested now, and why. Shown on the disabled button (rule A1):
/// nothing is sent and nothing is guessed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, Serialize, Deserialize)]
#[error("{reason}")]
pub struct Refusal {
    /// Why, in words for the user.
    pub reason: String,
}

impl Refusal {
    /// A refusal with this reason.
    pub fn new(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
        }
    }
}

/// The kinds of warning a delivery confirmation can carry. Closed (rule A3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum WarningKind {
    /// The application owns objects the cluster shows as out of sync; a sync replaces live values.
    ManagedObjectsOverwritten,
    /// The rollout's analysis is failing; promoting does not stop or fix it.
    AnalysisFailing,
    /// The object is suspended, so its controller ignores the request.
    Suspended,
    /// A repeat of a request the object still carries.
    AlreadyRequested,
    /// Wave 29: an owner (an Argo CD `ApplicationSet`) may set the change back.
    OwnerMayRevert,
    /// Wave 29: the request can restart pods or drop live fields.
    Disruptive,
}

/// One warning in a confirmation: a title and the lines under it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryWarning {
    /// Which warning.
    pub kind: WarningKind,
    /// The heading.
    pub title: String,
    /// The lines under it, in order.
    pub lines: Vec<String>,
}
