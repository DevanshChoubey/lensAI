//! Repositories the user links to a context (rule A11, owner addition 2026-11-30): used when no
//! Argo CD or Flux object owns an object. Store and API only: nothing here reads the clone,
//! runs git or contacts the Git host. Kept in memory for the app run.

use kubecortex_core::{ContextId, ObjectRef};
use std::path::{Component, Path, PathBuf};
use std::sync::{Mutex, PoisonError};

/// Which objects a file in a linked repository holds. A `None` field matches any value; the
/// others must equal the object's kind, namespace and name exactly.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PathRule {
    /// The object kind, as Kubernetes names it (`Deployment`).
    pub kind: Option<String>,
    /// The namespace.
    pub namespace: Option<String>,
    /// The object name.
    pub name: Option<String>,
    /// The file in the repository, relative to its root.
    pub path: String,
}

impl PathRule {
    /// Whether the rule names `object`.
    pub fn matches(&self, object: &ObjectRef) -> bool {
        let kind = self
            .kind
            .as_deref()
            .is_none_or(|k| k == object.kind.as_str());
        let namespace = self
            .namespace
            .as_deref()
            .is_none_or(|n| object.namespace.as_deref() == Some(n));
        let name = self.name.as_deref().is_none_or(|n| n == object.name);
        kind && namespace && name
    }
}

/// A repository linked to one context. One repository serving several contexts is linked once
/// per context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedRepo {
    /// The context it is linked to.
    pub context: ContextId,
    /// The repository's remote address. Never holds a credential.
    pub url: String,
    /// The branch pull requests are made against.
    pub branch: String,
    /// A local clone, when the user has one.
    pub local_clone: Option<PathBuf>,
    /// Which files hold which objects, in the order the user set.
    pub rules: Vec<PathRule>,
    /// Where it lists among the context's repositories (lower first). It orders a `Pick`
    /// list; it never picks for the user.
    pub order: u32,
}

/// Why a repository was not linked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LinkedRepoError {
    /// The address is empty.
    #[error("the repository address is empty")]
    EmptyUrl,
    /// The address carries a credential (rule D7); no part of it is repeated.
    #[error("the repository address has {what} in it, so it was not linked")]
    UrlHasCredentials {
        /// What was found, in a fixed phrase.
        what: &'static str,
    },
    /// The branch is empty.
    #[error("the branch is empty")]
    EmptyBranch,
    /// No path rule: the repository would match nothing.
    #[error("add at least one path rule")]
    NoRules,
    /// A rule's path is empty, absolute or leaves the repository (`..`).
    #[error("the path {path} must be relative to the repository root and stay inside it")]
    BadPath {
        /// The path as given.
        path: String,
    },
}

fn check_path(path: &str) -> Result<(), LinkedRepoError> {
    let p = Path::new(path);
    let inside = !path.is_empty()
        && p.components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    if inside {
        Ok(())
    } else {
        Err(LinkedRepoError::BadPath {
            path: path.to_owned(),
        })
    }
}

/// What credential a repository address carries, if any. A password after a user name, any
/// user name on `http(s)` (where it is usually a token), or a query string. The bare `git@`
/// user of an SSH address is not a credential. Never returns the text.
fn credential_in(url: &str) -> Option<&'static str> {
    let (scheme, rest) = match url.split_once("://") {
        Some((scheme, rest)) => (Some(scheme.to_ascii_lowercase()), rest),
        None => (None, url),
    };
    let authority = rest.split('/').next().unwrap_or_default();
    if let Some((user, _host)) = authority.rsplit_once('@') {
        if user.contains(':') {
            return Some("a password");
        }
        if matches!(scheme.as_deref(), Some("http" | "https")) {
            return Some("a user name or token");
        }
    }
    url.contains('?').then_some("a query string")
}

fn validate(repo: &LinkedRepo) -> Result<(), LinkedRepoError> {
    if repo.url.trim().is_empty() {
        return Err(LinkedRepoError::EmptyUrl);
    }
    if let Some(what) = credential_in(&repo.url) {
        return Err(LinkedRepoError::UrlHasCredentials { what });
    }
    if repo.branch.trim().is_empty() {
        return Err(LinkedRepoError::EmptyBranch);
    }
    if repo.rules.is_empty() {
        return Err(LinkedRepoError::NoRules);
    }
    repo.rules.iter().try_for_each(|r| check_path(&r.path))
}

/// The linked repositories of every context.
#[derive(Debug, Default)]
pub(crate) struct LinkedRepos {
    repos: Mutex<Vec<LinkedRepo>>,
}

impl LinkedRepos {
    /// Links `repo`, replacing the one with the same context and address.
    pub(crate) fn link(&self, repo: LinkedRepo) -> Result<(), LinkedRepoError> {
        validate(&repo)?;
        let mut repos = self.repos.lock().unwrap_or_else(PoisonError::into_inner);
        repos.retain(|r| !(r.context == repo.context && r.url == repo.url));
        repos.push(repo);
        Ok(())
    }

    /// Unlinks the repository at `url` from `context`. Returns whether one was linked.
    pub(crate) fn unlink(&self, context: &ContextId, url: &str) -> bool {
        let mut repos = self.repos.lock().unwrap_or_else(PoisonError::into_inner);
        let before = repos.len();
        repos.retain(|r| !(&r.context == context && r.url == url));
        repos.len() != before
    }

    /// The repositories linked to `context`, by order then address.
    pub(crate) fn of(&self, context: &ContextId) -> Vec<LinkedRepo> {
        let mut out: Vec<LinkedRepo> = self
            .repos
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .filter(|r| &r.context == context)
            .cloned()
            .collect();
        out.sort_by(|a, b| (a.order, &a.url).cmp(&(b.order, &b.url)));
        out
    }
}
