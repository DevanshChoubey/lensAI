//! The confirmation dialog (`openConfirm` in `design/mock/index.html`) and the state machine
//! behind it, for every action that changes a cluster (rules A4, A5).
//!
//! The dialog never decides whether an action may run: `Api::confirm` is the gate (A4) and this
//! module only mirrors it, so a button is disabled when the gate would refuse and the gate's
//! refusal is still shown if it comes back anyway. Every request is a ticket polled each frame
//! (rule D1). The words about the object (effect, dry-run result, the backend's summary) are the
//! plan's and the backend's own, never rewritten here (rule C5).
//!
//! Flow: `Preparing` (ticket from `Api::prepare`) -> `Ready` -> `Confirming` (ticket from
//! `Api::confirm`) -> an outcome. `Done` closes the dialog and shows a toast; a conflict, a
//! cancellation or a failure stays on screen until the user closes it. A conflict is never
//! retried (rule A5).
//!
//! [`Confirmations`] is what the app owns: the open dialog, the toast after it, and the colour of
//! each context's chip.

mod view;

#[cfg(test)]
mod tests;

use crate::theme::Theme;
use egui::{Color32, Context};
use lens_api::{ActionPlan, Api, Confirmation, Ticket, TicketPoll};
use lens_core::{
    Action, ActionOutcome, ActionRisk, ContextId, DryRun, ObjectRef, QueryError, ResourceKind,
};
use std::collections::BTreeMap;
use std::time::{Duration, SystemTime};

/// How long the toast after a finished action stays.
const TOAST_FOR: Duration = Duration::from_secs(5);

/// The context as the dialog names it: the name and its colour (the mock's swatch).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextChip {
    /// The context's name.
    pub name: String,
    /// Its colour, as in the rail.
    pub color: Color32,
}

/// Why a dialog closed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Closed {
    /// The user cancelled, or the dialog was closed on a context switch. Nothing was sent.
    Dismissed,
    /// The backend accepted the action; `summary` is its own account of what happened.
    Done {
        /// The backend's words.
        summary: String,
    },
}

/// What the dialog shows besides the target, copied out of the plan when it is ready. The plan
/// itself is not `Clone` and is consumed by `Api::confirm`, so the dialog keeps this to keep
/// drawing while the request runs.
#[derive(Debug, Clone)]
struct PlanView {
    effect: String,
    dry_run: DryRun,
    risk: ActionRisk,
    needs_typed_name: bool,
    /// Why the gate would refuse this plan whatever the user does, mirrored so the button is
    /// disabled with the reason on screen.
    refusal: Option<String>,
}

impl PlanView {
    fn of(plan: &ActionPlan) -> Self {
        Self {
            effect: plan.effect().to_owned(),
            dry_run: plan.dry_run().clone(),
            risk: plan.risk(),
            needs_typed_name: plan.needs_typed_name(),
            refusal: dry_run_refusal(plan.action(), plan.dry_run()),
        }
    }
}

/// Mirrors the dry-run checks of `Api::confirm`: a rejected dry run never runs, and an action
/// that has a dry run does not run without an accepted one.
fn dry_run_refusal(action: Action, dry_run: &DryRun) -> Option<String> {
    match dry_run {
        DryRun::Accepted { .. } => None,
        DryRun::Rejected(error) => Some(format!(
            "The server's dry run refused this change: {}",
            error.message
        )),
        DryRun::NotOffered { reason } => action.supports_dry_run().then(|| {
            format!("This action must be dry-run first, and no dry run was offered: {reason}")
        }),
    }
}

/// Where the dialog is.
enum Stage {
    /// Reading the object and asking the server for a dry run.
    Preparing(Ticket<Result<ActionPlan, QueryError>>),
    /// The plan is shown and waits for the user.
    Ready,
    /// Preparing failed, or its answer never came. Nothing was sent.
    Unavailable(String),
    /// The user confirmed; the gate and the backend are working.
    Confirming(Ticket<ActionOutcome>),
    /// The action ended and the user has not closed the dialog: a conflict, a cancellation by
    /// the gate or a failure. (`Done` closes the dialog instead.)
    Outcome(ActionOutcome),
    /// The answer to a confirmed action never came, so whether it ran is not known.
    ResultUnknown,
    /// The dialog is over.
    Finished(Closed),
}

