//! The Terminals screen (`SCREENS.terminals` in `design/mock/index.html`).
//!
//! Step 0 draws a placeholder body from the real handles: one line per open session with its
//! title and the state's words and tone (rule C5). The list, the new-terminal menu and the
//! leftover-pod offer belong to task W.

use super::Feeds;
use super::pill::{PillTone, pill};
use crate::shell::ContentCtx;
use egui::{RichText, Ui};

/// Draws the Terminals body.
pub(crate) fn show(ui: &mut Ui, ctx: &ContentCtx<'_>, feeds: &Feeds<'_>) {
    let p = ctx.theme.palette;
    ui.label(
        RichText::new(
            "The Terminals screen arrives with its task. These are the sessions the engine holds.",
        )
        .color(p.ink_3),
    );
    ui.add_space(10.0);
    if feeds.terminals.is_empty() {
        ui.label(RichText::new("No terminals are open.").color(p.ink_2));
    }
    for session in feeds.terminals {
        ui.horizontal(|ui| {
            ui.label(RichText::new(session.kind().title()).color(p.ink));
            let state = session.state();
            pill(ui, &p, PillTone::of(state.tone()), state.label());
            ui.label(RichText::new(session.kind().description()).color(p.ink_3));
        });
    }
}
