//! The origin line of a confirmation (`twinNote` in `design/mock/index.html`, the "Proposed by the
//! assistant" sentence; rules A4, A10) and how a reviewed assistant proposal enters the dialogs.
//!
//! The dialog for a proposal is the same dialog a click opens, over a plan `Api::review_proposal`
//! prepared with the assistant as its origin. The line only says who proposed; it changes nothing
//! the gate checks, and nothing here can confirm: the buttons are the user's.

use super::{ConfirmDialog, Confirmations, ContextChip, helm::HelmDialog};
use crate::theme::Theme;
use egui::{RichText, Ui};
use lensai_api::ProposalReview;
use lensai_core::Origin;

/// The words under the dry-run result of a dialog opened from a proposal.
pub(super) const ASSISTANT_LINE: &str = "Proposed by the assistant, not yet applied. The dry run above was run for this review, \
     not taken from the assistant. Your confirmation is the approval; the change runs as you. \
     The assistant cannot confirm and cannot type the name.";

/// The words under the dry-run result of a dialog opened from a twin proposal (rule A10).
pub(super) const TWIN_LINE: &str = "Proposed by the twin, not yet applied. The dry run above was run for this review, not taken \
     from the twin. Your confirmation is the approval; the change runs as you. The twin cannot \
     confirm and cannot type the name.";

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
        Origin::Twin { .. } => {
            ui.label(
                RichText::new(TWIN_LINE)
                    .size(12.0)
                    .color(theme.palette.ink_3),
            );
        }
        // No MCP-origin plan reaches this dialog yet: only `Api::review_mcp_proposal` makes
        // one, and lensai-app does not call it until the MCP screens are in the mock (P6).
        Origin::User | Origin::Mcp { .. } => {}
    }
}

/// Why a reviewed proposal did not open a dialog.
#[derive(Debug, PartialEq, Eq)]
pub enum NotOpened {
    /// Another confirmation is open; close it first.
    Busy,
    /// The review was not a plan to confirm (the panel draws these itself).
    NoPlan,
}

impl Confirmations {
    /// Opens the confirmation for a reviewed proposal: the plan `Api::review_proposal` prepared,
    /// shown ready, with the assistant named as its origin. Nothing runs until the user confirms
    /// (rule A10).
    ///
    /// # Errors
    ///
    /// [`NotOpened::Busy`] when another dialog is open, [`NotOpened::NoPlan`] when the review holds
    /// no plan (the context changed, the target moved or the engine refused).
    pub fn request_review(&mut self, review: ProposalReview) -> Result<(), NotOpened> {
        if self.is_open() {
            return Err(NotOpened::Busy);
        }
        match review {
            ProposalReview::Action(plan) => {
                let chip = self.chip_of(plan.target());
                self.dialog = Some(ConfirmDialog::from_plan(plan, chip));
                Ok(())
            }
            ProposalReview::Helm(plan) => {
                let chip = self
                    .chips
                    .get(&plan.release().context)
                    .cloned()
                    .unwrap_or_else(|| ContextChip {
                        name: plan.release().context.as_str().to_owned(),
                        color: egui::Color32::GRAY,
                    });
                self.helm = Some(HelmDialog::from_plan(plan, chip));
                Ok(())
            }
            ProposalReview::WrongContext { .. }
            | ProposalReview::Moved { .. }
            | ProposalReview::Refused { .. } => Err(NotOpened::NoPlan),
        }
    }
}
