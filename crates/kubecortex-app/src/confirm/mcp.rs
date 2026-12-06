//! An MCP client's proposal in the normal confirmation dialog (decision P6; the mock's
//! `openMcpProposal` and `.mcp-origin`): the same dialog a click opens, over the plan
//! `Api::review_mcp_proposal` prepared, with the client named above the target, "Later" in place
//! of Cancel and a Decline button.
//!
//! Only a cluster action (delete pod, scale, restart, cordon, uncordon, drain) opens here; the app
//! gives other kinds back to pending (see `app::ai_tools`). Every way the dialog closes without an
//! answer (Later, Esc, a context switch, the lock, Stop server) puts the proposal back to pending
//! through `Api::return_mcp_proposal`, so it never stays "in review" with no dialog on screen.

use super::view::Reaction;
use super::{Closed, ConfirmDialog, Confirmations, PlanView, Stage};
use crate::theme::Theme;
use egui::{Button, CornerRadius, Frame, Margin, RichText, Stroke, Ui, vec2};
use kubecortex_api::{Api, Confirmation, McpPlan, McpPlanKind};
use kubecortex_core::{McpProposal, ProposalId};
use std::time::SystemTime;

/// The reason a Decline gives the client.
const DECLINED: &str = "declined by the user";

/// What a dialog opened from an MCP proposal holds besides the action plan's view.
pub(super) struct McpHeld {
    proposal: ProposalId,
    client: String,
    why: String,
    /// When it was proposed, in the app's zone.
    at: String,
    /// The plan, until it is confirmed or given back.
    plan: Option<McpPlan>,
    /// The toast after the dialog closed by Decline.
    note: Option<String>,
}

impl ConfirmDialog {
    /// Gives the proposal back to pending if it was neither confirmed nor declined.
    pub(super) fn release_mcp(&mut self, api: &Api) {
        if let Some(held) = &mut self.mcp
            && held.plan.take().is_some()
        {
            api.return_mcp_proposal(held.proposal);
        }
    }

    /// Whether the dialog is for an MCP proposal.
    pub(super) fn is_mcp(&self) -> bool {
        self.mcp.is_some()
    }

    /// The toast its close leaves, when Decline closed it.
    pub(super) fn mcp_note(&mut self) -> Option<String> {
        self.mcp.as_mut().and_then(|h| h.note.take())
    }

    /// The proposal the dialog is for.
    pub(super) fn mcp_proposal(&self) -> Option<ProposalId> {
        self.mcp.as_ref().map(|h| h.proposal)
    }
}

/// Confirm, for an MCP plan: the engine checks the proposal and the live production flag again,
/// then runs it through the same gate as a click (rules A4, A10).
pub(super) fn confirm(d: &mut ConfirmDialog, api: &Api, confirmation: Confirmation) {
    let Some(plan) = d.mcp.as_mut().and_then(|h| h.plan.take()) else {
        return;
    };
    d.stage = Stage::Confirming(api.confirm_mcp_action(plan, confirmation));
}

/// Decline: the client is told "declined by the user" when it next asks; nothing runs.
pub(super) fn decline(d: &mut ConfirmDialog, api: &Api) {
    if !matches!(d.stage, Stage::Ready | Stage::Unavailable(_)) {
        return;
    }
    let Some(held) = &mut d.mcp else {
        return;
    };
    if held.plan.take().is_none() {
        return;
    }
    api.decline_mcp_proposal(held.proposal, DECLINED);
    held.note = Some(format!(
        "Declined. {} is told when it asks: {DECLINED}",
        held.client
    ));
    d.stage = Stage::Finished(Closed::Dismissed);
}

