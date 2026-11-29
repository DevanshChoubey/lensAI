//! The terminal dock (`.dock` in `design/mock/index.html`), toggled with `Ctrl+J`.
//!
//! Step 0 draws a placeholder bottom panel from the real handles: one line per open session
//! with the state's words and tone (rule C5). The tabs, the grid and the input belong to task W.

use crate::screens::{PillTone, pill};
use crate::theme::Theme;
use egui::{Frame, Margin, RichText, Stroke, Ui};
use lens_api::TerminalSession;

/// The dock's height in points.
const HEIGHT: f32 = 180.0;

/// Draws the dock above the hint bar.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
pub(crate) fn show(ui: &mut Ui, theme: &Theme, terminals: &[TerminalSession]) {
    let p = theme.palette;
    egui::Panel::bottom("terminal-dock")
        .exact_size(HEIGHT)
        .resizable(false)
        .show_separator_line(false)
        .frame(
            Frame::new()
                .fill(p.chrome)
                .inner_margin(Margin::symmetric(14, 8)),
        )
        .show(ui, |ui| {
            let top = ui.max_rect().top() - 0.5;
            ui.painter().hline(
                ui.max_rect().x_range().expand(14.0),
                top,
                Stroke::new(1.0, p.line),
            );
            ui.label(RichText::new("Terminal").color(p.ink));
            ui.label(
                RichText::new("The dock arrives with its task. Ctrl+J hides it.").color(p.ink_3),
            );
            if terminals.is_empty() {
                ui.label(RichText::new("No terminals are open.").color(p.ink_2));
            }
            for session in terminals {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(session.kind().title()).color(p.ink));
                    let state = session.state();
                    pill(ui, &p, PillTone::of(state.tone()), state.label());
                });
            }
        });
}
