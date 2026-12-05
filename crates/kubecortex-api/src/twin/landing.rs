//! How a twin proposal lands (Wave 8 O14, owner decision): an object managed from Git gets a pull
//! request or a copied patch, **never a direct write**; everything else goes through the normal
//! confirmation. Decided here, from marks the engine holds, never in the UI.
//!
//! Step 0 freezes the seam. Marks come from the fixture seed; reading them from labels and
//! annotations is task H8's, and until it is built a context whose marks are unknown answers
//! `Unsupported` rather than assuming "not managed" (rule A1).

use kubecortex_core::{GitOpsManager, Landing, ProposalKind};
use std::collections::BTreeMap;

/// What the engine knows about one object's source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GitMark {
    pub manager: GitOpsManager,
    /// The source repository, when it was resolved.
    pub repository: Option<String>,
    /// Whether a pull request can be opened on that repository's host.
    pub host_supported: bool,
}

/// The marks, keyed by `context/namespace/name`.
#[derive(Debug, Clone, Default)]
pub(crate) struct GitMarks {
    /// Whether the engine can tell managed from unmanaged at all.
    pub known: bool,
    pub table: BTreeMap<String, GitMark>,
}

pub(crate) fn mark_key(context: &str, namespace: Option<&str>, name: &str) -> String {
    format!("{context}/{}/{name}", namespace.unwrap_or(""))
}

fn target_key(kind: &ProposalKind) -> String {
    match kind {
        ProposalKind::DeletePod(o)
        | ProposalKind::Restart(o)
        | ProposalKind::Cordon(o)
        | ProposalKind::Uncordon(o)
        | ProposalKind::Drain(o)
        | ProposalKind::Scale { target: o, .. } => {
            mark_key(o.context.as_str(), o.namespace.as_deref(), &o.name)
        }
        ProposalKind::HelmRollback { release, .. } => mark_key(
            release.context.as_str(),
            Some(release.namespace.as_str()),
            &release.name,
        ),
    }
}

/// How `kind` lands.
pub(crate) fn landing_of(marks: &GitMarks, kind: &ProposalKind) -> Landing {
    if !marks.known {
        return Landing::Unsupported {
            reason: "the engine cannot yet tell whether this object is managed from Git".to_owned(),
        };
    }
    let Some(mark) = marks.table.get(&target_key(kind)) else {
        return Landing::Confirm;
    };
    match (&mark.repository, mark.host_supported) {
        (None, _) => Landing::SourceNotResolved {
            manager: mark.manager,
            reason: "the source repository, path and file are not known".to_owned(),
        },
        (Some(_), false) => Landing::CopyPatch {
            manager: mark.manager,
            why_no_pull_request: "pull requests are not supported on that host yet".to_owned(),
        },
        (Some(repository), true) => Landing::PullRequest {
            manager: mark.manager,
            repository: repository.clone(),
        },
    }
}

/// The reason a proposal must not go to the confirmation dialog, when it lands some other way
/// (O14): an object managed from Git is never written directly; and while the engine cannot tell,
/// the answer is `Unsupported` rather than "not managed" (rule A1).
pub(crate) fn landing_refusal(landing: &Landing) -> Option<String> {
    match landing {
        Landing::Confirm => None,
        Landing::PullRequest {
            manager,
            repository,
        } => Some(format!(
            "this object is managed by {} from {repository}: the change lands as a pull request or a copied patch, never a direct write",
            manager.label()
        )),
        Landing::CopyPatch { manager, .. } => Some(format!(
            "this object is managed by {}: the change lands as a copied patch, never a direct write",
            manager.label()
        )),
        Landing::SourceNotResolved { manager, reason } => Some(format!(
            "this object is managed by {}, and {reason}: nothing is written directly",
            manager.label()
        )),
        Landing::Unsupported { reason } => Some(format!("not offered: {reason}")),
    }
}
