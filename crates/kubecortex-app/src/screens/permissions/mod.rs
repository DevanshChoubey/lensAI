//! The Permissions screen (`SCREENS.perms` in `design/mock/index.html`, Wave 40, area 2): who has
//! access (a subject's bindings, merged rules and broad-access flags, computed from the RBAC
//! objects) and My permissions (what the API server says about the signed-in user in one
//! namespace). Both are read once when the screen is opened and not watched; F5 reads again
//! ([`read_again`]). Every number and flag comes from `kubecortex-core` through the `Api` (rule
//! C5); this only lays it out.

mod me;
mod pane;
mod parts;
mod who;

use super::Feeds;
use super::side_pane::{self, Pane};
use crate::shell::ContentCtx;
use egui::{Align, Layout, RichText, Ui};
use kubecortex_api::{Ticket, TicketPoll};
use kubecortex_core::{
    ContextId, Identity, QueryResult, RbacObjects, RoleRef, RulesReview, Subject,
};
use std::collections::BTreeMap;

/// Which of the two views is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Mode {
    /// Who has access: a subject's bindings, rules and flags.
    #[default]
    Who,
    /// My permissions: the API server's answer for the signed-in user.
    Me,
}

/// What the side pane shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PaneKey {
    /// A binding: its kind, namespace and name.
    Binding(kubecortex_core::BindingKind, Option<String>, String),
    /// A role: the reference and the namespace of the binding it was reached from (a Role lives
    /// in the namespace of its `RoleBinding`).
    Role(RoleRef, Option<String>),
}

/// One read: its answer once it came, the request while it is out.
pub(super) struct Read<T> {
    pub(super) answer: Option<QueryResult<T>>,
    ticket: Option<Ticket<QueryResult<T>>>,
    /// The request ended without an answer.
    pub(super) lost: bool,
}

impl<T> Default for Read<T> {
    fn default() -> Self {
        Self {
            answer: None,
            ticket: None,
            lost: false,
        }
    }
}

impl<T> Read<T> {
    /// Whether the read was ever asked for: it is asked once, not again until the state is reset.
    fn asked(&self) -> bool {
        self.answer.is_some() || self.ticket.is_some() || self.lost
    }

    /// Takes the answer when it arrived.
    fn poll(&mut self) {
        if let Some(ticket) = &mut self.ticket {
            match ticket.poll() {
                TicketPoll::Pending => {}
                TicketPoll::Ready(answer) => {
                    self.answer = Some(answer);
                    self.ticket = None;
                }
                TicketPoll::Lost => {
                    self.ticket = None;
                    self.lost = true;
                }
            }
        }
    }

    /// Starts the read with `start` unless it was asked for already.
    fn ensure(&mut self, start: impl FnOnce() -> Ticket<QueryResult<T>>) {
        if !self.asked() {
            self.ticket = Some(start());
        }
    }

    fn pending(&self) -> bool {
        self.ticket.is_some()
    }
}

/// What the screen remembers between frames, until it is left (reads are per open).
#[derive(Default)]
pub(crate) struct State {
    context: Option<ContextId>,
    mode: Mode,
    subject: Option<Subject>,
    objects: Read<RbacObjects>,
    identity: Read<Identity>,
    /// One review per namespace asked, kept for the open.
    reviews: BTreeMap<String, Read<RulesReview>>,
    namespace: Option<String>,
    pane: Pane<PaneKey>,
    /// The line's Details are shown.
    details: bool,
    /// How many times F5 was pressed when this state last looked.
    again_seen: u64,
}

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("mode", &self.mode)
            .finish_non_exhaustive()
    }
}

/// A copy keeps what was read and drops the requests in flight (a ticket has one owner).
impl Clone for State {
    fn clone(&self) -> Self {
        Self::default()
    }
}

fn again_id() -> egui::Id {
    egui::Id::new("permissions-read-again")
}

/// F5 or a Refresh button: the open Permissions screen reads again.
pub(crate) fn read_again(ctx: &egui::Context) {
    ctx.data_mut(|d| *d.get_temp_mut_or_default::<u64>(again_id()) += 1);
}

impl State {
    /// Forgets what was read: the screen was left, the context changed or F5 was pressed. The
    /// subject, mode and namespace the user picked stay.
    fn reset_reads(&mut self) {
        self.objects = Read::default();
        self.identity = Read::default();
        self.reviews.clear();
        self.details = false;
    }

    /// The screen is not on show: the next open reads again.
    pub(crate) fn leave(&mut self) {
        if self.context.is_some() {
            *self = Self::default();
        }
    }

    /// Opens Who has access for `subject` (View permissions on a `ServiceAccount`'s pane).
    pub(crate) fn show_subject(&mut self, subject: Subject) {
        self.mode = Mode::Who;
        self.subject = Some(subject);
        self.pane.close();
    }

    fn poll(&mut self) {
        self.objects.poll();
        self.identity.poll();
        for read in self.reviews.values_mut() {
            read.poll();
        }
    }

    fn pending(&self) -> bool {
        self.objects.pending()
            || self.identity.pending()
            || self.reviews.values().any(Read::pending)
    }
}

const NOTE: &str = "Bindings and reviews are read once, not watched; F5 reads them again.";

/// Draws the Permissions body.
pub(crate) fn show(ui: &mut Ui, ctx: &mut ContentCtx<'_>, state: &mut State, feeds: &Feeds<'_>) {
    let Some(context) = ctx.view.current.cloned() else {
        return;
    };
    if state.context.as_ref() != Some(&context) {
        let (mode, subject) = (state.mode, state.subject.take());
        *state = State::default();
        state.context = Some(context.clone());
        state.mode = mode;
        state.subject = subject;
    }
    let again = ui
        .ctx()
        .data(|d| d.get_temp::<u64>(again_id()))
        .unwrap_or(0);
    if again != state.again_seen {
        state.again_seen = again;
        state.reset_reads();
    }
    state.poll();
    if state.pending() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }
    header(ui, ctx, state);
    ui.add_space(6.0);
    match state.mode {
        Mode::Who => who::show(ui, ctx, state, feeds, &context),
        Mode::Me => me::show(ui, ctx, state, feeds, &context),
    }
}

/// The note and the switch between the two views.
fn header(ui: &mut Ui, ctx: &ContentCtx<'_>, state: &mut State) {
    let p = ctx.theme.palette;
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (mode, label) in [(Mode::Me, "My permissions"), (Mode::Who, "Who has access")] {
            if ui.selectable_label(state.mode == mode, label).clicked() && state.mode != mode {
                state.mode = mode;
                state.pane.close();
            }
        }
    });
    ui.label(RichText::new(NOTE).color(p.ink_2));
}

/// The pane's side-by-side layout around `main`, when a pane is open.
fn with_pane(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &mut State,
    main: impl FnOnce(&mut Ui, &mut State),
    pane_body: impl FnOnce(&mut Ui, &PaneKey) -> Option<PaneKey>,
) {
    let Some(key) = state.pane.key().cloned() else {
        main(ui, state);
        return;
    };
    let split = side_pane::begin(ui, state.pane.mode());
    split.list_ui(ui, |ui| main(ui, state));
    let theme = ctx.theme;
    let mut next = None;
    let event = split.pane_ui(ui, &theme, ("Role", "Close details"), |ui| {
        next = pane_body(ui, &key);
    });
    if let Some(event) = event {
        state.pane.apply(event);
    }
    if let Some(key) = next {
        state.pane.select(key);
    }
    // Esc: an expanded pane goes back beside the list, an open one closes.
    if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
        state.pane.escape();
    }
}
