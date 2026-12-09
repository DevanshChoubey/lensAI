//! The origin line of a confirmation (rules A4, A10). The line only says who proposed; it changes
//! nothing the gate checks, and nothing here can confirm: the buttons are the user's.

use crate::theme::Theme;
use egui::{RichText, Ui};
use kubecortex_core::Origin;

/// The words under the dry-run result of a dialog opened from a proposal.
pub(super) const ASSISTANT_LINE: &str = "Proposed by the assistant, not yet applied. The dry run above was run for this review, \
     not taken from the assistant. Your confirmation is the approval; the change runs as you. \
     The assistant cannot confirm and cannot type the name.";

/// Draws the origin line when the plan came from the assistant; a user's own click has none.
pub(super) fn line(ui: &mut Ui, theme: &Theme, origin: Origin) {
    match origin {
        Origin::Assistant { .. } => {
            ui.label(
                RichText::new(ASSISTANT_LINE)
                    .size(12.0)
                    .color(theme.palette.ink_3),
            );
        }
        // An MCP plan names its client in the box above the target instead (`mcp::origin_box`).
        // The twin is removed (Wave 31); its variant goes with the engine in Task 5.
        Origin::User | Origin::Mcp { .. } | Origin::Twin { .. } => {}
    }
}
