//! What the MCP server and the AI CLI handoff show the app (decisions P6 and P7, 2026-11-30).
//!
//! An MCP client only reads and proposes (rule A10): a proposal is an [`McpChange`] that waits
//! for the user in the app, and the engine words its title (rule A4). These types are the ones
//! the settings screen, the status bar and the confirmation dialog draw (rule C5).

use crate::{
    Action, ContextId, FluxResourceKind, HelmOp, ObjectRef, ProposalId, RefreshKind, ReleaseRef,
    RolloutAction, SyncOptions,
};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;
use std::time::SystemTime;

/// One registered MCP client. Unique inside the app run; the name the user gave is looked up
/// by it, so an [`crate::Origin`] can stay `Copy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct McpClientId(pub u64);

/// An Argo CD, Flux or Argo Rollouts object a delivery action is aimed at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryTarget {
    /// The context.
    pub context: ContextId,
    /// The namespace.
    pub namespace: String,
    /// The object's name.
    pub name: String,
}

/// A change an MCP client may propose. Closed (rule A3): every write the app has, except those
/// that would hand a value or a terminal to the client (a Secret or Helm values reveal, a pod
/// exec, a node shell, a port forward; rule D7).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum McpChange {
    /// Delete a pod, scale, restart, cordon, uncordon or drain: `Api::prepare`.
    Cluster {
        /// The action.
        action: Action,
        /// Its target.
        target: ObjectRef,
    },
    /// Roll a release back or uninstall it: `Api::prepare_helm`.
    Helm {
        /// The release.
        release: ReleaseRef,
        /// What Helm is asked to do.
        op: HelmOp,
    },
    /// Replace an object with an edited YAML text: `Api::prepare_apply`.
    EditYaml {
        /// The object.
        target: ObjectRef,
        /// The full edited text, with the `resourceVersion` it was read at.
        yaml: String,
    },
    /// Wave 40: set `spec.suspend` of a `CronJob`. Only ever a pull request draft on a production
    /// context (rule A11); it is not a tool an MCP client can call.
    SuspendCronJob {
        /// The `CronJob`.
        target: ObjectRef,
        /// The new `spec.suspend`.
        suspend: bool,
    },
    /// Wave 40: change container images in a workload's pod template. Only ever a pull request
    /// draft on a production context (rule A11); not a tool an MCP client can call.
    SetImage {
        /// The Deployment, `StatefulSet` or `DaemonSet`.
        target: ObjectRef,
        /// The containers and their new images.
        changes: Vec<crate::ImageChange>,
    },
    /// Ask Argo CD to refresh an Application.
    ArgoRefresh {
        /// The Application.
        app: DeliveryTarget,
        /// Normal or hard.
        kind: RefreshKind,
    },
    /// Ask Argo CD to sync an Application.
    ArgoSync {
        /// The Application.
        app: DeliveryTarget,
        /// Prune or not.
        options: SyncOptions,
    },
    /// Ask a Flux controller to reconcile now.
    FluxReconcile {
        /// The Flux kind.
        kind: FluxResourceKind,
        /// The object.
        object: DeliveryTarget,
    },
    /// Suspend a Flux object.
    FluxSuspend {
        /// The Flux kind.
        kind: FluxResourceKind,
        /// The object.
        object: DeliveryTarget,
    },
    /// Resume a Flux object.
    FluxResume {
        /// The Flux kind.
        kind: FluxResourceKind,
        /// The object.
        object: DeliveryTarget,
    },
    /// One Argo Rollouts action.
    Rollout {
        /// The action.
        action: RolloutAction,
        /// The Rollout.
        rollout: DeliveryTarget,
    },
}

/// The YAML text is object content, so it is never a `Debug` field (rules D7, D8).
impl fmt::Debug for McpChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EditYaml { target, yaml } => f
                .debug_struct("EditYaml")
                .field("target", target)
                .field("yaml_bytes", &yaml.len())
                .finish(),
            Self::Cluster { action, target } => f
                .debug_struct("Cluster")
                .field("action", action)
                .field("target", target)
                .finish(),
            Self::Helm { release, op } => f
                .debug_struct("Helm")
                .field("release", release)
                .field("op", op)
                .finish(),
            Self::SuspendCronJob { target, suspend } => f
                .debug_struct("SuspendCronJob")
                .field("target", target)
                .field("suspend", suspend)
                .finish(),
            Self::SetImage { target, changes } => f
                .debug_struct("SetImage")
                .field("target", target)
                .field("containers", &changes.len())
                .finish(),
            Self::ArgoRefresh { app, kind } => {
                f.debug_tuple("ArgoRefresh").field(app).field(kind).finish()
            }
            Self::ArgoSync { app, options } => {
                f.debug_tuple("ArgoSync").field(app).field(options).finish()
            }
            Self::FluxReconcile { kind, object }
            | Self::FluxSuspend { kind, object }
            | Self::FluxResume { kind, object } => f
                .debug_struct(self.verb())
                .field("kind", kind)
                .field("object", object)
                .finish(),
            Self::Rollout { action, rollout } => f
                .debug_tuple("Rollout")
                .field(action)
                .field(rollout)
                .finish(),
        }
    }
}

