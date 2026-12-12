//! Production is PR-only (rule A11, owner decision 2026-11-30). A context flagged production (the
//! existing protected flag, `clusters.protected` or `Api::set_protected`) is never changed from
//! KubeCortex AI. Every cluster-changing path names its [`ChangeKind`]; [`ChangeKind::class`] says, in
//! one exhaustive match, whether the kind passes through the normal confirmation (rule A4), ends
//! in a pull request draft, or is not offered. The prepare paths refuse before any dry run or
//! call, and the shared confirmation gate checks the live flag again at confirm time.
//!
//! The kinds a pull request draft cannot express yet (no `McpChange` form) are `Unsupported`
//! naming A11, never a direct apply. Nothing here reads files, runs git or contacts a Git host.

mod linked;
mod source;
#[cfg(test)]
mod tests;

pub(crate) use linked::LinkedRepos;
pub use linked::{LinkedRepo, LinkedRepoError, PathRule};
pub use source::{DeliverySource, GitSource, SourceCandidate, find_source};

use kubecortex_core::{
    Action, ContextId, HelmOp, McpChange, ProposedAction, QueryError, QueryErrorKind,
    RolloutAction, Target,
};

/// Every kind of request kubecortex-api offers that reads from or changes a cluster, for the A11
/// gate. Closed (rule A3): a new path must add its kind here, and [`ChangeKind::class`] then
/// fails to compile until the kind is classified.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ChangeKind {
    /// Any list, watch, detail or YAML read.
    Read,
    /// A pod log stream.
    Logs,
    /// A port forward.
    PortForward,
    /// Revealing one Secret key's value.
    SecretReveal,
    /// Revealing a Helm release's values.
    HelmValuesReveal,
    /// Argo CD sync: applies what Git already holds.
    ArgoSync,
    /// Argo CD refresh: annotates the Application so Argo CD compares again.
    ArgoRefresh,
    /// Wave 29: stop the running Argo CD operation.
    ArgoTerminate,
    /// Wave 29: turn an Application's automated sync on or off (a change to its spec, which
    /// lives in Git).
    ArgoAutoSync,
    /// Wave 29: sync an earlier revision from the Application's history.
    ArgoRollback,
    /// Flux reconcile: applies what Git already holds.
    FluxReconcile,
    /// Flux suspend.
    FluxSuspend,
    /// Flux resume.
    FluxResume,
    /// Rollout promote: steps a release Git defines.
    RolloutPromote,
    /// Rollout full promote: skips the remaining steps and analysis.
    RolloutPromoteFull,
    /// Rollout abort.
    RolloutAbort,
    /// Rollout pause.
    RolloutPause,
    /// Rollout resume.
    RolloutResume,
    /// Rollout retry.
    RolloutRetry,
    /// Delete one pod.
    DeletePod,
    /// Evict one pod through the Eviction API (Wave 36).
    Evict,
    /// Set a Deployment's replica count.
    Scale,
    /// Rolling restart of a Deployment.
    Restart,
    /// Cordon a node.
    Cordon,
    /// Uncordon a node.
    Uncordon,
    /// Drain a node (cordon, then evict its pods through the Eviction API).
    Drain,
    /// A shell or command in a pod's container.
    PodExec,
    /// A shell on a node through a privileged debug pod.
    NodeShell,
    /// The AI command-line handoff: the user's own CLI, with the user's own rights.
    AiCliHandoff,
    /// A local terminal: the user's own shell with `KUBECONFIG` at the tab's context, so
    /// `kubectl` runs with the user's own rights, outside the app's gate (as the handoff does).
    LocalTerminal,
    /// Replace an object with edited YAML.
    Apply,
    /// The generic gated merge patch on an object.
    MergePatch,
    /// A merge patch of an object's `status` subresource.
    StatusPatch,
    /// Pin a workload's replicas (the scaling screen).
    PinReplicas,
    /// Pause or resume a KEDA `ScaledObject`.
    ScaledObjectPause,
    /// Karpenter protect or unprotect a node or `NodeClaim` from disruption.
    KarpenterProtect,
    /// Helm rollback.
    HelmRollback,
    /// Helm uninstall.
    HelmUninstall,
    /// Create an `ExternalSecret`.
    ExternalSecretCreate,
    /// Force an `ExternalSecret` to sync now.
    ExternalSecretForceSync,
    /// Delete an object other than a pod (Wave 24).
    ObjectDelete,
    /// Set a `StatefulSet`'s replica count (Wave 24).
    ScaleStatefulSet,
    /// Copy files out of or into a container: a command in the pod, like a shell (Wave 24).
    FileCopy,
    /// Add a debug container to a pod (Wave 24).
    DebugContainer,
    /// Create a Job from a `CronJob` now (Wave 40): an object Git does not hold, so not offered.
    CronJobTrigger,
    /// Suspend a `CronJob` (Wave 40): `spec.suspend` is in Git, so a pull request draft.
    CronJobSuspend,
    /// Resume a `CronJob` (Wave 40): a pull request draft.
    CronJobResume,
    /// Set container images in a workload's pod template (Wave 40): a pull request draft.
    SetImage,
}

