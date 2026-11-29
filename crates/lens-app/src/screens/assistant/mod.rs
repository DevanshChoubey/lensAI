//! The assistant panel (the mock's assistant drawer, Wave 7). Step 0 builds the placeholder: the
//! header, the setup notice or the contract, the conversation as plain rows and the composer. The
//! cards (reading steps, source chips, banners, the proposal card) are task E7's.
//!
//! The panel draws and reports ([`PanelEvent`]); the app sends. Opening the panel contacts no
//! model: only Send and Ask why do (rule D6). An answer is whatever `lens-api` gave, drawn as
//! it came (rule C5): the panel counts nothing and derives no freshness.

mod notice;

pub(crate) use notice::{NoticeTone, notice};

use crate::shell::ContextView;
use crate::theme::{self, Theme};
use egui::{Button, Frame, Margin, RichText, ScrollArea, TextEdit, Ui};
use lens_api::{TurnPoll, TurnTicket};
use lens_core::{
    Answer, AnswerBlock, AssistantError, AssistantStatus, ContextId, ConversationId, Proposal,
    ReadState, ReadStep,
};

/// Width of the panel (the mock's drawer is 400 px).
pub(crate) const WIDTH: f32 = 400.0;

/// One row of the conversation.
#[derive(Debug)]
enum Entry {
    /// What the user sent (for Ask why, the question the engine wrote).
    Me(String),
    /// What the assistant answered, and what it proposed.
    Answer(Answer, Vec<Proposal>),
    /// Why a turn ended without an answer.
    Failed(AssistantError),
}

/// What the user asked of the panel. The app acts on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PanelEvent {
    /// The close button.
    Close,
    /// "Open Settings" in the setup notice.
    OpenSettings,
    /// Send this text (the user pressed Send).
    Send(String),
    /// Stop the running turn.
    Stop,
}

/// The conversation on screen, in memory only (decision O6).
#[derive(Default)]
pub(crate) struct AssistantState {
    input: String,
    entries: Vec<Entry>,
    conversation: Option<(ConversationId, ContextId)>,
    turn: Option<TurnTicket>,
    steps: Vec<ReadStep>,
}

impl std::fmt::Debug for AssistantState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AssistantState")
            .field("entries", &self.entries.len())
            .field("running", &self.turn.is_some())
            .finish_non_exhaustive()
    }
}

impl AssistantState {
    /// Whether a turn is running.
    pub(crate) fn running(&self) -> bool {
        self.turn.is_some()
    }

    /// The conversation to continue on `context`, if there is one there. A conversation stays on
    /// the context it started on (the mock: "Sending here starts a new one").
    pub(crate) fn conversation_on(&self, context: &ContextId) -> Option<ConversationId> {
        self.conversation
            .as_ref()
            .and_then(|(id, on)| (on == context).then_some(*id))
    }

    /// Starts showing a turn the app sent.
    pub(crate) fn begin(&mut self, shown: String, context: &ContextId, ticket: TurnTicket) {
        self.entries.push(Entry::Me(shown));
        self.conversation = Some((ticket.conversation(), context.clone()));
        self.steps.clear();
        self.turn = Some(ticket);
    }

    /// Stops the running turn; the answer arrives as a failure `Cancelled`.
    pub(crate) fn stop(&mut self) {
        if let Some(turn) = &self.turn {
            turn.cancel();
        }
    }

    /// Takes what the running turn has produced since the last frame. `true` while it still runs.
    pub(crate) fn poll(&mut self) -> bool {
        let Some(turn) = self.turn.as_mut() else {
            return false;
        };
        match turn.poll() {
            TurnPoll::Reading(steps) => {
                self.steps = steps;
                return true;
            }
            TurnPoll::Done(answer, proposals) => {
                self.entries.push(Entry::Answer(answer, proposals));
            }
            TurnPoll::Failed(error) => self.entries.push(Entry::Failed(error)),
            TurnPoll::Taken => {}
        }
        self.turn = None;
        self.steps.clear();
        false
    }

    /// Forgets the conversation (the lock drops what is on screen).
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }
}

/// What the panel needs from the app each frame.
pub(crate) struct PanelView<'a> {
    /// The active theme.
    pub theme: &'a Theme,
    /// What setting the assistant up still needs, from `Api::assistant_status`.
    pub status: &'a AssistantStatus,
    /// The open context, for the header chip.
    pub context: Option<&'a ContextView>,
}

