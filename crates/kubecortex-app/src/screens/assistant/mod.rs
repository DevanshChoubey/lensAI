//! The assistant panel (the mock's assistant drawer, Wave 7): conversations, the thread with
//! reading steps, answers with source chips and banners, the proposal card, the setup notice,
//! provider errors, and the composer.
//!
//! The panel draws and reports ([`PanelEvent`]); the app sends. Opening the panel contacts no
//! model: only Send, Send again and Ask why do (rule D6). An answer is whatever `kubecortex-api` gave,
//! drawn as it came (rule C5): the panel computes no freshness, banner or tone. A proposal never
//! runs from here: "Review and confirm" asks the engine for the plan and the normal dialog opens
//! (rules A4, A10).

mod answer;
mod composer;
mod frame;
mod notice;
mod preview;
mod proposal;
mod rich;
mod state;
mod thread;
mod words;

#[cfg(test)]
mod tests;

pub(crate) use notice::{NoticeTone, notice};
pub use preview::{PreviewState, preview};
pub(crate) use state::{AssistantState, Opened};

use crate::shell::ClockZone;
use crate::theme::Theme;
use egui::Ui;
use kubecortex_core::{AssistantStatus, ContextId, Proposal, ProposalId, SourceKind, SourceTarget};

/// Width of the panel (the mock's drawer is 390 px; the app's right panel adds its margins).
pub(crate) const WIDTH: f32 = 390.0;

/// The key the panel's width and expansion are kept under ([`super::panel_size`]).
pub(crate) const PANEL_KEY: &str = "assistant";

/// What the user asked of the panel. The app acts on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum PanelEvent {
    /// The close button.
    Close,
    /// "Open Settings" in the setup notice, "Open assistant settings" under an error.
    OpenSettings,
    /// Send this text (the user pressed Send).
    Send(String),
    /// Send the last question again ("Send again", "Ask again", "Read again").
    Resend,
    /// Stop the running turn.
    Stop,
    /// "Review and confirm": ask the engine to prepare this proposal for the dialog.
    Review(Proposal),
    /// "Dismiss": hide the card. Nothing ran.
    Dismiss(ProposalId),
    /// "Switch to <context> to review".
    SwitchContext(ContextId),
    /// A source chip, "Open the Secret" or "Open Helm diff": show this in the app.
    OpenSource(SourceKind, SourceTarget),
}

/// What the panel needs from the app each frame.
pub(crate) struct PanelView<'a> {
    /// The active theme.
    pub theme: &'a Theme,
    /// What setting the assistant up still needs, from `Api::assistant_status`.
    pub status: &'a AssistantStatus,
    /// The open context, for the composer and the proposal card.
    pub context: Option<OpenContext<'a>>,
    /// The zone times are shown in.
    pub zone: ClockZone,
}

/// The context open in the app: its id, and its name as the user reads it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OpenContext<'a> {
    /// The id.
    pub id: &'a ContextId,
    /// The name.
    pub name: &'a str,
}

/// What every part of the panel draws with this frame.
pub(super) struct Ctx<'a> {
    pub(super) theme: &'a Theme,
    pub(super) zone: ClockZone,
    /// The provider's host (empty while no model is set up).
    pub(super) host: &'a str,
    /// The open context.
    pub(super) current: Option<&'a ContextId>,
}

/// Draws the panel into `ui` (already inside its side panel).
pub(crate) fn show(
    ui: &mut Ui,
    state: &mut AssistantState,
    view: &PanelView<'_>,
) -> Vec<PanelEvent> {
    let mut events = Vec::new();
    let host = match view.status {
        AssistantStatus::Ready { provider, .. } => provider.host.as_str(),
        AssistantStatus::NotConfigured { .. } => "",
    };
    let cx = Ctx {
        theme: view.theme,
        zone: view.zone,
        host,
        current: view.context.map(|c| c.id),
    };
    frame::header(ui, &cx, view.status, state, &mut events);
    ui.add_space(8.0);
    let name = view.context.map_or("this context", |c| c.name);
    let mode = match view.status {
        AssistantStatus::NotConfigured { .. } => composer::Mode::Off,
        AssistantStatus::Ready { .. } => composer::Mode::Ready {
            host: cx.host,
            on: name,
        },
    };
    egui::Panel::bottom("assistant-composer")
        .frame(egui::Frame::new())
        .show_separator_line(true)
        .show(ui, |ui| composer::show(ui, &cx, state, &mode, &mut events));
    match view.status {
        AssistantStatus::NotConfigured { missing } => {
            frame::contract(ui, view.theme, host, true);
            frame::setup(ui, view.theme, missing, &mut events);
        }
        AssistantStatus::Ready { .. } => thread_area(ui, &cx, state, name, &mut events),
    }
    events
}

/// The contract and the selected conversation, or what to do when there is none.
fn thread_area(
    ui: &mut Ui,
    cx: &Ctx<'_>,
    state: &mut AssistantState,
    name: &str,
    events: &mut Vec<PanelEvent>,
) {
    let selected = state.selected;
    let full_contract = state.first_question();
    let empty =
        format!("Nothing yet. Ask about {name} below; nothing is sent until you press Send.");
    thread::show(
        ui,
        cx,
        selected.and_then(|i| state.conversations.get_mut(i)),
        &empty,
        full_contract,
        events,
    );
}

/// Carries out the events that only change what the panel shows: Dismiss. The app takes the rest.
pub(crate) fn apply_local(state: &mut AssistantState, events: &mut Vec<PanelEvent>) {
    events.retain(|event| match event {
        PanelEvent::Dismiss(id) => {
            if let Some(c) = state.current_mut() {
                c.dismissed.insert(*id);
                c.heights.rows.clear();
            }
            false
        }
        PanelEvent::Close
        | PanelEvent::OpenSettings
        | PanelEvent::Send(_)
        | PanelEvent::Resend
        | PanelEvent::Stop
        | PanelEvent::Review(_)
        | PanelEvent::SwitchContext(_)
        | PanelEvent::OpenSource(..) => true,
    });
}

/// The panel's own frame: `.drawer` and its padding (`.drawer-h`, `.drawer-b`: 16 px across, 14 px
/// down), on the sheet colour.
pub(crate) fn panel_frame(theme: &crate::theme::Theme) -> egui::Frame {
    egui::Frame::new()
        .fill(theme.palette.sheet)
        .inner_margin(egui::Margin::symmetric(16, 14))
}