/// What A11 does with a kind on a production context.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProductionClass {
    /// Passes through the normal confirmation (rule A4), as on any context.
    Allowed,
    /// Ends in a pull request draft against the object's Git source.
    PullRequest,
    /// Would be a change to a manifest in Git, but no pull request draft form exists for it
    /// yet (`McpChange` cannot carry it), so it is `Unsupported`. Never a direct apply.
    PullRequestNotDrafted,
    /// Not offered on production at all.
    NotOffered,
}

impl ChangeKind {
    /// The A11 class of this kind. One exhaustive match, no wildcard (rule A3). The allowed
    /// list is A11's own and treated as closed; anything A11 does not name is refused.
    pub fn class(self) -> ProductionClass {
        match self {
            Self::Read
            | Self::Logs
            | Self::PortForward
            | Self::SecretReveal
            | Self::HelmValuesReveal
            | Self::ArgoSync
            | Self::FluxReconcile
            | Self::RolloutPromote
            | Self::RolloutAbort => ProductionClass::Allowed,
            Self::Scale
            | Self::Apply
            | Self::CronJobSuspend
            | Self::CronJobResume
            | Self::SetImage => ProductionClass::PullRequest,
            Self::MergePatch
            | Self::PinReplicas
            | Self::ScaledObjectPause
            | Self::ScaleStatefulSet
            | Self::ArgoAutoSync
            | Self::ExternalSecretCreate => ProductionClass::PullRequestNotDrafted,
            Self::ArgoRefresh
            | Self::ArgoTerminate
            | Self::ArgoRollback
            | Self::FluxSuspend
            | Self::FluxResume
            | Self::RolloutPromoteFull
            | Self::RolloutPause
            | Self::RolloutResume
            | Self::RolloutRetry
            | Self::DeletePod
            | Self::Evict
            | Self::Restart
            | Self::Cordon
            | Self::Uncordon
            | Self::Drain
            | Self::PodExec
            | Self::NodeShell
            | Self::AiCliHandoff
            | Self::LocalTerminal
            | Self::StatusPatch
            | Self::KarpenterProtect
            | Self::HelmRollback
            | Self::HelmUninstall
            | Self::ObjectDelete
            | Self::FileCopy
            | Self::DebugContainer
            | Self::CronJobTrigger
            | Self::ExternalSecretForceSync => ProductionClass::NotOffered,
        }
    }

