//! The secret reveal's dialog and the one place that holds a revealed value (rules A4, A5, D7).
//!
//! A reveal is not an `Action`, so it has its own small state machine beside the confirmation
//! dialog: `Preparing` (`Api::prepare_reveal`: the permission check and the resource version) ->
//! `Ready` -> `Confirming` (`Api::reveal`) -> a [`Revealed`] value, or a refusal, a conflict or a
//! failure that stays on screen until the user closes it.
//!
//! [`Reveals`] is what the app owns. It is deliberately not `Clone`, and no screen's state, request
//! or `Debug` holds a value: the screen is handed a [`RevealView`] for the frame and nothing else.
//! The value is dropped (and so zeroed) on Hide, on expiry, on a context or namespace switch,
//! when Secrets is no longer the shown screen, and on [`Reveals::wipe`], which is also what a lock
//! must call (there is no lock in the app yet).

use super::ContextChip;
use kubecortex_api::{Api, Confirmation, RevealPlan, Revealed, Ticket, TicketPoll};
use kubecortex_core::{ContextId, ObjectRef, QueryError, QueryErrorKind, SecretValue};
use std::fmt;
use std::time::{Duration, SystemTime};

/// Why a reveal did not give a value, in the words the dialog needs. Exhaustive over
/// [`QueryErrorKind`] (rule A3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Failure {
    /// The secret changed since the plan was made (rule A5). Never retried.
    Conflict(String),
    /// The gate refused before anything was read.
    Refused(String),
    /// The read failed: what failed and why.
    Failed(String),
    /// The answer never came, so nothing is known to have been read.
    Lost,
}

impl Failure {
    pub(super) fn of(error: &QueryError) -> Self {
        let message = error.message.clone();
        match error.kind {
            QueryErrorKind::Conflict => Self::Conflict(message),
            QueryErrorKind::Refused => Self::Refused(message),
            QueryErrorKind::Forbidden
            | QueryErrorKind::NotServed
            | QueryErrorKind::ConnectionFailed
            | QueryErrorKind::AuthExpired
            | QueryErrorKind::BadKubeconfig
            | QueryErrorKind::Unsupported
            | QueryErrorKind::Other => Self::Failed(format!("{}: {message}", error.kind)),
        }
    }
}

/// What the dialog shows about a plan, copied out of it when it is ready: the plan itself is
/// consumed by `Api::reveal`.
#[derive(Debug, Clone)]
pub(super) struct Facts {
    pub(super) permission_line: String,
    pub(super) allowed: bool,
    pub(super) needs_typed_name: bool,
    pub(super) resource_version: String,
}

/// Where the dialog is.
pub(super) enum Stage {
    /// Reading the secret's metadata and asking whether `get secrets` is allowed.
    Preparing(Ticket<Result<RevealPlan, QueryError>>),
    /// The plan is shown and waits for the user.
    Ready,
    /// Preparing failed: nothing was read.
    Unavailable(Failure),
    /// The user confirmed; the gate and the backend are working.
    Confirming(Ticket<Result<Revealed, QueryError>>),
    /// The reveal ended without a value.
    Failed(Failure),
}

/// One reveal confirmation: the target, the key, the plan and what the user typed.
pub(super) struct RevealDialog {
    pub(super) target: ObjectRef,
    pub(super) key: String,
    pub(super) chip: ContextChip,
    pub(super) stage: Stage,
    plan: Option<RevealPlan>,
    pub(super) facts: Option<Facts>,
    pub(super) typed: String,
    /// Whether the typed-name field or the button that should have focus has been given it.
    pub(super) focused: bool,
}

impl RevealDialog {
    fn open(api: &Api, target: ObjectRef, key: String, chip: ContextChip) -> Self {
        let ticket = api.prepare_reveal(target.clone(), key.clone());
        Self {
            target,
            key,
            chip,
            stage: Stage::Preparing(ticket),
            plan: None,
            facts: None,
            typed: String::new(),
            focused: false,
        }
    }

    /// Whether the confirm button is enabled. The gate in `Api::reveal` decides for real.
    pub(super) fn can_confirm(&self) -> bool {
        let Some(facts) = &self.facts else {
            return false;
        };
        matches!(self.stage, Stage::Ready)
            && facts.allowed
            && (!facts.needs_typed_name || self.typed.trim() == self.target.name)
    }

    /// True while a confirmed reveal is on its way: the user can no longer cancel it here.
    pub(super) fn is_in_flight(&self) -> bool {
        matches!(self.stage, Stage::Confirming(_))
    }

    /// Moves a ticket that has answered to its next stage. A value that arrives is returned.
    pub(super) fn poll(&mut self) -> Option<Revealed> {
        let next = match &mut self.stage {
            Stage::Preparing(ticket) => match ticket.poll() {
                TicketPoll::Pending => None,
                TicketPoll::Ready(Ok(plan)) => {
                    self.facts = Some(Facts {
                        permission_line: plan.permission_line(),
                        allowed: plan.permission_allowed(),
                        needs_typed_name: plan.needs_typed_name(),
                        resource_version: plan.resource_version().to_owned(),
                    });
                    self.plan = Some(plan);
                    Some(Stage::Ready)
                }
                TicketPoll::Ready(Err(error)) => Some(Stage::Unavailable(Failure::of(&error))),
                TicketPoll::Lost => Some(Stage::Unavailable(Failure::Lost)),
            },
            Stage::Confirming(ticket) => match ticket.poll() {
                TicketPoll::Pending => None,
                TicketPoll::Ready(Ok(revealed)) => return Some(revealed),
                TicketPoll::Ready(Err(error)) => Some(Stage::Failed(Failure::of(&error))),
                TicketPoll::Lost => Some(Stage::Failed(Failure::Lost)),
            },
            Stage::Ready | Stage::Unavailable(_) | Stage::Failed(_) => None,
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
        self.stage = Stage::Confirming(api.reveal(plan, confirmation));
        self.focused = false;
    }
}

/// The value on screen: whose it is and when it must go.
struct Shown {
    target: ObjectRef,
    revealed: Revealed,
}

/// What a screen may know about a reveal this frame.
#[derive(Clone, Copy, Default)]
pub struct RevealView<'a> {
    /// The key whose value is on screen, if any.
    pub shown: Option<ShownView<'a>>,
    /// The key that was shown and is hidden again (expired or hidden), for "Hidden again".
    pub gone: Option<(&'a ObjectRef, &'a str)>,
    /// A reveal dialog is open: every Reveal button waits for it.
    pub busy: bool,
}

