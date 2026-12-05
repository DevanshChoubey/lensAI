//! The Helm confirmation (`CONFIRMS.rollback`, `uninstall` and `reveal-values` in
//! `design/mock/index.html`; rules A4, A5, D4, D7).
//!
//! A rollback, an uninstall and a values reveal are not `Action`s (an `Action` is `Copy` and
//! carries no strings), so they share one small state machine beside the confirmation dialog, as
//! the secret reveal and the apply do. Everything about the release (the effect line, the dry-run
//! line, the revision the run is bound to, whether the name must be typed) is the plan's: this
//! module copies it out and never works any of it out itself (rule C5).
//!
//! Flow: `Preparing` (`Api::prepare_helm` or `Api::prepare_reveal_values`) -> `Ready` ->
//! `Confirming` (`Api::run_helm_op` or `Api::reveal_values`) -> an end. A run that Helm answers
//! (done, moved, failed) closes the dialog and goes to the screen as a banner; a refusal by the
//! gate, a failed reveal and a lost answer stay on screen until the user closes the dialog. A
//! conflict is never retried (rule A5).

use super::ContextChip;
use super::reveal::Failure;
use kubecortex_api::{Api, Confirmation, HelmPlan, RevealedValues, Ticket, TicketPoll, ValuesPlan};
use kubecortex_core::{HelmOp, HelmOutcome, NamespaceScope, Origin, QueryError, ReleaseRef};
use std::fmt;

/// What the user asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelmKind {
    /// Roll back to the revision `to`.
    Rollback {
        /// The revision whose content comes back.
        to: i64,
    },
    /// Uninstall the release.
    Uninstall,
    /// Show the values of `revision` for 60 seconds.
    Values {
        /// The revision whose values are shown.
        revision: i64,
    },
}

impl HelmKind {
    /// The button's own words (`CONFIRMS.*.verb`).
    pub(super) fn verb(self) -> &'static str {
        match self {
            Self::Rollback { to } => HelmOp::Rollback { to }.verb(),
            Self::Uninstall => HelmOp::Uninstall.verb(),
            Self::Values { .. } => "Reveal release values",
        }
    }
}

/// A run that Helm answered, for the screen's banner.
#[derive(Debug)]
pub struct HelmRan {
    /// The release it was aimed at.
    pub release: ReleaseRef,
    /// What was asked.
    pub op: HelmOp,
    /// The revision the run was bound to.
    pub bound: i64,
    /// How it ended. Its `Debug` hides Helm's text (rule D7).
    pub outcome: HelmOutcome,
}

/// How a Helm dialog ended, for the app. Taken once with `Confirmations::take_helm_end`.
#[derive(Debug)]
pub enum HelmEnd {
    /// The values arrived. They are read in `scope`; the app drops them unless the open context
    /// and scope are still those.
    Values {
        /// The values and their expiry.
        revealed: RevealedValues,
        /// The namespace scope the dialog was opened in.
        scope: NamespaceScope,
    },
    /// Helm answered a rollback or uninstall (done, moved or failed).
    Ran(HelmRan),
    /// The dialog was closed. Nothing was sent, or the gate refused it.
    Dismissed,
}

/// What the dialog shows about a plan, copied out of it when it is ready: the plan itself is
/// consumed by the confirmation.
#[derive(Debug, Clone)]
pub(super) struct Facts {
    pub(super) effect: String,
    /// The notice under the effect: the dry-run line, or the permission line.
    pub(super) lines: Vec<String>,
    /// Why confirm must stay off whatever the user does.
    pub(super) refusal: bool,
    pub(super) needs_typed_name: bool,
}