    /// The words for this kind in a refusal.
    pub fn label(self) -> &'static str {
        match self {
            Self::Read => "a read",
            Self::Logs => "pod logs",
            Self::PortForward => "a port forward",
            Self::SecretReveal => "a Secret reveal",
            Self::HelmValuesReveal => "a Helm values reveal",
            Self::ArgoSync => "an Argo CD sync",
            Self::ArgoRefresh => "an Argo CD refresh",
            Self::ArgoTerminate => "an Argo CD terminate",
            Self::ArgoAutoSync => "an Argo CD auto-sync change",
            Self::ArgoRollback => "an Argo CD rollback",
            Self::FluxReconcile => "a Flux reconcile",
            Self::FluxSuspend => "a Flux suspend",
            Self::FluxResume => "a Flux resume",
            Self::RolloutPromote => "a Rollout promote",
            Self::RolloutPromoteFull => "a Rollout full promote",
            Self::RolloutAbort => "a Rollout abort",
            Self::RolloutPause => "a Rollout pause",
            Self::RolloutResume => "a Rollout resume",
            Self::RolloutRetry => "a Rollout retry",
            Self::DeletePod => "a pod delete",
            Self::Evict => "a pod eviction",
            Self::Scale => "a scale",
            Self::Restart => "a restart",
            Self::Cordon => "a cordon",
            Self::Uncordon => "an uncordon",
            Self::Drain => "a drain",
            Self::PodExec => "a pod shell",
            Self::NodeShell => "a node shell",
            Self::AiCliHandoff => "the AI CLI handoff",
            Self::LocalTerminal => "a local terminal",
            Self::Apply => "an edited YAML apply",
            Self::MergePatch => "a patch",
            Self::StatusPatch => "a status patch",
            Self::PinReplicas => "a replica pin",
            Self::ScaledObjectPause => "a ScaledObject pause or resume",
            Self::KarpenterProtect => "a Karpenter protect or unprotect",
            Self::HelmRollback => "a Helm rollback",
            Self::HelmUninstall => "a Helm uninstall",
            Self::ExternalSecretCreate => "an ExternalSecret create",
            Self::ExternalSecretForceSync => "an ExternalSecret force sync",
            Self::ObjectDelete => "a delete",
            Self::ScaleStatefulSet => "a StatefulSet scale",
            Self::FileCopy => "a file copy",
            Self::DebugContainer => "a debug container",
            Self::CronJobTrigger => "a CronJob trigger",
            Self::CronJobSuspend => "a CronJob suspend",
            Self::CronJobResume => "a CronJob resume",
            Self::SetImage => "an image change",
        }
    }

    /// The kind of a Wave 40 workload action.
    pub fn of_workload(action: &kubecortex_core::WorkloadAction) -> Self {
        match action {
            kubecortex_core::WorkloadAction::TriggerCronJob { .. } => Self::CronJobTrigger,
            kubecortex_core::WorkloadAction::SuspendCronJob => Self::CronJobSuspend,
            kubecortex_core::WorkloadAction::ResumeCronJob => Self::CronJobResume,
            kubecortex_core::WorkloadAction::SetImage { .. } => Self::SetImage,
        }
    }

    /// The kind of a cluster action.
    pub fn of_action(action: Action) -> Self {
        match action {
            Action::DeletePod => Self::DeletePod,
            Action::EvictPod => Self::Evict,
            Action::ScaleDeployment { .. } => Self::Scale,
            Action::RestartDeployment => Self::Restart,
            Action::CordonNode => Self::Cordon,
            Action::UncordonNode => Self::Uncordon,
            Action::DrainNode => Self::Drain,
        }
    }

    /// The kind of a Helm operation.
    pub fn of_helm(op: HelmOp) -> Self {
        match op {
            HelmOp::Rollback { .. } => Self::HelmRollback,
            HelmOp::Uninstall => Self::HelmUninstall,
        }
    }

    /// The kind of a Rollouts action.
    pub fn of_rollout(action: RolloutAction) -> Self {
        match action {
            RolloutAction::Pause => Self::RolloutPause,
            RolloutAction::Resume => Self::RolloutResume,
            RolloutAction::Promote => Self::RolloutPromote,
            RolloutAction::PromoteFull => Self::RolloutPromoteFull,
            RolloutAction::Abort => Self::RolloutAbort,
            RolloutAction::Retry => Self::RolloutRetry,
        }
    }

    /// The kind of a proposed change (an MCP client or the assistant).
    pub fn of_change(change: &McpChange) -> Self {
        match change {
            McpChange::Cluster { action, .. } => Self::of_action(*action),
            McpChange::Helm { op, .. } => Self::of_helm(*op),
            McpChange::EditYaml { .. } => Self::Apply,
            McpChange::SuspendCronJob { suspend: true, .. } => Self::CronJobSuspend,
            McpChange::SuspendCronJob { suspend: false, .. } => Self::CronJobResume,
            McpChange::SetImage { .. } => Self::SetImage,
            McpChange::ArgoRefresh { .. } => Self::ArgoRefresh,
            McpChange::ArgoSync { .. } => Self::ArgoSync,
            McpChange::FluxReconcile { .. } => Self::FluxReconcile,
            McpChange::FluxSuspend { .. } => Self::FluxSuspend,
            McpChange::FluxResume { .. } => Self::FluxResume,
            McpChange::Rollout { action, .. } => Self::of_rollout(*action),
        }
    }
}

/// The change an assistant proposal stands for, in the form a pull request draft
/// carries.
pub fn change_of_proposal(action: ProposedAction) -> McpChange {
    match action {
        ProposedAction::Cluster(action, target) => McpChange::Cluster { action, target },
        ProposedAction::Helm(release, op) => McpChange::Helm { release, op },
    }
}

