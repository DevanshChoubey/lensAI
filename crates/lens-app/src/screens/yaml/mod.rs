//! The Edit YAML screen (`SCREENS.yaml` in `design/mock/index.html`).
//!
//! Step 0 draws a placeholder body naming the object. The editor, the Diff view, the Checks
//! panel, the conflict view and the apply confirmation belong to task V; they will read
//! `Api::prepare_apply` and `Api::apply`.

use crate::shell::ContentCtx;
use crate::theme;
use egui::{RichText, Ui};
use lens_core::ObjectRef;

/// What the open Edit YAML screen is for. The document and the plan are task V's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EditTarget {
    /// The object being edited.
    pub target: ObjectRef,
}

/// Draws the Edit YAML body.
pub(crate) fn show(ui: &mut Ui, ctx: &ContentCtx<'_>, edit: &EditTarget) {
    let p = ctx.theme.palette;
    ui.add_space(18.0);
    ui.label(
        RichText::new("Edit YAML")
            .font(theme::semibold_font(20.0))
            .color(p.ink),
    );
    ui.add_space(6.0);
    let target = &edit.target;
    let place = target
        .namespace
        .as_deref()
        .map_or_else(String::new, |ns| format!(" in {ns}"));
    ui.label(
        RichText::new(format!("{} {}{place}", target.kind.as_str(), target.name)).color(p.ink),
    );
    ui.add_space(6.0);
    ui.label(
        RichText::new("The editor arrives with its task. Esc closes this screen.").color(p.ink_3),
    );
}