/// Where the dialog is.
pub(super) enum Stage {
    /// Reading the release and asking Helm for a dry run.
    PreparingRun(Ticket<Result<HelmPlan, QueryError>>),
    /// Reading the release and checking `get secrets`.
    PreparingValues(Ticket<Result<ValuesPlan, QueryError>>),
    /// The plan is shown and waits for the user.
    Ready,
    /// Preparing failed or the plan cannot be confirmed (no helm, pending, no such revision).
    Unavailable(Failure),
    /// The user confirmed a rollback or uninstall; the gate and Helm are working.
    ConfirmingRun(Ticket<HelmOutcome>, Sent),
    /// The user confirmed a reveal.
    ConfirmingValues(Ticket<Result<RevealedValues, QueryError>>),
    /// The gate refused, or a reveal failed. Nothing ran.
    Stopped(Stopped),
    /// The answer never came, so whether Helm ran is not known.
    Unknown,
}

/// What a confirmed run was bound to, taken from the plan when it was sent.
#[derive(Clone, Copy)]
pub(super) struct Sent {
    op: HelmOp,
    bound: i64,
}

/// Why a confirmed request did not end in an outcome of its own.
pub(super) enum Stopped {
    /// The gate refused before any call.
    Refused(String),
    /// A reveal failed.
    Failed(Failure),
}

enum Plan {
    Run(HelmPlan),
    Values(ValuesPlan),
}

/// One Helm confirmation: the release, what was asked, the plan and what the user typed.
pub(super) struct HelmDialog {
    pub(super) kind: HelmKind,
    pub(super) release: ReleaseRef,
    pub(super) chip: ContextChip,
    scope: NamespaceScope,
    pub(super) stage: Stage,
    plan: Option<Plan>,
    pub(super) facts: Option<Facts>,
    pub(super) typed: String,
    /// Whether the typed-name field or the button that should have focus has been given it.
    pub(super) focused: bool,
    /// Who asked: the user's click, or an assistant proposal they opened (the origin line).
    pub(super) origin: Origin,
}

impl fmt::Debug for HelmDialog {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HelmDialog")
            .field("kind", &self.kind)
            .field("release", &self.release.name)
            .finish_non_exhaustive()
    }
}

impl HelmDialog {
    pub(super) fn open(
        api: &Api,
        release: ReleaseRef,
        kind: HelmKind,
        chip: ContextChip,
        scope: NamespaceScope,
    ) -> Self {
        let stage = match kind {
            HelmKind::Rollback { to } => {
                Stage::PreparingRun(api.prepare_helm(&release, HelmOp::Rollback { to }))
            }
            HelmKind::Uninstall => {
                Stage::PreparingRun(api.prepare_helm(&release, HelmOp::Uninstall))
            }
            HelmKind::Values { revision } => {
                Stage::PreparingValues(api.prepare_reveal_values(&release, revision))
            }
        };
        Self {
            kind,
            release,
            chip,
            scope,
            stage,
            plan: None,
            facts: None,
            typed: String::new(),
            focused: false,
            origin: Origin::User,
        }
    }

    /// A dialog over a rollback plan `Api::review_proposal` prepared: shown ready, with the
    /// plan's origin on its origin line.
    pub(super) fn from_plan(plan: HelmPlan, chip: ContextChip) -> Self {
        let to = match plan.op() {
            HelmOp::Rollback { to } => Some(to),
            HelmOp::Uninstall => None,
        };
        let kind = to.map_or(HelmKind::Uninstall, |to| HelmKind::Rollback { to });
        Self {
            kind,
            release: plan.release().clone(),
            chip,
            scope: NamespaceScope::All,
            stage: Stage::Ready,
            facts: Some(facts_of_run(&plan)),
            origin: plan.origin(),
            plan: Some(Plan::Run(plan)),
            typed: String::new(),
            focused: false,
        }
    }

    /// Whether the confirm button is enabled. The gate decides for real.
    pub(super) fn can_confirm(&self) -> bool {
        let Some(facts) = &self.facts else {
            return false;
        };
        matches!(self.stage, Stage::Ready)
            && self.plan.is_some()
            && !facts.refusal
            && (!facts.needs_typed_name || self.typed.trim() == self.release.name)
    }

    /// True while a confirmed request is on its way: the user can no longer cancel it here (a
    /// confirmed Helm run is never cancelled, rule D4).
    pub(super) fn is_in_flight(&self) -> bool {
        matches!(
            self.stage,
            Stage::ConfirmingRun(..) | Stage::ConfirmingValues(_)
        )
    }

