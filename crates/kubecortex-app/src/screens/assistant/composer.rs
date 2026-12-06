//! The composer (`.drawer-f`): the question field, its hint, and Send. Enter sends, Shift+Enter
//! starts a new line. Nothing is sent until the user does one of them (rule D6); while a turn
//! runs Send is off and Stop is in the thread.

use super::rich::{muted, primary};
use super::state::AssistantState;
use super::{Ctx, PanelEvent};
use egui::{Key, Modifiers, TextEdit, Ui};
use kubecortex_core::ContextId;

/// What the composer is for this frame.
pub(super) enum Mode<'a> {
    /// No model: the field is off.
    Off,
    /// Ready; `host` is where a question goes and `on` the open context's name.
    Ready { host: &'a str, on: &'a str },
}

/// Draws the composer, and pushes `Send` when the user presses it.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(super) fn show(
    ui: &mut Ui,
    cx: &Ctx<'_>,
    state: &mut AssistantState,
    mode: &Mode<'_>,
    events: &mut Vec<PanelEvent>,
) {
    let off = matches!(mode, Mode::Off);
    let busy = state.running();
    let hint = match mode {
        Mode::Off => "Set up a model to ask".to_owned(),
        Mode::Ready { on, .. } => format!("Ask about {on}"),
    };
    ui.add_space(12.0);
    let editor = ui.add_enabled(
        !off,
        TextEdit::multiline(&mut state.input)
            .id_salt("assistant-input")
            .hint_text(hint)
            .desired_rows(3)
            .desired_width(f32::INFINITY),
    );
    let entered =
        editor.has_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    // The newline Enter typed is not part of the question.
    if entered {
        while state.input.ends_with('\n') {
            state.input.pop();
        }
    }
    let can = !off && !busy && !state.input.trim().is_empty();
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let line = hint_line(cx.current, state.current().map(|c| &c.context), mode);
        ui.vertical(|ui| {
            ui.set_max_width((ui.available_width() - 70.0).max(100.0));
            muted(ui, cx.theme, &line);
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let clicked = primary(ui, cx.theme, "Send", can).clicked();
            if can && (clicked || entered) {
                events.push(PanelEvent::Send(std::mem::take(&mut state.input)));
            }
        });
    });
}

/// The line beside Send (the mock's `other`, `off` and the key hints).
fn hint_line(open: Option<&ContextId>, on: Option<&ContextId>, mode: &Mode<'_>) -> String {
    match mode {
        Mode::Off => "Nothing is sent until a model is set up.".to_owned(),
        Mode::Ready { host, on: name } => match (open, on) {
            (Some(open), Some(on)) if open != on => format!(
                "This conversation is on {}. Sending here starts a new one on {name}.",
                on.as_str()
            ),
            _ => format!("Enter send, Shift+Enter new line. Goes to {host}."),
        },
    }
}
