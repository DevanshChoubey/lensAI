//! The Port forwards screen (`SCREENS.forwards` in `design/mock/index.html`).
//!
//! Step 0 draws a placeholder body from the real handles: one line per forward the engine
//! reports, with the state's words and tone as `lens-api` chose them (rule C5). The table, the
//! Copy URL and Stop buttons and the New forward dialog belong to task Y.

use super::Feeds;
use super::pill::{PillTone, pill};
use crate::shell::ContentCtx;
use egui::{RichText, Ui};

/// Draws the Port forwards body.
pub(crate) fn show(ui: &mut Ui, ctx: &ContentCtx<'_>, feeds: &Feeds<'_>) {
    let p = ctx.theme.palette;
    ui.label(
        RichText::new("The Port forwards screen arrives with its task. These are the forwards the engine reports.")
            .color(p.ink_3),
    );
    ui.add_space(10.0);
    if feeds.forwards.is_empty() {
        ui.label(RichText::new("No port forwards are open.").color(p.ink_2));
    }
    for forward in feeds.forwards {
        ui.horizontal(|ui| {
            ui.label(RichText::new(forward.target_label()).color(p.ink));
            ui.label(
                RichText::new(forward.target.namespace.as_deref().unwrap_or("cluster"))
                    .color(p.ink_2),
            );
            let local = forward
                .local()
                .map_or_else(|| "not listening".to_owned(), |addr| addr.to_string());
            ui.label(RichText::new(local).color(p.ink_2));
            ui.label(RichText::new(forward.remote_port.to_string()).color(p.ink_2));
            pill(
                ui,
                &p,
                PillTone::of(forward.state.tone()),
                &forward.state.label(),
            );
            ui.label(
                RichText::new(context_name_of(ctx, forward.context().0.as_str())).color(p.ink_3),
            );
        });
    }
    ui.add_space(10.0);
    ui.label(
        RichText::new("Forwards listen on 127.0.0.1 only. They stop when the app quits.")
            .color(p.ink_3),
    );
}

/// The name of the context a forward belongs to, as the rail lists it, else its id.
fn context_name_of(ctx: &ContentCtx<'_>, id: &str) -> String {
    ctx.view
        .contexts
        .iter()
        .find(|view| view.id.0 == id)
        .map_or_else(|| id.to_owned(), |view| view.name.clone())
}