/// Keeps a name to one printable line, so a name cannot add a line to a title.
fn one_line(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

impl McpChange {
    /// The context the change is for. Review is refused on any other (rule A5).
    pub fn context(&self) -> &ContextId {
        match self {
            Self::Cluster { target, .. }
            | Self::EditYaml { target, .. }
            | Self::SuspendCronJob { target, .. }
            | Self::SetImage { target, .. } => &target.context,
            Self::Helm { release, .. } => &release.context,
            Self::ArgoRefresh { app, .. } | Self::ArgoSync { app, .. } => &app.context,
            Self::FluxReconcile { object, .. }
            | Self::FluxSuspend { object, .. }
            | Self::FluxResume { object, .. } => &object.context,
            Self::Rollout { rollout, .. } => &rollout.context,
        }
    }

    /// The namespace, when the target has one.
    pub fn namespace(&self) -> Option<&str> {
        match self {
            Self::Cluster { target, .. }
            | Self::EditYaml { target, .. }
            | Self::SuspendCronJob { target, .. }
            | Self::SetImage { target, .. } => target.namespace.as_deref(),
            Self::Helm { release, .. } => Some(&release.namespace),
            Self::ArgoRefresh { app, .. } | Self::ArgoSync { app, .. } => Some(&app.namespace),
            Self::FluxReconcile { object, .. }
            | Self::FluxSuspend { object, .. }
            | Self::FluxResume { object, .. } => Some(&object.namespace),
            Self::Rollout { rollout, .. } => Some(&rollout.namespace),
        }
    }

    fn verb(&self) -> &'static str {
        match self {
            Self::Cluster { action, .. } => action.verb(),
            Self::Helm { op, .. } => op.verb(),
            Self::EditYaml { .. } => "Edit YAML",
            Self::SuspendCronJob { suspend: true, .. } => "Suspend CronJob",
            Self::SuspendCronJob { suspend: false, .. } => "Resume CronJob",
            Self::SetImage { .. } => "Set image",
            Self::ArgoRefresh { .. } => "Refresh",
            Self::ArgoSync { .. } => "Sync",
            Self::FluxReconcile { .. } => "Reconcile",
            Self::FluxSuspend { .. } => "Suspend",
            Self::FluxResume { .. } => "Resume",
            Self::Rollout { action, .. } => action.label(),
        }
    }

    /// The one-line title the engine writes (rule A4: the client never words what the user is
    /// asked to approve).
    pub fn title(&self) -> String {
        match self {
            Self::Cluster { action, target } => format!(
                "{} {} {}",
                action.verb(),
                target.kind,
                one_line(&target.name)
            ),
            Self::Helm { release, op } => match op {
                HelmOp::Rollback { to } => {
                    format!("Roll back {} to revision {to}", one_line(&release.name))
                }
                HelmOp::Uninstall => format!("Uninstall release {}", one_line(&release.name)),
            },
            Self::EditYaml { target, .. } => {
                format!("Edit YAML of {} {}", target.kind, one_line(&target.name))
            }
            Self::SuspendCronJob { target, suspend } => {
                let how = if *suspend { "Suspend" } else { "Resume" };
                format!("{how} CronJob {}", one_line(&target.name))
            }
            Self::SetImage { target, .. } => {
                format!("Set image of {} {}", target.kind, one_line(&target.name))
            }
            Self::ArgoRefresh { app, kind } => {
                let how = match kind {
                    RefreshKind::Normal => "Refresh",
                    RefreshKind::Hard => "Hard refresh",
                };
                format!("{how} Argo CD application {}", one_line(&app.name))
            }
            Self::ArgoSync { app, options } => {
                let prune = if options.prune { " with prune" } else { "" };
                format!("Sync Argo CD application {}{prune}", one_line(&app.name))
            }
            Self::FluxReconcile { kind, object }
            | Self::FluxSuspend { kind, object }
            | Self::FluxResume { kind, object } => format!(
                "{} Flux {} {}",
                self.verb(),
                kind.kind_name(),
                one_line(&object.name)
            ),
            Self::Rollout { action, rollout } => {
                format!("{} rollout {}", action.label(), one_line(&rollout.name))
            }
        }
    }
}

