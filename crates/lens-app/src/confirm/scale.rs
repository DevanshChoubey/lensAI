//! The replicas field of the Scale confirmation (`FORMS.scale` in `design/mock/index.html`).
//!
//! The field takes digits only. An empty field is never read as 0, because 0 is the destructive
//! case (rule A4). The number is a `u32`; the gate itself refuses what the API field cannot hold
//! (more than `i32::MAX`), and that refusal is shown as it comes (rule A1, `Api::prepare`).

use super::view::{Press, Reaction};
use super::{ConfirmDialog, Stage};
use crate::theme::Theme;
use egui::{Color32, CornerRadius, FontId, Frame, Id, Margin, RichText, Stroke, TextEdit, Ui};

/// The most digits the field takes: `u32::MAX` has ten.
const MAX_DIGITS: usize = 10;

/// What the user is typing and the count the deployment has now.
#[derive(Debug, Clone)]
pub(super) struct ScaleField {
    /// The replicas the deployment has now, from the row the screen was showing.
    current: u32,
    text: String,
}

impl ScaleField {
    /// A field that starts at the current count.
    pub(super) fn new(current: u32) -> Self {
        Self {
            current,
            text: current.to_string(),
        }
    }

    /// The number typed, or `None` while the field is empty or too large for a `u32`.
    pub(super) fn parsed(&self) -> Option<u32> {
        self.text.parse().ok()
    }

    /// Drops everything but ASCII digits and keeps at most [`MAX_DIGITS`] of them.
    fn sanitize(&mut self) {
        self.text.retain(|c| c.is_ascii_digit());
        self.text.truncate(MAX_DIGITS);
    }

    /// Why Next is off, in words, or `None` when it can be pressed.
    fn problem(&self) -> Option<String> {
        if self.text.is_empty() {
            Some("Enter the number of replicas.".to_owned())
        } else if self.parsed().is_none() {
            Some(format!(
                "That is more than a replica count can be (at most {}).",
                u32::MAX
            ))
        } else {
            None
        }
    }

    /// Whether Next may be pressed.
    pub(super) fn next_enabled(&self) -> bool {
        self.parsed().is_some()
    }
}

/// "1 replica" or "N replicas".
pub(super) fn replicas_words(count: u32) -> String {
    if count == 1 {
        "1 replica".to_owned()
    } else {
        format!("{count} replicas")
    }
}

/// Draws the field, the count the deployment has now and, when Next is off, why. Sets
/// `reaction.edited` when the text changed and `Press::Next` on Enter in the field.
pub(super) fn field(ui: &mut Ui, d: &mut ConfirmDialog, theme: &Theme, reaction: &mut Reaction) {
    let p = theme.palette;
    let editable = matches!(d.stage, Stage::Form | Stage::Ready | Stage::Unavailable(_));
    let in_form = matches!(d.stage, Stage::Form);
    let first = !d.focused;
    let Some(scale) = d.scale.as_mut() else {
        return;
    };
    ui.label(RichText::new("Replicas").color(p.ink));
    let id = Id::new("confirm-dialog-replicas");
    let border = if ui.memory(|m| m.has_focus(id)) {
        p.accent
    } else {
        p.line_2
    };
    let before = scale.text.clone();
    let response = Frame::new()
        .fill(p.sheet)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .inner_margin(Margin::symmetric(10, 7))
        .show(ui, |ui| {
            ui.add_enabled(
                editable,
                TextEdit::singleline(&mut scale.text)
                    .id(id)
                    .font(FontId::monospace(12.0))
                    .frame(Frame::NONE)
                    .desired_width(f32::INFINITY),
            )
        })
        .inner;
    scale.sanitize();
    if scale.text != before {
        reaction.edited = true;
    }
    if in_form && first {
        response.request_focus();
        reaction.focused = true;
    }
    if in_form && response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        reaction.press(Press::Next);
    }
    let hint = |ui: &mut Ui, text: &str, colour: Color32| {
        ui.label(RichText::new(text).size(12.0).color(colour));
    };
    hint(
        ui,
        &format!("Currently {}.", replicas_words(scale.current)),
        p.ink_3,
    );
    match scale.problem() {
        Some(problem) => hint(ui, &problem, p.bad),
        None if in_form => hint(
            ui,
            "Next shows the confirmation with the server's dry run. Scaling to 0 is \
             destructive.",
            p.ink_3,
        ),
        None => {}
    }
}
