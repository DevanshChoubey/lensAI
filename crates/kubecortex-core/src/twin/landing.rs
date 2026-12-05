//! How an approved proposal lands (Wave 8 O14, owner decision). An object managed from Git is
//! never written directly by a twin proposal: it gets a pull request or a copied patch. Everything
//! else goes through the normal confirmation. Step 0 freezes the seam; the pull-request half
//! answers `Unsupported` (see `TwinError`).

use serde::{Deserialize, Serialize};

/// The marks that say an object is managed from elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum GitOpsManager {
    /// Argo CD (tracking label or annotation).
    ArgoCd,
    /// Flux, a Kustomization.
    FluxKustomize,
    /// Flux, a `HelmRelease`.
    FluxHelm,
    /// Owned by a Helm release.
    HelmRelease,
}

impl GitOpsManager {
    /// The manager's name.
    pub fn label(self) -> &'static str {
        match self {
            Self::ArgoCd => "Argo CD",
            Self::FluxKustomize => "Flux (Kustomization)",
            Self::FluxHelm => "Flux (HelmRelease)",
            Self::HelmRelease => "a Helm release",
        }
    }
}

/// How a proposal lands. Decided in `kubecortex-api` from the proposal and the object, never in the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Landing {
    /// The normal confirmation, bound to the object version (rule A4, A5).
    Confirm,
    /// A patch against the source repository, shown as a diff, with "Copy patch" and "Open pull
    /// request" (one human click, outward-facing, never automatic, never retried).
    PullRequest {
        /// What manages the object.
        manager: GitOpsManager,
        /// The repository the patch is for.
        repository: String,
    },
    /// A patch to copy, with no pull request (the host is not supported yet).
    CopyPatch {
        /// What manages the object.
        manager: GitOpsManager,
        /// Why no pull request is offered.
        why_no_pull_request: String,
    },
    /// The manager is known but the repository, path or file is not: never a direct write.
    SourceNotResolved {
        /// What manages the object.
        manager: GitOpsManager,
        /// What could not be resolved.
        reason: String,
    },
    /// The engine cannot tell yet whether the object is managed (the detection is not built).
    Unsupported {
        /// Why.
        reason: String,
    },
}

/// What a landing action produced.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LandingOutcome {
    /// A pull request was opened by the user's click.
    PullRequestOpened {
        /// Its address.
        url: String,
    },
    /// The patch text, for the clipboard.
    PatchReady {
        /// The patch.
        patch: String,
    },
}
