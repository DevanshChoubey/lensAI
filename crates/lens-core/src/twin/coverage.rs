//! Coverage: what each detector run could and could not read, per context and namespace. A
//! namespace the twin cannot read is "could not check", never healthy (rule A1).

use crate::{ContextId, Freshness};
use serde::{Deserialize, Serialize};
use std::time::SystemTime;

/// Why a namespace or context was not checked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NotCheckedReason {
    /// The credentials may not list it (RBAC).
    Forbidden,
    /// The context is signed out.
    SignedOut,
    /// The engine does not handle it, with the reason.
    Unsupported {
        /// What is not handled.
        reason: String,
    },
    /// A detector's input is not available (for example an interface request is not built).
    InputMissing {
        /// What is missing.
        reason: String,
    },
    /// The twin is paused.
    Paused,
    /// The twin has not been started.
    NotStarted,
}

impl NotCheckedReason {
    /// The reason in words, for the "What was checked" table.
    pub fn text(&self) -> String {
        match self {
            Self::Forbidden => "Could not check: the credentials may not list it.".to_owned(),
            Self::SignedOut => "Could not check: signed out.".to_owned(),
            Self::Unsupported { reason } => format!("Could not check: not supported, {reason}."),
            Self::InputMissing { reason } => format!("Could not check: {reason}."),
            Self::Paused => "Not checked: the twin is paused.".to_owned(),
            Self::NotStarted => "Not checked: the twin has not been started.".to_owned(),
        }
    }
}

/// The result for one namespace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NamespaceResult {
    /// Every detector that applies ran over it.
    Checked,
    /// It was not checked, and why.
    NotChecked(NotCheckedReason),
}

/// One row of the "What was checked" table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamespaceCoverage {
    /// The namespace.
    pub name: String,
    /// What happened.
    pub result: NamespaceResult,
}

/// What the last run covered on one context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Coverage {
    /// The context.
    pub context: ContextId,
    /// Its namespaces, sorted by name.
    pub namespaces: Vec<NamespaceCoverage>,
    /// When the run happened.
    pub ran_at: SystemTime,
    /// How current its inputs were.
    pub freshness: Freshness,
}