    /// Moves a ticket that has answered to its next stage. An end that closes the dialog is
    /// returned.
    pub(super) fn poll(&mut self) -> Option<HelmEnd> {
        let next = match &mut self.stage {
            Stage::PreparingRun(ticket) => match ticket.poll() {
                TicketPoll::Pending => None,
                TicketPoll::Ready(Ok(plan)) => {
                    self.facts = Some(facts_of_run(&plan));
                    self.plan = Some(Plan::Run(plan));
                    Some(Stage::Ready)
                }
                TicketPoll::Ready(Err(error)) => Some(Stage::Unavailable(Failure::of(&error))),
                TicketPoll::Lost => Some(Stage::Unavailable(Failure::Lost)),
            },
            Stage::PreparingValues(ticket) => match ticket.poll() {
                TicketPoll::Pending => None,
                TicketPoll::Ready(Ok(plan)) => {
                    self.facts = Some(facts_of_values(&plan));
                    self.plan = Some(Plan::Values(plan));
                    Some(Stage::Ready)
                }
                TicketPoll::Ready(Err(error)) => Some(Stage::Unavailable(Failure::of(&error))),
                TicketPoll::Lost => Some(Stage::Unavailable(Failure::Lost)),
            },
            Stage::ConfirmingRun(ticket, sent) => match ticket.poll() {
                TicketPoll::Pending => None,
                TicketPoll::Ready(HelmOutcome::Cancelled { reason }) => {
                    Some(Stage::Stopped(Stopped::Refused(reason)))
                }
                TicketPoll::Ready(
                    outcome @ (HelmOutcome::Done { .. }
                    | HelmOutcome::Conflict(_)
                    | HelmOutcome::Failed { .. }),
                ) => {
                    return Some(HelmEnd::Ran(HelmRan {
                        release: self.release.clone(),
                        op: sent.op,
                        bound: sent.bound,
                        outcome,
                    }));
                }
                TicketPoll::Lost => Some(Stage::Unknown),
            },
            Stage::ConfirmingValues(ticket) => match ticket.poll() {
                TicketPoll::Pending => None,
                TicketPoll::Ready(Ok(revealed)) => {
                    return Some(HelmEnd::Values {
                        revealed,
                        scope: self.scope.clone(),
                    });
                }
                TicketPoll::Ready(Err(error)) => {
                    Some(Stage::Stopped(Stopped::Failed(Failure::of(&error))))
                }
                TicketPoll::Lost => Some(Stage::Stopped(Stopped::Failed(Failure::Lost))),
            },
            Stage::Ready | Stage::Unavailable(_) | Stage::Stopped(_) | Stage::Unknown => None,
        };
        if let Some(next) = next {
            self.stage = next;
            self.focused = false;
        }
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
        let needs_name = self.facts.as_ref().is_some_and(|f| f.needs_typed_name);
        let confirmation = Confirmation {
            typed_name: needs_name.then(|| self.typed.trim().to_owned()),
        };
        self.stage = match plan {
            Plan::Run(plan) => {
                let sent = Sent {
                    op: plan.op(),
                    bound: plan.bound_revision(),
                };
                Stage::ConfirmingRun(api.run_helm_op(plan, confirmation), sent)
            }
            Plan::Values(plan) => Stage::ConfirmingValues(api.reveal_values(plan, confirmation)),
        };
        self.focused = false;
    }
}

fn facts_of_run(plan: &HelmPlan) -> Facts {
    Facts {
        effect: plan.effect(),
        lines: vec![plan.dry_run_line()],
        refusal: plan.blocked(),
        needs_typed_name: plan.needs_typed_name(),
    }
}

fn facts_of_values(plan: &ValuesPlan) -> Facts {
    let mut lines = vec![plan.permission_line()];
    if !plan.permission_allowed() {
        lines.push("Nothing was read, and the button is disabled.".to_owned());
    }
    Facts {
        effect: plan.effect(),
        lines,
        refusal: !plan.permission_allowed(),
        needs_typed_name: plan.needs_typed_name(),
    }
}
