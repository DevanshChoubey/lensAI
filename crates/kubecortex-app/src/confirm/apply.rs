//! The apply confirmation of Edit YAML (`CONFIRMS.apply` in `design/mock/index.html`; rules A4,
//! A5, A9).
//!
//! An apply is not an `Action` (an `Action` is `Copy` and cannot carry a document), so it has its
//! own small state machine beside the confirmation dialog, as the secret reveal does. The plan
//! comes from the Edit YAML screen, which made it with `Api::prepare_apply`; this dialog only
//! shows what the plan carries and sends the user's confirmation to `Api::apply`, the gate.
//!
//! Flow: `Ready` -> `Confirming` (ticket from `Api::apply`) -> an end. `Done` closes the dialog
//! and shows a toast. A conflict closes it and goes back to the screen, which shows both
//! versions; it is never retried (rule A5). A refusal by the gate, a failure and a lost answer
//! stay on screen until the user closes the dialog. A dialog closed before it was confirmed hands
//! the plan back, so the screen keeps what the user already checked.

use super::ContextChip;
use kubecortex_api::{Api, ApplyPlan, Confirmation, Ticket, TicketPoll};
use kubecortex_core::{ActionRisk, ApplyConflict, ApplyOutcome, DryRun, ObjectRef, QueryError};

/// How an apply dialog ended, for the screen that asked for it. Taken once with
/// `Confirmations::take_apply_end`.
#[derive(Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "the plan is moved once, from the dialog to the screen; boxing it buys nothing"
)]
pub enum ApplyEnd {
    /// The server stored the replacement. `summary` is the backend's own account.
    Applied {
        /// What happened, in the backend's words.
        summary: String,
    },
    /// The object moved after the editor opened it. Nothing was applied; the screen shows both
    /// versions and the apply is never retried (rule A5).
    Conflict(ApplyConflict),
    /// The dialog was closed. The plan is given back when it was never confirmed; `None` when
    /// the confirmation was sent (and refused or failed), so the plan is spent and the text needs
    /// a new dry run.
    Dismissed(Option<ApplyPlan>),
}

/// What the dialog shows about the plan, copied out of it when the dialog opens: the plan itself
/// is consumed by `Api::apply`.
#[derive(Debug, Clone)]
pub(super) struct Facts {
    pub(super) effect: String,
    /// The lines of the dry-run notice.
    pub(super) dry_run: Vec<String>,
    pub(super) risk: ActionRisk,
    pub(super) needs_typed_name: bool,
    /// Why the gate would refuse this plan whatever the user does, mirrored so the button is
    /// disabled with the reason on screen.
    pub(super) refusal: Option<String>,
}

impl Facts {
    fn of(plan: &ApplyPlan) -> Self {
        let version = plan.opened_version();
        let dry_run = match plan.dry_run() {
            DryRun::Accepted { summary } => {
                vec![
                    format!("Dry run: passed at resourceVersion {version}."),
                    summary.clone(),
                ]
            }
            DryRun::Rejected(error) => {
                vec![format!("Dry run: refused. {}", error.message)]
            }
            DryRun::NotOffered { reason } => {
                vec![format!("Dry run: not offered. {reason}")]
            }
        };
        Self {
            effect: plan.effect().to_owned(),
            dry_run,
            risk: plan.risk(),
            needs_typed_name: plan.needs_typed_name(),
            refusal: plan.blocked(),
        }
    }
}

/// Where the dialog is.
pub(super) enum Stage {
    /// The plan is shown and waits for the user.
    Ready,
    /// The user confirmed; the gate and the backend are working.
    Confirming(Ticket<ApplyOutcome>),
    /// The gate refused the apply, or it failed. Nothing was replaced.
    Stopped(Stopped),
    /// The answer never came, so whether the object was replaced is not known.
    Unknown,
}

/// Why a confirmed apply did not replace the object.
pub(super) enum Stopped {
    /// The gate refused it and the cluster was not touched.
    Cancelled(String),
    /// The request failed.
    Failed(QueryError),
}

/// One apply confirmation: the target, the plan and what the user typed.
pub(super) struct ApplyDialog {
    pub(super) target: ObjectRef,
    pub(super) chip: ContextChip,
    pub(super) stage: Stage,
    plan: Option<ApplyPlan>,
    pub(super) facts: Facts,
    pub(super) typed: String,
    /// Whether the typed-name field or the button that should have focus has been given it.
    pub(super) focused: bool,
}

impl ApplyDialog {
    pub(super) fn open(plan: ApplyPlan, chip: ContextChip) -> Self {
        Self {
            target: plan.target().clone(),
            chip,
            stage: Stage::Ready,
            facts: Facts::of(&plan),
            plan: Some(plan),
            typed: String::new(),
            focused: false,
        }
    }

    /// Whether the confirm button is enabled. The gate in `Api::apply` decides for real.
    pub(super) fn can_confirm(&self) -> bool {
        matches!(self.stage, Stage::Ready)
            && self.plan.is_some()
            && self.facts.refusal.is_none()
            && (!self.facts.needs_typed_name || self.typed.trim() == self.target.name)
    }

    /// True while a confirmed apply is on its way: the user can no longer cancel it here.
    pub(super) fn is_in_flight(&self) -> bool {
        matches!(self.stage, Stage::Confirming(_))
    }

    /// Moves a ticket that has answered to its next stage. An end that closes the dialog is
    /// returned (a conflict, or done).
    pub(super) fn poll(&mut self) -> Option<ApplyEnd> {
        let Stage::Confirming(ticket) = &mut self.stage else {
            return None;
        };
        let next = match ticket.poll() {
            TicketPoll::Pending => return None,
            TicketPoll::Ready(ApplyOutcome::Done { summary }) => {
                return Some(ApplyEnd::Applied { summary });
            }
            TicketPoll::Ready(ApplyOutcome::Conflict(conflict)) => {
                return Some(ApplyEnd::Conflict(conflict));
            }
            TicketPoll::Ready(ApplyOutcome::Cancelled { reason }) => {
                Stage::Stopped(Stopped::Cancelled(reason))
            }
            TicketPoll::Ready(ApplyOutcome::Failed(error)) => {
                Stage::Stopped(Stopped::Failed(error))
            }
            TicketPoll::Lost => Stage::Unknown,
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
        let Some(plan) = self.plan.take() else {
            return;
        };
        let confirmation = Confirmation {
            typed_name: self
                .facts
                .needs_typed_name
                .then(|| self.typed.trim().to_owned()),
        };
        self.stage = Stage::Confirming(api.apply(plan, confirmation));
        self.focused = false;
    }

    /// Closes the dialog: the plan goes back to the screen when it was never sent.
    pub(super) fn into_dismissed(self) -> ApplyEnd {
        ApplyEnd::Dismissed(self.plan)
    }
}