/// Draws the panel into `ui` (already inside its side panel).
pub(crate) fn show(
    ui: &mut Ui,
    state: &mut AssistantState,
    view: &PanelView<'_>,
) -> Vec<PanelEvent> {
    let mut events = Vec::new();
    header(ui, view, &mut events);
    ui.add_space(8.0);
    match view.status {
        AssistantStatus::NotConfigured { missing } => {
            let words: Vec<&str> = missing.iter().map(|m| m.label()).collect();
            notice(
                ui,
                view.theme,
                NoticeTone::Warn,
                "Set up the assistant",
                &format!("Still needed: {}.", words.join(", ")),
                |ui| {
                    if ui.button("Open Settings").clicked() {
                        events.push(PanelEvent::OpenSettings);
                    }
                },
            );
        }
        AssistantStatus::Ready {
            provider, model, ..
        } => {
            contract(ui, view.theme, &provider.host, model);
            conversation(ui, state, view);
            composer(ui, state, &mut events);
        }
    }
    events
}

fn header(ui: &mut Ui, view: &PanelView<'_>, events: &mut Vec<PanelEvent>) {
    let p = &view.theme.palette;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!("{}  Assistant", theme::icons::SPARKLE))
                .font(theme::semibold_font(15.0))
                .color(p.ink),
        );
        if let Some(context) = view.context {
            ui.label(RichText::new(&context.name).color(context.color));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui
                .add(Button::new(RichText::new(theme::icons::X).size(14.0)).frame(false))
                .on_hover_text("Close (Ctrl+I)")
                .clicked()
            {
                events.push(PanelEvent::Close);
            }
        });
    });
}

/// The mock's `.contract` line: what the assistant is and where a question goes.
fn contract(ui: &mut Ui, theme: &Theme, host: &str, model: &str) {
    let p = &theme.palette;
    ui.label(
        RichText::new(
            "The assistant reads what this app can read and cites each source with how fresh it \
             was. It never changes the cluster: a change it suggests is a proposal, and you \
             confirm it in the same dialog as your own clicks. Nothing goes to the model until \
             you press Send or Ask why.",
        )
        .color(p.ink_2),
    );
    ui.label(RichText::new(format!("Sends to {host}, model {model}.")).color(p.ink_3));
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn conversation(ui: &mut Ui, state: &AssistantState, view: &PanelView<'_>) {
    let p = &view.theme.palette;
    ScrollArea::vertical()
        .id_salt("assistant-conversation")
        .stick_to_bottom(true)
        .max_height(ui.available_height() - 150.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            for entry in &state.entries {
                entry_row(ui, view.theme, entry);
            }
            for step in &state.steps {
                let word = match &step.state {
                    ReadState::Running => "Reading".to_owned(),
                    ReadState::Done(_) => "Read".to_owned(),
                    ReadState::Failed { reason } => format!("Could not read ({reason})"),
                };
                ui.label(RichText::new(format!("{word}: {}", step.what)).color(p.ink_3));
            }
        });
}

fn entry_row(ui: &mut Ui, theme: &Theme, entry: &Entry) {
    let p = &theme.palette;
    match entry {
        Entry::Me(text) => {
            ui.label(
                RichText::new("You")
                    .font(theme::semibold_font(12.0))
                    .color(p.ink_3),
            );
            ui.label(RichText::new(text).color(p.ink));
        }
        Entry::Answer(answer, proposals) => {
            ui.label(
                RichText::new("Assistant")
                    .font(theme::semibold_font(12.0))
                    .color(p.ink_3),
            );
            for block in &answer.blocks {
                let text = match block {
                    AnswerBlock::Claim { text, .. }
                    | AnswerBlock::Unsourced { text }
                    | AnswerBlock::NotEstablished { text } => text,
                };
                ui.label(RichText::new(text).color(p.ink));
            }
            for proposal in proposals {
                ui.label(RichText::new(format!("Proposal: {}", proposal.title)).color(p.accent));
            }
        }
        Entry::Failed(error) => {
            notice(
                ui,
                theme,
                NoticeTone::Bad,
                "No answer",
                &error.to_string(),
                |_| {},
            );
        }
    }
    ui.add_space(8.0);
}

fn composer(ui: &mut Ui, state: &mut AssistantState, events: &mut Vec<PanelEvent>) {
    ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
        let running = state.running();
        ui.horizontal(|ui| {
            if running {
                if ui.button("Stop").clicked() {
                    events.push(PanelEvent::Stop);
                }
            } else {
                let can = !state.input.trim().is_empty();
                if ui.add_enabled(can, Button::new("Send")).clicked() {
                    events.push(PanelEvent::Send(std::mem::take(&mut state.input)));
                }
            }
        });
        Frame::new().inner_margin(Margin::ZERO).show(ui, |ui| {
            ui.add(
                TextEdit::multiline(&mut state.input)
                    .id_salt("assistant-input")
                    .hint_text("Ask about this context")
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
        });
    });
}