/// One confirmation: the target, the plan, what the user typed and where the request is.
pub struct ConfirmDialog {
    action: Action,
    target: ObjectRef,
    chip: ContextChip,
    stage: Stage,
    /// Set once the plan is ready; consumed by `Api::confirm`.
    plan: Option<ActionPlan>,
    view: Option<PlanView>,
    typed: String,
    /// Whether the field or button that should have focus has been given it yet.
    focused: bool,
}

impl ConfirmDialog {
    /// Starts preparing `action` on `target`: reads it and asks the server for a dry run. Nothing
    /// on the cluster changes.
    pub fn open(api: &Api, action: Action, target: ObjectRef, chip: ContextChip) -> Self {
        let ticket = api.prepare(action, target.clone());
        Self {
            action,
            target,
            chip,
            stage: Stage::Preparing(ticket),
            plan: None,
            view: None,
            typed: String::new(),
            focused: false,
        }
    }

    /// The object the dialog is about.
    pub fn target(&self) -> &ObjectRef {
        &self.target
    }

    /// True while a confirmed action is on its way: the user can no longer cancel it here.
    pub fn is_in_flight(&self) -> bool {
        matches!(self.stage, Stage::Confirming(_))
    }

    /// Whether the user may close the dialog now (Esc, Cancel, the backdrop).
    fn can_dismiss(&self) -> bool {
        !self.is_in_flight()
    }

    /// Whether the confirm button is enabled. The gate in `Api::confirm` decides for real; this
    /// only keeps the UI from offering what the gate would refuse.
    fn can_confirm(&self) -> bool {
        let Some(view) = &self.view else {
            return false;
        };
        matches!(self.stage, Stage::Ready)
            && view.refusal.is_none()
            && (!view.needs_typed_name || self.typed.trim() == self.target.name)
    }

    /// Polls the tickets and draws one frame. Returns why the dialog closed, once it has.
    pub fn show(&mut self, ctx: &Context, theme: &Theme, api: &Api) -> Option<Closed> {
        self.poll();
        if let Stage::Finished(closed) = &self.stage {
            return Some(closed.clone());
        }
        if matches!(self.stage, Stage::Preparing(_) | Stage::Confirming(_)) {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        let reaction = view::draw(self, ctx, theme);
        if reaction.confirm {
            self.confirm(api);
        } else if reaction.cancel && self.can_dismiss() {
            self.stage = Stage::Finished(Closed::Dismissed);
        }
        match &self.stage {
            Stage::Finished(closed) => Some(closed.clone()),
            Stage::Preparing(_)
            | Stage::Ready
            | Stage::Unavailable(_)
            | Stage::Confirming(_)
            | Stage::Outcome(_)
            | Stage::ResultUnknown => None,
        }
    }

    /// Moves tickets that have answered to their next stage.
    fn poll(&mut self) {
        let next = match &mut self.stage {
            Stage::Preparing(ticket) => match ticket.poll() {
                TicketPoll::Pending => None,
                TicketPoll::Ready(Ok(plan)) => {
                    self.view = Some(PlanView::of(&plan));
                    self.plan = Some(plan);
                    Some(Stage::Ready)
                }
                TicketPoll::Ready(Err(error)) => Some(Stage::Unavailable(format!(
                    "{}: {}",
                    error.kind, error.message
                ))),
                TicketPoll::Lost => Some(Stage::Unavailable(
                    "the request stopped before it answered".to_owned(),
                )),
            },
            Stage::Confirming(ticket) => match ticket.poll() {
                TicketPoll::Pending => None,
                TicketPoll::Ready(ActionOutcome::Done { summary }) => {
                    Some(Stage::Finished(Closed::Done { summary }))
                }
                TicketPoll::Ready(outcome) => Some(Stage::Outcome(outcome)),
                TicketPoll::Lost => Some(Stage::ResultUnknown),
            },
            Stage::Ready
            | Stage::Unavailable(_)
            | Stage::Outcome(_)
            | Stage::ResultUnknown
            | Stage::Finished(_) => None,
        };
        if let Some(next) = next {
            self.stage = next;
            self.focused = false;
        }
    }

    /// Sends the confirmation to the gate. Only from `Ready`, and only when the button was
    /// enabled; the gate checks it all again.
    fn confirm(&mut self, api: &Api) {
        if !self.can_confirm() {
            return;
        }
        let Some(plan) = self.plan.take() else {
            return;
        };
        let needs_name = self.view.as_ref().is_some_and(|v| v.needs_typed_name);
        let confirmation = Confirmation {
            typed_name: needs_name.then(|| self.typed.trim().to_owned()),
        };
        self.stage = Stage::Confirming(api.confirm(plan, confirmation));
    }
}

/// A short message at the bottom of the window (`.toast` in the mock).
#[derive(Debug, Clone)]
struct Toast {
    text: String,
    until: SystemTime,
}

/// What the app owns for confirmations: at most one open dialog, the toast after it, and each
/// context's chip.
#[derive(Default)]
pub struct Confirmations {
    dialog: Option<ConfirmDialog>,
    chips: BTreeMap<ContextId, ContextChip>,
    toast: Option<Toast>,
}

impl Confirmations {
    /// No dialog, no toast.
    pub fn new() -> Self {
        Self::default()
    }

