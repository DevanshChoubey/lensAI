//! Kubeconfig contexts as the app lists them (rule A2: the active context is always visible).

use crate::context_display::ContextDisplay;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;

/// A kubeconfig context, named as in the kubeconfig. Unique across the files the app loaded.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct ContextId(pub String);

impl ContextId {
    /// The context's name as written in the kubeconfig.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ContextId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// One context read from a kubeconfig file. Reading it contacts no cluster (rule D6).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ContextInfo {
    /// The context's name.
    pub id: ContextId,
    /// The cluster entry it points at.
    pub cluster: String,
    /// The API server URL from the cluster entry, as written.
    pub server: String,
    /// The user entry it points at.
    pub user: String,
    /// The default namespace the context names, if any.
    pub namespace: Option<String>,
    /// The file the context was read from.
    pub source: PathBuf,
    /// Whether the file's `current-context` names it.
    pub is_current: bool,
}

impl ContextInfo {
    /// How the context is named on screen; `alias` is the user's own name for it, if set.
    pub fn display(&self, alias: Option<&str>) -> ContextDisplay {
        ContextDisplay::of(self.id.as_str(), alias)
    }
}

/// Which namespaces a namespaced query covers.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum NamespaceScope {
    /// Every namespace the user may list.
    All,
    /// One namespace.
    One(String),
}
