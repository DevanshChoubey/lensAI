//! The production gate (rule A11) as the operator screens show it. The gate itself is in
//! kubecortex-api (`Api::production_gate`, `Api::is_production`); this module only draws its verdict:
//! an action control shows as usual, disabled with the pull-request reason (the refusal's hook,
//! [`crate::confirm::pr_draft_slot`], is called and draws nothing: production changes end
//! prepared for Git, and the delivery tool applies them after a merge), or disabled with the
//! gate's Unsupported reason. Prepare and confirm still go through the Api, which refuses on its
//! own on a protected context.

use super::OpsFeed;
use super::common;
use crate::confirm::PrDraftHook;
use crate::shell::ContentCtx;
use egui::{RichText, Ui};
use kubecortex_api::{ChangeKind, ProductionVerdict};

/// One action control: what it changes, on which object, and its button.
pub(super) struct Action<'a> {
    /// The change, for the gate.
    pub(super) kind: ChangeKind,
    /// The object: namespace, kind, name (as the confirmation names it).
    pub(super) target: (Option<&'a str>, &'a str, &'a str),
    /// Icon and label.
    pub(super) button: (&'a str, &'a str),
    /// Drawn as the primary button.
    pub(super) primary: bool,
}

/// Draws `action` as the gate allows. True only when it is allowed and was clicked.
pub(super) fn action(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    feed: &OpsFeed<'_>,
    action: &Action<'_>,
) -> bool {
    let theme = ctx.theme;
    let Some((api, context)) = feed.api else {
        // No Api handed over (tests of the drawing alone): prepare still gates the change.
        return common::button(ui, &theme, action.button, action.primary);
    };
    match api.production_gate(context, action.kind) {
        ProductionVerdict::Allowed => common::button(ui, &theme, action.button, action.primary),
        ProductionVerdict::PullRequest => {
            let reason = format!(
                "{context} is production: {} goes through a pull request (A11).",
                action.button.1
            );
            disabled(ui, ctx, action, &reason);
            crate::confirm::pr_draft_slot(
                ui,
                &theme,
                &PrDraftHook {
                    context,
                    target: action.target,
                    patch: None,
                    reason: &reason,
                },
            );
            false
        }
        ProductionVerdict::Unsupported { reason } => {
            disabled(ui, ctx, action, &reason);
            false
        }
    }
}

fn disabled(ui: &mut Ui, ctx: &ContentCtx<'_>, action: &Action<'_>, reason: &str) {
    let theme = ctx.theme;
    ui.vertical(|ui| {
        ui.add_enabled_ui(false, |ui| common::button(ui, &theme, action.button, false))
            .response
            .on_disabled_hover_text(reason);
        ui.add(
            egui::Label::new(RichText::new(reason).size(12.0).color(theme.palette.ink_3)).wrap(),
        );
    });
}

/// The protected-context banner over every operator screen of a production context.
pub(super) fn banner(ui: &mut Ui, ctx: &ContentCtx<'_>, feed: &OpsFeed<'_>) {
    let Some((api, context)) = feed.api else {
        return;
    };
    if !api.is_production(context) {
        return;
    }
    common::notice(
        ui,
        &ctx.theme,
        common::Tone::Warn,
        &format!("{context} is production"),
        &[
            "It is changed only through a pull request (A11). Reads work as usual; actions that \
           would change it are offered as a pull request or not at all, with the reason."
                .to_owned(),
        ],
    );
    ui.add_space(8.0);
}