/// A value on screen, for drawing only.
#[derive(Clone, Copy)]
pub struct ShownView<'a> {
    /// The secret.
    pub target: &'a ObjectRef,
    /// The key.
    pub key: &'a str,
    /// The value. Draw it; never copy it (rule D7).
    pub value: &'a SecretValue,
    /// How long it stays, rounded up to whole seconds as the mock does.
    pub left: Duration,
}

impl ShownView<'_> {
    /// Whole seconds left, rounded up ("hidden in 60 s" at the start).
    pub fn seconds_left(&self) -> u64 {
        self.left.as_secs() + u64::from(self.left.subsec_nanos() > 0)
    }
}

/// The dialog, the value on screen and the "hidden again" marker. Not `Clone`.
#[derive(Default)]
pub(super) struct Reveals {
    pub(super) dialog: Option<RevealDialog>,
    shown: Option<Shown>,
    gone: Option<(ObjectRef, String)>,
}

impl fmt::Debug for Reveals {
    /// Names and times only: the value is behind `Revealed`'s own `Debug`, which hides it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reveals")
            .field("dialog_open", &self.dialog.is_some())
            .field("shown", &self.shown.as_ref().map(|s| &s.revealed))
            .field("gone", &self.gone)
            .finish()
    }
}

impl Reveals {
    /// Whether a dialog is open.
    pub(super) fn is_open(&self) -> bool {
        self.dialog.is_some()
    }

    /// Opens the dialog for `key` of `target`. `false` when one is already open.
    pub(super) fn request(
        &mut self,
        api: &Api,
        target: ObjectRef,
        key: String,
        chip: ContextChip,
    ) -> bool {
        if self.dialog.is_some() {
            return false;
        }
        self.dialog = Some(RevealDialog::open(api, target, key, chip));
        true
    }

    /// Hide: drops the value now and remembers which key it was.
    pub(super) fn hide(&mut self) {
        if let Some(shown) = self.shown.take() {
            self.gone = Some((shown.target, shown.revealed.key().to_owned()));
        }
    }

    /// Drops the dialog, the value and the marker. What a context or namespace switch, leaving the
    /// screen and a lock all do. Dropping the value zeroes it.
    pub(super) fn wipe(&mut self) {
        self.dialog = None;
        self.shown = None;
        self.gone = None;
    }

    /// The invariant, checked at the start of every frame: a value lives only while Secrets is
    /// the shown screen, the context it was read from is the open one, and its time has not come.
    pub(super) fn observe(
        &mut self,
        current: Option<&ContextId>,
        on_secrets: bool,
        now: SystemTime,
    ) {
        let here = |target: &ObjectRef| on_secrets && current == Some(&target.context);
        if self.dialog.as_ref().is_some_and(|d| !here(&d.target)) {
            self.dialog = None;
        }
        if self.gone.as_ref().is_some_and(|(t, _)| !here(t)) {
            self.gone = None;
        }
        if let Some(shown) = &self.shown {
            if !here(&shown.target) {
                self.shown = None;
            } else if shown.revealed.expires_at() <= now {
                self.hide();
            }
        }
    }

    /// What the screen may see this frame. A value past its time is never offered, even before
    /// [`Reveals::observe`] has dropped it.
    pub(super) fn view(&self, now: SystemTime) -> RevealView<'_> {
        let live = self.shown.as_ref().and_then(|shown| {
            let left = shown.revealed.expires_at().duration_since(now).ok()?;
            (!left.is_zero()).then_some(ShownView {
                target: &shown.target,
                key: shown.revealed.key(),
                value: shown.revealed.value(),
                left,
            })
        });
        let expired = self
            .shown
            .as_ref()
            .filter(|_| live.is_none())
            .map(|shown| (&shown.target, shown.revealed.key()));
        RevealView {
            gone: expired.or(self.gone.as_ref().map(|(t, k)| (t, k.as_str()))),
            shown: live,
            busy: self.dialog.is_some(),
        }
    }

    /// Polls the dialog. A value that arrived is stored (one key at a time, so the previous one
    /// is dropped) and the dialog closes.
    pub(super) fn poll(&mut self) {
        let Some(dialog) = self.dialog.as_mut() else {
            return;
        };
        if let Some(revealed) = dialog.poll() {
            let target = dialog.target.clone();
            self.gone = None;
            self.shown = Some(Shown { target, revealed });
            self.dialog = None;
        }
    }

    /// When the countdown on screen next changes, for a repaint at that moment.
    pub(super) fn next_tick(&self, now: SystemTime) -> Option<Duration> {
        let left = self
            .shown
            .as_ref()?
            .revealed
            .expires_at()
            .duration_since(now)
            .ok()?;
        let into_second = Duration::from_nanos(u64::from(left.subsec_nanos()));
        Some(if into_second.is_zero() {
            Duration::from_secs(1)
        } else {
            into_second
        })
    }
}
