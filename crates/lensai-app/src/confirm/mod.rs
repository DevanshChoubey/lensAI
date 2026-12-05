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
//! cancellation, a partial result or a failure stays on screen until the user closes it. A
//! conflict is never retried (rule A5).
//!
//! Scale starts one step earlier, in `Form`: the replicas field (see `scale`). Nothing is
//! prepared until the user presses Next, and any edit of the field afterwards drops the plan and
//! goes back to `Form`, so a plan is only ever confirmed for the number the field shows.
//!
//! The secret reveal is not an action and has its own dialog and holder (`reveal`); it sits in
//! [`Confirmations`] so that it shares the modality, the cancel-on-switch and the clock.
//!
//! [`Confirmations`] is what the app owns: the open dialog, the toast after it, and the colour of
//! each context's chip.

mod apply;
mod apply_view;
mod copy;
mod debug;
mod fit;
mod form;
mod helm;
mod helm_view;
mod node_shell;
mod node_shell_view;
mod ops;
mod ops_bulk;
mod ops_bulk_view;
mod ops_show;
mod ops_view;
mod origin;
mod reveal;
mod reveal_view;
mod scale;
mod view;
pub use apply::ApplyEnd;
pub(crate) use copy::{CopyAsk, CopyDialog};
pub(crate) use debug::{DebugAsk, DebugDialog};
pub use helm::{HelmEnd, HelmKind, HelmRan};
pub use node_shell::NodeShellEnd;
pub use ops::{OpsEnd, OpsOpen, OpsPrep, OpsStart, PrDraftHook};
pub use ops_bulk::{BulkItem, BulkOpen};
pub(crate) use ops_view::pr_draft_slot;
pub use origin::NotOpened;
pub use reveal::{RevealView, ShownView};
use view::Press;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_fit;
#[cfg(test)]
mod tests_scale;

use crate::theme::Theme;
use egui::{Color32, Context};
use lensai_api::{ActionPlan, Api, ApplyPlan, Confirmation, Ticket, TicketPoll};
use lensai_core::{
    Action, ActionOutcome, ActionRisk, ContextId, DryRun, NamespaceScope, ObjectRef, Origin,
    QueryError, ReleaseRef, ResourceKind, TermSize,
};
use std::collections::BTreeMap;
use std::fmt;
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
    /// The action the plan was prepared for (for scale: with the replicas it was prepared with).
    action: Action,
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
            action: plan.action(),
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
    /// Scale only: the replicas field is open and nothing has been asked of the server yet.
    Form,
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
    /// Scale only: the replicas field.
    scale: Option<scale::ScaleField>,
    /// Whether the field or button that should have focus has been given it yet.
    focused: bool,
    /// Who asked: the user's click, or an assistant proposal they opened (the origin line).
    origin: Origin,
}

impl ConfirmDialog {
    /// Starts preparing `action` on `target`: reads it and asks the server for a dry run. Nothing
    /// on the cluster changes. A scale starts at its replicas field instead, holding the
    /// `replicas` given as the number the deployment has now, and prepares on Next.
    pub fn open(api: &Api, action: Action, target: ObjectRef, chip: ContextChip) -> Self {
        let (stage, scale) = match action {
            Action::ScaleDeployment { replicas } => {
                (Stage::Form, Some(scale::ScaleField::new(replicas)))
            }
            Action::DeletePod
            | Action::RestartDeployment
            | Action::CordonNode
            | Action::UncordonNode
            | Action::DrainNode => (Stage::Preparing(api.prepare(action, target.clone())), None),
        };
        Self {
            action,
            target,
            chip,
            stage,
            plan: None,
            view: None,
            typed: String::new(),
            scale,
            focused: false,
            origin: Origin::User,
        }
    }

    /// A dialog over a plan that is already prepared (`Api::review_proposal`): shown ready, with
    /// the plan's origin on its origin line. The plan is the engine's, dry run included.
    pub(super) fn from_plan(plan: ActionPlan, chip: ContextChip) -> Self {
        Self {
            action: plan.action(),
            target: plan.target().clone(),
            chip,
            stage: Stage::Ready,
            view: Some(PlanView::of(&plan)),
            origin: plan.origin(),
            plan: Some(plan),
            typed: String::new(),
            scale: None,
            focused: false,
        }
    }