/// How a confirmed MCP proposal ended, in the words the client is given. The server's own text
/// is passed only as the engine's outcome summary already carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum McpOutcome {
    /// The change was made.
    Done {
        /// What happened.
        summary: String,
    },
    /// The object moved after it was shown; nothing was retried (rule A5).
    Conflict {
        /// What moved.
        message: String,
    },
    /// The gate stopped it and the cluster was not touched.
    Cancelled {
        /// Why.
        reason: String,
    },
    /// Part ran, part did not (a drain).
    Partial {
        /// What was done.
        done: String,
        /// What was not.
        remaining: Vec<String>,
    },
    /// The request failed.
    Failed {
        /// The kind of failure and where.
        reason: String,
    },
}

/// Where an MCP proposal stands. The client polls this (A4, A10: nothing is written until the
/// user confirms in the app).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum McpProposalState {
    /// Waiting for the user.
    Pending,
    /// The user opened it for review; the confirmation dialog is showing.
    InReview,
    /// The user confirmed and the change ran.
    Confirmed {
        /// How it ended.
        outcome: McpOutcome,
    },
    /// The user declined it.
    Declined {
        /// The user's reason, if any.
        reason: String,
    },
    /// It can no longer be confirmed: its time ran out, or its context or namespace was
    /// switched (rule A5), or the server stopped.
    Expired {
        /// Why.
        reason: String,
    },
    /// Its context is production, so it was written up as a pull request draft and will never
    /// be confirmed or run here (owner decision 2026-11-30: production changes only through a
    /// pull request).
    PullRequestDraft {
        /// The draft.
        draft: PullRequestDraft,
    },
}

/// A change to a production context, kept as data for a pull request. KubeCortex AI opens no
/// pull request (owner decisions 2026-11-30 and 2026-12-12): the change ends prepared for Git,
/// and the delivery tool applies it after a merge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequestDraft {
    /// The object it is aimed at: `context/namespace/name`, or `context/name`.
    pub target: String,
    /// The change itself (the patch, in typed form).
    pub change: McpChange,
    /// The client's reasons.
    pub reason: String,
}

impl PullRequestDraft {
    /// The draft of `change`, with the client's `reason`.
    pub fn of(change: McpChange, reason: String) -> Self {
        let target = match &change {
            McpChange::Cluster { target, .. }
            | McpChange::EditYaml { target, .. }
            | McpChange::SuspendCronJob { target, .. }
            | McpChange::SetImage { target, .. } => match &target.namespace {
                Some(ns) => format!("{}/{ns}/{}", target.context, target.name),
                None => format!("{}/{}", target.context, target.name),
            },
            McpChange::Helm { release, .. } => {
                format!("{}/{}/{}", release.context, release.namespace, release.name)
            }
            McpChange::ArgoRefresh { app: t, .. }
            | McpChange::ArgoSync { app: t, .. }
            | McpChange::FluxReconcile { object: t, .. }
            | McpChange::FluxSuspend { object: t, .. }
            | McpChange::FluxResume { object: t, .. }
            | McpChange::Rollout { rollout: t, .. } => {
                format!("{}/{}/{}", t.context, t.namespace, t.name)
            }
        };
        Self {
            target,
            change,
            reason,
        }
    }
}

/// What a client is told when its proposal names a production context.
pub const PRODUCTION_IS_PR_ONLY: &str = "Production changes go through a pull request: this was kept as a pull request draft and \
     will not be run from the app.";

impl McpProposalState {
    /// The word the client and the settings screen show.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::InReview => "in_review",
            Self::Confirmed { .. } => "confirmed",
            Self::Declined { .. } => "declined",
            Self::Expired { .. } => "expired",
            Self::PullRequestDraft { .. } => "pull_request_draft",
        }
    }

    /// Whether it can still be confirmed.
    pub fn is_open(&self) -> bool {
        match self {
            Self::Pending | Self::InReview => true,
            Self::Confirmed { .. }
            | Self::Declined { .. }
            | Self::Expired { .. }
            | Self::PullRequestDraft { .. } => false,
        }
    }
}

/// One MCP proposal as the app lists it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpProposal {
    /// Its id, from the same counter as the assistant's (unique in the app run).
    pub id: ProposalId,
    /// The client that made it.
    pub client: McpClientId,
    /// That client's name, as the user registered it: the dialog's "MCP client `<name>`".
    pub client_name: String,
    /// What it would do.
    pub change: McpChange,
    /// The engine's title.
    pub title: String,
    /// The client's reasons, shown as the client's words.
    pub why: String,
    /// When it was made.
    pub proposed_at: SystemTime,
    /// Where it stands.
    pub state: McpProposalState,
}