    /// Tells the dialog how to name and colour each context. Called each frame by the app.
    pub fn set_contexts(&mut self, chips: impl IntoIterator<Item = (ContextId, ContextChip)>) {
        self.chips = chips.into_iter().collect();
    }

    /// Whether a dialog is open.
    pub fn is_open(&self) -> bool {
        self.dialog.is_some()
    }

    /// The open dialog, if any.
    pub fn dialog(&self) -> Option<&ConfirmDialog> {
        self.dialog.as_ref()
    }

    /// The toast's words while it is showing.
    pub fn toast_text(&self) -> Option<&str> {
        self.toast.as_ref().map(|t| t.text.as_str())
    }

    /// Opens the Delete confirmation for the pod `target`: the Pods screen's Delete key and the
    /// detail panel's Delete button both come here. Does nothing and returns false while another
    /// dialog is open.
    pub fn request_delete(&mut self, api: &Api, target: ObjectRef) -> bool {
        self.request(api, Action::DeletePod, target)
    }

    /// Opens the confirmation for `action` on `target`. False while another dialog is open.
    pub fn request(&mut self, api: &Api, action: Action, target: ObjectRef) -> bool {
        if self.dialog.is_some() {
            return false;
        }
        let chip = self
            .chips
            .get(&target.context)
            .cloned()
            .unwrap_or_else(|| ContextChip {
                name: target.context.as_str().to_owned(),
                color: Color32::GRAY,
            });
        self.dialog = Some(ConfirmDialog::open(api, action, target, chip));
        true
    }

    /// The context or namespace is being switched away from `context`: every pending
    /// confirmation for it is cancelled in the gate and an open dialog closes (rule A5). A
    /// dialog whose confirmed request is already on its way stays until the backend answers, so
    /// its outcome is reported; it names its own context.
    pub fn switched_from(&mut self, api: &Api, context: &ContextId) {
        api.cancel_pending(context);
        if self.dialog.as_ref().is_some_and(|d| !d.is_in_flight()) {
            self.dialog = None;
        }
    }

    /// Draws the dialog and the toast, and turns a finished action into the toast.
    pub fn show(&mut self, ctx: &Context, theme: &Theme, api: &Api, now: SystemTime) {
        if let Some(dialog) = &mut self.dialog
            && let Some(closed) = dialog.show(ctx, theme, api)
        {
            self.dialog = None;
            match closed {
                Closed::Dismissed => {}
                Closed::Done { summary } => {
                    self.toast = Some(Toast {
                        text: summary,
                        until: now + TOAST_FOR,
                    });
                }
            }
        }
        if let Some(toast) = &self.toast {
            match toast.until.duration_since(now) {
                Ok(left) if !left.is_zero() => {
                    view::toast(ctx, theme, &toast.text);
                    ctx.request_repaint_after(left);
                }
                Ok(_) | Err(_) => self.toast = None,
            }
        }
    }
}

/// What kind of object a dialog's words call it, lower case ("pod").
fn kind_word(kind: ResourceKind) -> String {
    kind.as_str().to_lowercase()
}