    /// What the dialog is about to do or has prepared. For a scale it follows the field only
    /// once Next was pressed.
    pub fn action(&self) -> Action {
        self.action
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
            && view.action == self.action
            && self.field_agrees()
            && view.refusal.is_none()
            && (!view.needs_typed_name || self.typed.trim() == self.target.name)
    }

    /// Whether the replicas field still holds the number the action was prepared for. Always true
    /// for an action without a field. A plan for another number is never confirmed.
    fn field_agrees(&self) -> bool {
        match (&self.scale, self.action) {
            (Some(field), Action::ScaleDeployment { replicas }) => field.parsed() == Some(replicas),
            (Some(_), _) => false,
            (None, _) => true,
        }
    }

    /// Next, on a scale: asks the server for a dry run of the number in the field.
    fn next(&mut self, api: &Api) {
        if !matches!(self.stage, Stage::Form) {
            return;
        }
        let Some(replicas) = self.scale.as_ref().and_then(scale::ScaleField::parsed) else {
            return;
        };
        self.action = Action::ScaleDeployment { replicas };
        self.stage = Stage::Preparing(api.prepare(self.action, self.target.clone()));
        self.focused = false;
    }

    /// The replicas field changed: whatever was prepared is for another number. The plan and the
    /// typed name are dropped (and a late answer for the old number with them: its ticket goes
    /// with the stage), and the dialog waits for Next.
    fn field_edited(&mut self) {
        if matches!(self.stage, Stage::Confirming(_) | Stage::Finished(_)) {
            return;
        }
        self.plan = None;
        self.view = None;
        self.typed.clear();
        self.stage = Stage::Form;
        // Keep the cursor in the field.
        self.focused = true;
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
        if reaction.edited {
            self.field_edited();
        }
        match reaction.pressed {
            Some(Press::Next) => self.next(api),
            Some(Press::Confirm) => self.confirm(api),
            Some(Press::Cancel) if self.can_dismiss() => {
                self.stage = Stage::Finished(Closed::Dismissed);
            }
            Some(Press::Cancel) | None => {}
        }
        match &self.stage {
            Stage::Finished(closed) => Some(closed.clone()),
            Stage::Form
            | Stage::Preparing(_)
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
            Stage::Form
            | Stage::Ready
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
        if plan.action() != self.action {
            // Not reachable through `can_confirm`; kept so a stale plan is never sent.
            return;
        }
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
    reveals: reveal::Reveals,
    /// The Edit YAML apply confirmation, when one is open.
    apply: Option<apply::ApplyDialog>,
    /// How the last apply dialog ended, until the Edit YAML screen takes it.
    apply_end: Option<ApplyEnd>,
    /// The node-shell confirmation, when one is open.
    node_shell: Option<node_shell::NodeShellDialog>,
    /// How the last node-shell dialog ended, until the app takes it.
    node_shell_end: Option<NodeShellEnd>,
    /// The Helm confirmation (rollback, uninstall, values), when one is open.
    helm: Option<helm::HelmDialog>,
    /// How the last Helm dialog ended, until the app takes it.
    helm_end: Option<HelmEnd>,
    /// The pod whose Delete confirmation closed last, and whether it went through, until the app
    /// takes it (the Pods list's Delete selected asks for the next pod then).
    delete_end: Option<(ObjectRef, bool)>,
    /// The operator confirmation (Waves 10 and 11), when one is open.
    ops: Option<ops::OpsDialog>,
    /// How the last operator dialog ended, until the app takes it.
    ops_end: Option<OpsEnd>,
    debug_added: Option<(ObjectRef, String)>,
    /// The bulk Argo CD sync confirmation (Wave 15), when one is open. It ends in `ops_end`.
    bulk: Option<ops_bulk::BulkDialog>,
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
            || self.reveals.is_open()
            || self.apply.is_some()
            || self.node_shell.is_some()
            || self.helm.is_some()
            || self.ops.is_some()
            || self.bulk.is_some()
    }

    /// The open dialog, if any.
    pub fn dialog(&self) -> Option<&ConfirmDialog> {
        self.dialog.as_ref()
    }

    /// The pod whose Delete confirmation closed since the last call, and whether the backend
    /// accepted the deletion.
    pub fn take_delete_end(&mut self) -> Option<(ObjectRef, bool)> {
        self.delete_end.take()
    }

    /// The toast's words while it is showing.
    pub fn toast_text(&self) -> Option<&str> {
        self.toast.as_ref().map(|t| t.text.as_str())
    }

    /// Opens the confirmation for `action` on `target`: the one entry for every action (Delete
    /// pod, Scale, Restart, and Cordon, Uncordon and Drain on a node). Nothing changes on the
    /// cluster; the dialog prepares a plan with the server's dry run, shows it, and only the
    /// user's confirmation reaches the gate (rule A4). Returns false, and does nothing, while
    /// another dialog is open.
    ///
    /// For `ScaleDeployment { replicas }` the `replicas` is not what to scale to but the count
    /// the deployment has now (the row's `desired`): the dialog opens on a replicas field holding
    /// it, says "Currently N", and prepares the number the user enters when they press Next.
    pub fn request(&mut self, api: &Api, action: Action, target: ObjectRef) -> bool {
        if self.is_open() {
            return false;
        }
        let chip = self.chip_of(&target);
        self.dialog = Some(ConfirmDialog::open(api, action, target, chip));
        true
    }

    fn chip_of(&self, target: &ObjectRef) -> ContextChip {
        self.chips
            .get(&target.context)
            .cloned()
            .unwrap_or_else(|| ContextChip {
                name: target.context.as_str().to_owned(),
                color: Color32::GRAY,
            })
    }

    /// Opens the reveal confirmation for one `key` of the secret `target` (rule A4: destructive
    /// style, typed name on a protected context). Nothing is read until the user confirms.
    /// Returns false, and does nothing, while another dialog is open.
    pub fn request_reveal(&mut self, api: &Api, target: ObjectRef, key: String) -> bool {
        if self.is_open() {
            return false;
        }
        let chip = self.chip_of(&target);
        self.reveals.request(api, target, key, chip)
    }

    /// Opens the apply confirmation for `plan`, made by `Api::prepare_apply` (rules A4, A5): the
    /// target, the effect line, the dry run and the typed name where due. Nothing is sent until
    /// the user confirms. While another dialog is open nothing happens and the plan is given
    /// back.
    pub fn request_apply(&mut self, plan: ApplyPlan) -> Option<ApplyPlan> {
        if self.is_open() {
            return Some(plan);
        }
        let chip = self.chip_of(plan.target());
        self.apply = Some(apply::ApplyDialog::open(plan, chip));
        None
    }

    /// How the apply dialog ended, once: applied, a conflict, or closed (with the plan back when
    /// it was never confirmed). `None` while it is open or when none ended.
    pub fn take_apply_end(&mut self) -> Option<ApplyEnd> {
        self.apply_end.take()
    }

    /// Whether an apply confirmation is open (the Edit YAML screen waits for it).
    pub fn apply_open(&self) -> bool {
        self.apply.is_some()
    }

    /// Opens the node-shell confirmation for `node` of the context it names (rules A4, A5). The
    /// dialog asks the engine for a plan and its dry run; nothing is created until the user
    /// confirms. `size` is the terminal's size. Returns false while another dialog is open.
    pub fn request_node_shell(&mut self, api: &Api, node: ObjectRef, size: TermSize) -> bool {
        if self.is_open() {
            return false;
        }
        let chip = self.chip_of(&node);
        self.node_shell = Some(node_shell::NodeShellDialog::open(api, chip, node, size));
        true
    }

    /// How the node-shell dialog ended, once: the open session, or closed.
    pub fn take_node_shell_end(&mut self) -> Option<NodeShellEnd> {
        self.node_shell_end.take()
    }

    /// Opens the Helm confirmation for `release` (rule A4: destructive style, the typed release
    /// name on a protected context). Nothing runs until the user confirms. Returns false, and
    /// does nothing, while another dialog is open.
    pub fn request_helm(
        &mut self,
        api: &Api,
        release: ReleaseRef,
        kind: HelmKind,
        scope: NamespaceScope,
    ) -> bool {
        if self.is_open() {
            return false;
        }
        let chip = self
            .chips
            .get(&release.context)
            .cloned()
            .unwrap_or_else(|| ContextChip {
                name: release.context.as_str().to_owned(),
                color: Color32::GRAY,
            });
        self.helm = Some(helm::HelmDialog::open(api, release, kind, chip, scope));
        true
    }

    /// How the Helm dialog ended, once: values to hold, a run's outcome, or closed.
    pub fn take_helm_end(&mut self) -> Option<HelmEnd> {
        self.helm_end.take()
    }

    /// Hide: drops the revealed value now (it is zeroed as it is dropped).
    pub fn hide_reveal(&mut self) {
        self.reveals.hide();
    }

    /// Drops every reveal: the dialog, the value and the "hidden again" marker. A lock must call
    /// this (the app has no lock yet); a context or namespace switch does.
    pub fn wipe_reveals(&mut self) {
        self.reveals.wipe();
    }

    /// The start-of-frame check (rule D7): a value lives only while Secrets is the shown screen,
    /// its context is the open one and its 60 seconds have not run out.
    pub fn observe_reveals(
        &mut self,
        current: Option<&ContextId>,
        on_secrets: bool,
        now: SystemTime,
    ) {
        self.reveals.observe(current, on_secrets, now);
    }

    /// What the Secrets screen may know about a reveal this frame.
    pub fn reveal_view(&self, now: SystemTime) -> RevealView<'_> {
        self.reveals.view(now)
    }

