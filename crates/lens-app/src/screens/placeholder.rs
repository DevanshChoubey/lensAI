//! The screens of Wave 4 whose tasks have not landed (Overview, Secrets, Custom resources): a
//! line that says so, so the sidebar entry opens something true instead of nothing. Their feeds
//! are already live in [`super::Feeds`]; the screen tasks replace this with the real body.

use crate::shell::ContentCtx;
use egui::{RichText, Ui};

/// "Secrets arrives in this wave." for the open screen.
pub(super) fn show(ui: &mut Ui, ctx: &ContentCtx<'_>) {
    ui.label(
        RichText::new(format!("{} arrives in this wave.", ctx.nav.title()))
            .color(ctx.theme.palette.ink_3),
    );
}
