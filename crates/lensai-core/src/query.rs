//! The result every query and watch returns (rule A1): a value with its freshness and scope,
//! `Unsupported`, or a typed error. Never an empty list standing in for "could not tell".

use crate::NamespaceScope;
use crate::{ContextId, Freshness};
use serde::{Deserialize, Serialize};
use std::fmt;

/// How much of what was asked a value covers (rule A1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ResultScope {
    /// Everything that was asked.
    Complete,
    /// Only part of it. `missing` names what is left out, for example forbidden namespaces.
    Partial {
        /// What the value does not cover, sorted (rule A7).
        missing: Vec<String>,
    },
    /// Several namespaces were asked one by one and not all of them are current and complete.
    /// Says what each one is, so a screen can mark rows and name what is missing.
    Namespaces {
        /// Every namespace asked, in the order of the scope.
        parts: Vec<NamespacePart>,
    },
}

/// One namespace of a list that was asked for several ([`ResultScope::Namespaces`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamespacePart {
    /// The namespace.
    pub namespace: String,
    /// What it answered.
    pub state: PartState,
}

/// What one namespace answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum PartState {
    /// Its rows are in the list.
    Answered {
        /// How current its rows are.
        freshness: Freshness,
        /// What its own answer leaves out; none when it is complete.
        missing: Vec<String>,
    },
    /// No answer yet. Its rows are not in the list.
    Connecting,
    /// The request failed. Its rows are not in the list.
    Failed {
        /// The kind of failure.
        kind: QueryErrorKind,
        /// The server's or client's message.
        message: String,
    },
    /// Not handled there. Its rows are not in the list.
    Unsupported {
        /// What is not handled.
        reason: String,
    },
}

impl PartState {
    /// Whether the namespace's rows are in the list.
    #[must_use]
    pub fn answered(&self) -> bool {
        match self {
            Self::Answered { .. } => true,
            Self::Connecting | Self::Failed { .. } | Self::Unsupported { .. } => false,
        }
    }
}

impl ResultScope {
    /// What the value leaves out, sorted, or `None` when it covers everything that was asked. A
    /// namespace that stopped updating is not left out: its rows are there, and the freshness
    /// says how old.
    #[must_use]
    pub fn missing(&self) -> Option<Vec<String>> {
        match self {
            Self::Complete => None,
            Self::Partial { missing } => Some(missing.clone()),
            Self::Namespaces { parts } => {
                let mut out: Vec<String> = parts.iter().flat_map(NamespacePart::missing).collect();
                out.sort();
                (!out.is_empty()).then_some(out)
            }
        }
    }

    /// Whether something that was asked is left out.
    #[must_use]
    pub fn is_partial(&self) -> bool {
        match self {
            Self::Complete => false,
            Self::Partial { .. } => true,
            Self::Namespaces { .. } => self.missing().is_some(),
        }
    }

    /// The namespaces of `asked` that answered: what "none found" may be said of.
    #[must_use]
    pub fn answered_of(&self, asked: &NamespaceScope) -> NamespaceScope {
        match self {
            Self::Complete | Self::Partial { .. } => asked.clone(),
            // With none left the scope would read as all namespaces, which nobody asked for.
            Self::Namespaces { parts } if !parts.iter().any(|p| p.state.answered()) => {
                asked.clone()
            }
            Self::Namespaces { parts } => parts
                .iter()
                .filter(|part| !part.state.answered())
                .fold(asked.clone(), |scope, part| scope.without(&part.namespace)),
        }
    }
}

impl NamespacePart {
    /// What this namespace leaves out of the list, in words.
    fn missing(&self) -> Vec<String> {
        let ns = &self.namespace;
        match &self.state {
            PartState::Answered { missing, .. } => {
                missing.iter().map(|what| format!("{ns}: {what}")).collect()
            }
            PartState::Connecting => vec![format!("{ns}: no answer yet")],
            PartState::Failed { kind, .. } => vec![format!("{ns}: {kind}")],
            PartState::Unsupported { reason } => vec![format!("{ns}: not supported: {reason}")],
        }
    }
}

/// A value from the cluster with how current it is and how much it covers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot<T> {
    /// The value itself. For lists, rows in a stable order (rule A7).
    pub value: T,
    /// How current the value is (rule A2).
    pub freshness: Freshness,
    /// How much of the request it covers.
    pub scope: ResultScope,
}

/// What a query or watch produced (rule A1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum QueryResult<T> {
    /// A value.
    Value(Snapshot<T>),
    /// The request is not handled; `reason` says what is missing.
    Unsupported {
        /// What is not handled, in words a user can act on.
        reason: String,
    },
    /// The request failed.
    Error(QueryError),
}

/// Why a query failed. Each kind draws its own state on screen (rule A1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum QueryErrorKind {
    /// RBAC denied the request.
    Forbidden,
    /// The API server does not serve the resource's group or version.
    NotServed,
    /// The API server could not be reached.
    ConnectionFailed,
    /// The credentials expired or the sign-in plugin failed; signing in again may fix it.
    AuthExpired,
    /// The kubeconfig entry for the context could not be used.
    BadKubeconfig,
    /// The object changed since it was shown, so a request bound to the version that was shown
    /// was refused (rule A5). Never retried against the newer version.
    Conflict,
    /// The confirmation gate refused the request before any call to the cluster: the context
    /// changed, permission is missing or the typed name was wrong. Nothing was read or changed.
    Refused,
    /// What was asked for cannot work, now or on a retry, and the request was understood: a
    /// Secret in the YAML editor (its values must not pass through one, rule D7), or a forward
    /// to a Service port the Service does not have. Nothing was sent; `message` says why.
    Unsupported,
    /// Any other failure; `message` says what happened.
    Other,
}

/// What a failed request was aimed at (rule B3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Target {
    /// The context.
    pub context: ContextId,
    /// The namespace, when the request had one.
    pub namespace: Option<String>,
    /// The resource kind, for example `Pod`.
    pub kind: String,
    /// The object name, when the request was for one object.
    pub name: Option<String>,
}

/// A failed request: what kind of failure, what it was aimed at, and the server's message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{kind} for {target}: {message}")]
pub struct QueryError {
    /// The kind of failure.
    pub kind: QueryErrorKind,
    /// What the request was aimed at.
    pub target: Target,
    /// The server's or client's message, with no secrets (rule D7).
    pub message: String,
}

impl fmt::Display for QueryErrorKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Forbidden => "forbidden",
            Self::NotServed => "not served by the API server",
            Self::ConnectionFailed => "connection failed",
            Self::AuthExpired => "sign-in expired",
            Self::BadKubeconfig => "kubeconfig entry unusable",
            Self::Conflict => "the object changed since it was shown",
            Self::Refused => "refused before any request was sent",
            Self::Unsupported => "not supported",
            Self::Other => "request failed",
        })
    }
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} on context {}", self.kind, self.context)?;
        if let Some(ns) = &self.namespace {
            write!(f, ", namespace {ns}")?;
        }
        if let Some(name) = &self.name {
            write!(f, ", name {name}")?;
        }
        Ok(())
    }
}
