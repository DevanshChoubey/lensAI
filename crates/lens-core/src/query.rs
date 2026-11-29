//! The result every query and watch returns (rule A1): a value with its freshness and scope,
//! `Unsupported`, or a typed error. Never an empty list standing in for "could not tell".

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