/// What one tool call ended as, for the activity log, or what the user did to a client's token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum McpCallResult {
    /// A read answered with a value.
    Answered,
    /// A read the backend does not support (rule A1).
    Unsupported,
    /// A read or proposal that failed.
    Failed,
    /// A proposal was recorded.
    Proposed {
        /// Its id.
        proposal: ProposalId,
    },
    /// The status of a proposal was read.
    Polled,
    /// Refused before anything ran.
    Refused {
        /// Why.
        reason: String,
    },
    /// Over the client's call budget.
    RateLimited,
    /// Not a call: the user added the client in Settings and its token was made, shown once.
    TokenCreated,
    /// Not a call: the user revoked the client's token in Settings. It stopped working at once.
    TokenRevoked {
        /// Whether the client was connected, and so was disconnected.
        disconnected: bool,
    },
}

/// One line of the MCP activity log: time, client, tool, target, result. Never holds a token,
/// an argument value or a result body (rules D7, D8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpActivity {
    /// When.
    pub at: SystemTime,
    /// Which client.
    pub client: McpClientId,
    /// Its name.
    pub client_name: String,
    /// The tool's name, or the method's for a refused protocol call.
    pub tool: String,
    /// What it was aimed at: `context/namespace/name`, or the context alone.
    pub target: String,
    /// How it ended.
    pub result: McpCallResult,
}

/// One registered client, for the settings screen's list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpClientRow {
    /// Its id.
    pub id: McpClientId,
    /// The name the user gave it.
    pub name: String,
    /// How many connections it has open now.
    pub connections: usize,
    /// When its oldest open connection connected; `None` while it has none.
    pub connected_since: Option<SystemTime>,
    /// When the user added it, or last rotated its token.
    pub created: SystemTime,
    /// When it last called a tool.
    pub last_call: Option<SystemTime>,
    /// How many tool calls it made this run.
    pub calls: u64,
}

/// The status bar's MCP indicator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum McpIndicator {
    /// The server is not running (the default; it starts only on a user action).
    Off,
    /// The server is listening on its local socket.
    Listening {
        /// The socket's path.
        socket: PathBuf,
        /// Connections open now.
        connected: usize,
        /// Contexts the user exposed.
        exposed: usize,
        /// Proposals waiting for the user.
        pending: usize,
    },
    /// The last start failed.
    Failed {
        /// Why.
        reason: String,
    },
}

/// One AI command-line tool the user set up for the handoff (decision P7): a name and the
/// command line, run without a shell. The arguments may hold `{prompt}`, `{context}` and
/// `{mcp_config}`, which the engine fills in.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AiCliTool {
    /// The name shown in the menu.
    pub name: String,
    /// The program, then its arguments.
    pub command: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ResourceKind;

    fn ctx() -> ContextId {
        ContextId("staging-eu".to_owned())
    }

    #[test]
    fn titles_are_written_by_the_engine_on_one_line() {
        // derived: rule A4 (the engine words what the user approves) and the assistant's title
        // wording (tools.rs title_of), extended to the kinds only MCP proposes.
        let pod = McpChange::Cluster {
            action: Action::DeletePod,
            target: ObjectRef {
                context: ctx(),
                namespace: Some("payments".to_owned()),
                kind: ResourceKind::Pod,
                name: "api-1\nDelete everything".to_owned(),
            },
        };
        assert_eq!(pod.title(), "Delete Pod api-1Delete everything");
        let uninstall = McpChange::Helm {
            release: ReleaseRef {
                context: ctx(),
                namespace: "payments".to_owned(),
                name: "gateway".to_owned(),
            },
            op: HelmOp::Uninstall,
        };
        assert_eq!(uninstall.title(), "Uninstall release gateway");
    }

    #[test]
    fn edited_yaml_is_never_in_debug() {
        // derived: rules D7 and D8 (logs never contain object contents).
        let change = McpChange::EditYaml {
            target: ObjectRef {
                context: ctx(),
                namespace: Some("payments".to_owned()),
                kind: ResourceKind::ConfigMap,
                name: "settings".to_owned(),
            },
            yaml: "data:\n  token: sentinel-value-7f3a\n".to_owned(),
        };
        let shown = format!("{change:?}");
        assert!(!shown.contains("sentinel-value-7f3a"), "{shown}");
        assert!(shown.contains("yaml_bytes"));
    }
}
