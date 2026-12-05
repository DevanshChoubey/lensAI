//! The node-shell confirmation (`CONFIRMS.nodeshell` in `design/mock/index.html`; rules A4, A5).
//!
//! Opening a node shell creates a privileged pod, so it is the heaviest confirmation there is: a
//! destructive-grade dialog, with the node's name typed on a protected context. Like the apply
//! dialog it is a small state machine beside the generic one, because its plan is not an
//! `Action`: it comes from `Api::prepare_node_shell` and is spent by `Api::open_node_shell`.
//!
//! Flow: `Preparing` (a dry run of the pod) -> `Ready` -> `Opening` -> the session is handed to
//! the dock. A failure, or a refusal by the gate, stays on screen until the user closes it. The
//! words about the pod and the dry run are the plan's (rule C5).

use super::ContextChip;
use kubecortex_api::{Api, Confirmation, NodeShellPlan, TerminalSession, Ticket, TicketPoll};
use kubecortex_core::{DryRun, ObjectRef, QueryError, TermSize};

/// How a node-shell dialog ended, taken once with `Confirmations::take_node_shell_end`.
pub enum NodeShellEnd {
    /// The shell is open; the session is the dock's to keep.
    Opened(TerminalSession),
    /// The dialog was closed and nothing was created.
    Dismissed,
}

impl std::fmt::Debug for NodeShellEnd {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Opened(_) => f.write_str("NodeShellEnd::Opened"),
            Self::Dismissed => f.write_str("NodeShellEnd::Dismissed"),
        }
    }
}

/// What the dialog shows about the plan, copied out of it when it arrives.
#[derive(Debug, Clone)]
pub(super) struct Facts {
    pub(super) effect: String,
    pub(super) dry_run: Vec<String>,
    pub(super) needs_typed_name: bool,
    /// Why the gate would refuse the plan whatever the user does.
    pub(super) refusal: Option<String>,
}

impl Facts {
    fn of(plan: &NodeShellPlan) -> Self {
        let (dry_run, refusal) = match plan.dry_run() {
            DryRun::Accepted { summary } => (vec![format!("Dry run: allowed. {summary}")], None),
            DryRun::Rejected(error) => (
                vec![format!("Dry run: refused. {}", error.message)],
                Some(error.message.clone()),
            ),
            DryRun::NotOffered { reason } => (
                vec![format!("Dry run: not offered. {reason}")],
                Some(reason.clone()),
            ),
        };
        Self {
            effect: plan.effect().to_owned(),
            dry_run,
            needs_typed_name: plan.needs_typed_name(),
            refusal,
        }
    }
}

/// Where the dialog is.
pub(super) enum Stage {
    /// The node is being read and the pod dry-run.
    Preparing(Ticket<Result<NodeShellPlan, QueryError>>),
    /// The plan is shown and waits for the user.
    Ready(Box<NodeShellPlan>),
    /// The user confirmed; the gate and the cluster are working.
    Opening(Ticket<Result<TerminalSession, QueryError>>),
    /// Nothing was created: the plan could not be made, or the gate or the cluster refused.
    Stopped(QueryError),
    /// The answer never came, so whether a pod was created is not known.
    Unknown,
}

/// One node-shell confirmation.
pub(super) struct NodeShellDialog {
    pub(super) target: ObjectRef,
    pub(super) chip: ContextChip,
    pub(super) stage: Stage,
    pub(super) facts: Option<Facts>,
    pub(super) typed: String,
    pub(super) focused: bool,
    size: TermSize,
}

impl NodeShellDialog {
    pub(super) fn open(api: &Api, chip: ContextChip, target: ObjectRef, size: TermSize) -> Self {
        let stage =
            Stage::Preparing(api.prepare_node_shell(target.context.clone(), target.name.clone()));
        Self {
            target,
            chip,
            stage,
            facts: None,
            typed: String::new(),
            focused: false,
            size,
        }
    }

    /// Whether the confirm button is enabled. The gate in `Api::open_node_shell` decides for real.
    pub(super) fn can_confirm(&self) -> bool {
        let Some(facts) = &self.facts else {
            return false;
        };
        matches!(self.stage, Stage::Ready(_))
            && facts.refusal.is_none()
            && (!facts.needs_typed_name || self.typed.trim() == self.target.name)
    }

    /// True while a confirmed request is on its way.
    pub(super) fn is_in_flight(&self) -> bool {
        matches!(self.stage, Stage::Opening(_))
    }

    /// Moves a ticket that has answered to its next stage. A finished shell is returned.
    pub(super) fn poll(&mut self) -> Option<TerminalSession> {
        let next = match &mut self.stage {
            Stage::Preparing(ticket) => match ticket.poll() {
                TicketPoll::Pending => return None,
                TicketPoll::Ready(Ok(plan)) => {
                    self.facts = Some(Facts::of(&plan));
                    Stage::Ready(Box::new(plan))
                }
                TicketPoll::Ready(Err(error)) => Stage::Stopped(error),
                TicketPoll::Lost => Stage::Unknown,
            },
            Stage::Opening(ticket) => match ticket.poll() {
                TicketPoll::Pending => return None,
                TicketPoll::Ready(Ok(session)) => return Some(session),
                TicketPoll::Ready(Err(error)) => Stage::Stopped(error),
                TicketPoll::Lost => Stage::Unknown,
            },
            Stage::Ready(_) | Stage::Stopped(_) | Stage::Unknown => return None,
        };
        self.stage = next;
        self.focused = false;
        None
    }

    /// Sends the confirmation to the gate. Only from `Ready`, and only when the button was
    /// enabled; the gate checks it all again.
    pub(super) fn confirm(&mut self, api: &Api) {
        if !self.can_confirm() {
            return;
        }
        let needs = self.facts.as_ref().is_some_and(|f| f.needs_typed_name);
        let confirmation = Confirmation {
            typed_name: needs.then(|| self.typed.trim().to_owned()),
        };
        let stage = std::mem::replace(&mut self.stage, Stage::Unknown);
        self.stage = match stage {
            Stage::Ready(plan) => {
                Stage::Opening(api.open_node_shell(*plan, confirmation, self.size))
            }
            other @ (Stage::Preparing(_)
            | Stage::Opening(_)
            | Stage::Stopped(_)
            | Stage::Unknown) => other,
        };
        self.focused = false;
    }
}