    /// The context or namespace is being switched away from `context`: every pending
    /// confirmation for it is cancelled in the gate and an open dialog closes (rule A5). A
    /// dialog whose confirmed request is already on its way stays until the backend answers, so
    /// its outcome is reported; it names its own context.
    pub fn switched_from(&mut self, api: &Api, context: &ContextId) {
        api.cancel_pending(context);
        // A value read for the old context or scope is never shown for the new one.
        self.reveals.wipe();
        if self.dialog.as_ref().is_some_and(|d| !d.is_in_flight()) {
            self.dialog = None;
        }
        if self.apply.as_ref().is_some_and(|d| !d.is_in_flight()) {
            self.apply = None;
        }
        if self.node_shell.as_ref().is_some_and(|d| !d.is_in_flight()) {
            self.node_shell = None;
        }
        if self.helm.as_ref().is_some_and(|d| !d.is_in_flight()) {
            self.helm = None;
        }
        if self.ops.as_ref().is_some_and(|d| !d.is_in_flight()) {
            self.ops = None;
        }
        if self.bulk.as_ref().is_some_and(|d| !d.is_in_flight()) {
            self.bulk = None;
        }
    }

    /// Draws the dialog and the toast, and turns a finished action into the toast.
    pub fn show(&mut self, ctx: &Context, theme: &Theme, api: &Api, now: SystemTime) {
        if let Some(dialog) = &mut self.dialog
            && let Some(closed) = dialog.show(ctx, theme, api)
        {
            if dialog.action() == Action::DeletePod {
                self.delete_end = Some((
                    dialog.target().clone(),
                    matches!(closed, Closed::Done { .. }),
                ));
            }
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
        self.show_reveal(ctx, theme, api, now);
        self.show_apply(ctx, theme, api, now);
        self.show_node_shell(ctx, theme, api);
        self.show_helm(ctx, theme, api);
        self.show_ops(ctx, theme, api, now);
        self.show_bulk(ctx, theme, api, now);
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

impl fmt::Debug for Confirmations {
    /// What is open and what the toast says: never a revealed value (rule D7).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Confirmations")
            .field("dialog_open", &self.dialog.is_some())
            .field("toast", &self.toast_text())
            .field("reveals", &self.reveals)
            .field("apply_open", &self.apply.is_some())
            .field("helm_open", &self.helm.is_some())
            .field("ops_open", &self.ops.is_some())
            .field("bulk", &self.bulk)
            .finish_non_exhaustive()
    }
}

impl Confirmations {
    /// Polls and draws the node-shell dialog; a session that opened, or a close, ends it.
    fn show_node_shell(&mut self, ctx: &Context, theme: &Theme, api: &Api) {
        let Some(mut dialog) = self.node_shell.take() else {
            return;
        };
        if let Some(session) = dialog.poll() {
            self.node_shell_end = Some(NodeShellEnd::Opened(session));
            return;
        }
        // A ticket may answer at any moment: look again soon.
        ctx.request_repaint_after(Duration::from_millis(100));
        let reaction = node_shell_view::draw(&mut dialog, ctx, theme);
        match reaction.pressed {
            Some(Press::Confirm) => dialog.confirm(api),
            Some(Press::Cancel) if !dialog.is_in_flight() => {
                self.node_shell_end = Some(NodeShellEnd::Dismissed);
                return;
            }
            Some(Press::Cancel | Press::Next) | None => {}
        }
        self.node_shell = Some(dialog);
    }

    /// Polls and draws the apply dialog. A conflict, a done and a close end it, and the Edit YAML
    /// screen takes how it ended.
    fn show_apply(&mut self, ctx: &Context, theme: &Theme, api: &Api, now: SystemTime) {
        let Some(mut dialog) = self.apply.take() else {
            return;
        };
        let end = dialog.poll();
        if end.is_none() {
            // A ticket may answer at any moment: look again soon.
            ctx.request_repaint_after(Duration::from_millis(100));
            let reaction = apply_view::draw(&mut dialog, ctx, theme);
            match reaction.pressed {
                Some(Press::Confirm) => dialog.confirm(api),
                Some(Press::Cancel) if !dialog.is_in_flight() => {
                    self.apply_end = Some(dialog.into_dismissed());
                    return;
                }
                Some(Press::Cancel | Press::Next) | None => {}
            }
        }
        match end {
            Some(ApplyEnd::Applied { summary }) => {
                self.toast = Some(Toast {
                    text: summary.clone(),
                    until: now + TOAST_FOR,
                });
                self.apply_end = Some(ApplyEnd::Applied { summary });
            }
            Some(other) => self.apply_end = Some(other),
            None => self.apply = Some(dialog),
        }
    }

    /// Polls and draws the Helm dialog; an answer that closes it goes to the app.
    fn show_helm(&mut self, ctx: &Context, theme: &Theme, api: &Api) {
        let Some(dialog) = &mut self.helm else {
            return;
        };
        if let Some(end) = dialog.poll() {
            self.helm = None;
            self.helm_end = Some(end);
            return;
        }
        // A ticket may answer at any moment: look again soon.
        ctx.request_repaint_after(Duration::from_millis(100));
        let reaction = helm_view::draw(dialog, ctx, theme);
        match reaction.pressed {
            Some(Press::Confirm) => dialog.confirm(api),
            Some(Press::Cancel) if !dialog.is_in_flight() => {
                self.helm = None;
                self.helm_end = Some(HelmEnd::Dismissed);
            }
            Some(Press::Cancel | Press::Next) | None => {}
        }
    }

    /// Polls and draws the reveal dialog, and wakes the frame when the countdown next changes.
    fn show_reveal(&mut self, ctx: &Context, theme: &Theme, api: &Api, now: SystemTime) {
        self.reveals.poll();
        if let Some(dialog) = &mut self.reveals.dialog {
            // A ticket may answer at any moment: look again soon.
            ctx.request_repaint_after(Duration::from_millis(100));
            let reaction = reveal_view::draw(dialog, ctx, theme);
            match reaction.pressed {
                Some(Press::Confirm) => dialog.confirm(api),
                Some(Press::Cancel) if !dialog.is_in_flight() => self.reveals.dialog = None,
                Some(Press::Cancel | Press::Next) | None => {}
            }
        }
        if let Some(wait) = self.reveals.next_tick(now) {
            ctx.request_repaint_after(wait);
        }
    }
}

/// What kind of object a dialog's words call it, lower case ("pod").
fn kind_word(kind: ResourceKind) -> String {
    kind.as_str().to_lowercase()
}