/// What the A11 gate says about one kind of change on one context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProductionVerdict {
    /// The context is not production, or the kind is allowed there: confirm as usual (A4).
    Allowed,
    /// Production: the change is offered only as a pull request draft
    /// (`Api::draft_pull_request`). Nothing is prepared or run.
    PullRequest,
    /// Production: not offered, or no draft can be written for it. Nothing is prepared or run.
    Unsupported {
        /// Why, naming A11.
        reason: String,
    },
}

/// The verdict for `kind` on `context`, given whether the context is production now.
pub(crate) fn verdict(protected: bool, context: &ContextId, kind: ChangeKind) -> ProductionVerdict {
    if !protected {
        return ProductionVerdict::Allowed;
    }
    match kind.class() {
        ProductionClass::Allowed => ProductionVerdict::Allowed,
        ProductionClass::PullRequest => ProductionVerdict::PullRequest,
        ProductionClass::PullRequestNotDrafted => ProductionVerdict::Unsupported {
            reason: format!(
                "{context} is production, which is changed only through a pull request (A11). \
                 A pull request draft for {} cannot be written yet, and KubeCortex AI never applies \
                 it directly.",
                kind.label()
            ),
        },
        ProductionClass::NotOffered => ProductionVerdict::Unsupported {
            reason: not_offered(context, kind),
        },
    }
}

fn not_offered(context: &ContextId, kind: ChangeKind) -> String {
    format!(
        "{context} is production, which is changed only through a pull request (A11): {} is \
         not offered there.",
        kind.label()
    )
}

/// Why `kind` may not be prepared or confirmed on `context` now, or `None` when the normal
/// confirmation applies. A pull-request kind is refused here too: its only path is the draft.
pub(crate) fn refusal(protected: bool, context: &ContextId, kind: ChangeKind) -> Option<String> {
    match verdict(protected, context, kind) {
        ProductionVerdict::Allowed => None,
        ProductionVerdict::PullRequest => Some(format!(
            "{context} is production, which is changed only through a pull request (A11): {} \
             is offered as a pull request draft, never applied from KubeCortex AI.",
            kind.label()
        )),
        ProductionVerdict::Unsupported { reason } => Some(reason),
    }
}

/// The refusal as the typed error a prepare call returns: `Unsupported`, nothing sent.
pub(crate) fn refusal_error(target: Target, reason: String) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Unsupported,
        target,
        message: reason,
    }
}

/// What drafting a pull request for a production change gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProductionDraft {
    /// The draft and where it would go. `source` is a Delivery or Linked source, or a `Pick`
    /// list the user chooses from; never `NoSource`.
    PullRequest {
        /// The change as data. Nothing is created: the change ends prepared for Git, and the
        /// delivery tool applies it after a merge.
        draft: Box<kubecortex_core::PullRequestDraft>,
        /// Where the change would be made.
        source: GitSource,
    },
    /// No draft: the kind is not offered, cannot be drafted yet, or no Git source is known.
    /// There is no apply fallback.
    Unsupported {
        /// Why, naming A11.
        reason: String,
    },
}

/// The words for an object with no Git source.
pub(crate) fn no_source_reason(target: &str, unchecked: Option<&str>) -> String {
    let base = format!(
        "No Git source is known for {target}: no Argo CD Application or Flux object owns it and \
         no linked repository matches it. Production is changed only through a pull request \
         (A11), so there is nothing to apply; link a repository to the context."
    );
    match unchecked {
        Some(why) => format!("{base} Argo CD ownership could not be checked: {why}"),
        None => base,
    }
}

/// Why the production flag could not be turned off.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProductionFlagError {
    /// The typed text is not the context's name, exactly.
    #[error("type the context name {context} exactly to turn off production; nothing changed")]
    NameMismatch {
        /// The context whose name must be typed.
        context: ContextId,
    },
    /// Clearing the flag was asked for without the typed name (rule A11); the flag stays on.
    /// `Api::turn_off_production` is the only way to turn it off.
    #[error("{context} is production: type its name to turn production off; nothing changed")]
    NeedsTypedName {
        /// The context that stays production.
        context: ContextId,
    },
    /// The context is not marked production.
    #[error("{context} is not marked production; nothing changed")]
    NotProduction {
        /// The context.
        context: ContextId,
    },
    /// The settings file could not be written, so the flag stays on.
    #[error("the production flag stays on: {0}")]
    Settings(#[from] crate::settings::SettingsError),
}