/// `.mcp-origin`: who proposed, that the dry run is KubeCortex AI's, and the client's words.
pub(super) fn origin_box(ui: &mut Ui, d: &ConfirmDialog, theme: &Theme) {
    let Some(held) = &d.mcp else {
        return;
    };
    let p = theme.palette;
    Frame::new()
        .fill(p.accent_soft)
        .stroke(Stroke::new(1.0, p.accent.gamma_multiply(0.35)))
        .corner_radius(CornerRadius::same(theme.radii.m))
        .inner_margin(Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(8.0, 2.0);
            ui.horizontal_top(|ui| {
                ui.label(
                    RichText::new(egui_phosphor::regular::PLUGS_CONNECTED)
                        .size(15.0)
                        .color(p.accent),
                );
                ui.vertical(|ui| {
                    let who = &held.client;
                    ui.add(
                        egui::Label::new(
                            RichText::new(format!(
                                "Proposed by {who} through MCP at {}. The dry run below was run by KubeCortex AI, not by the client. {who} is told what you decide.",
                                held.at
                            ))
                            .color(p.ink),
                        )
                        .wrap(),
                    );
                    if !held.why.is_empty() {
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("The client's words: {}", held.why))
                                    .color(p.ink_3),
                            )
                            .wrap(),
                        );
                    }
                });
            });
        });
}

/// The footer's Decline button, beside Later.
pub(super) fn decline_button(
    ui: &mut Ui,
    d: &ConfirmDialog,
    theme: &Theme,
    reaction: &mut Reaction,
) {
    if d.mcp.is_none() || !matches!(d.stage, Stage::Ready | Stage::Unavailable(_)) {
        return;
    }
    let p = theme.palette;
    let button =
        Button::new(RichText::new(format!("{}  Decline", egui_phosphor::regular::X)).color(p.ink))
            .fill(p.sheet)
            .stroke(Stroke::new(1.0, p.line_2))
            .corner_radius(CornerRadius::same(theme.radii.m))
            .min_size(vec2(0.0, theme.spacing.control_height));
    if ui.add(button).clicked() {
        reaction.declined = true;
    }
}

impl Confirmations {
    /// Opens the confirmation for an MCP proposal the user chose to review: the plan
    /// `Api::review_mcp_proposal` prepared, shown ready with the client named. `at` is when it
    /// was proposed, as the app shows times. Nothing runs until the user confirms (rule A10).
    ///
    /// # Errors
    ///
    /// The plan back when another dialog is open or the plan is not a cluster action.
    pub fn request_mcp(
        &mut self,
        plan: Box<McpPlan>,
        proposal: &McpProposal,
        at: String,
    ) -> Result<(), Box<McpPlan>> {
        if self.is_open() {
            return Err(plan);
        }
        let McpPlanKind::Action(action) = plan.kind() else {
            return Err(plan);
        };
        let chip = self.chip_of(action.target());
        let view = PlanView::of(action);
        let mut dialog = ConfirmDialog {
            action: action.action(),
            target: action.target().clone(),
            chip,
            stage: Stage::Ready,
            plan: None,
            view: Some(view),
            typed: String::new(),
            scale: None,
            focused: false,
            origin: plan.origin(),
            mcp: None,
        };
        dialog.mcp = Some(McpHeld {
            proposal: proposal.id,
            client: proposal.client_name.clone(),
            why: proposal.why.clone(),
            at,
            plan: Some(*plan),
            note: None,
        });
        self.dialog = Some(dialog);
        Ok(())
    }

    /// The MCP proposal the open dialog is for, if any.
    pub fn mcp_open(&self) -> Option<ProposalId> {
        self.dialog.as_ref().and_then(ConfirmDialog::mcp_proposal)
    }

    /// The server was stopped: an MCP dialog that was not confirmed closes, its proposal given
    /// back (the engine then expires it). One already on its way stays to report its outcome.
    pub fn close_mcp(&mut self, api: &Api) {
        if let Some(dialog) = &mut self.dialog
            && dialog.is_mcp()
            && !dialog.is_in_flight()
        {
            dialog.release_mcp(api);
            self.dialog = None;
        }
    }

    /// Shows `text` in the toast for its usual time.
    pub fn toast(&mut self, text: String, now: SystemTime) {
        self.toast = Some(super::Toast {
            text,
            until: now + super::TOAST_FOR,
        });
    }
}
