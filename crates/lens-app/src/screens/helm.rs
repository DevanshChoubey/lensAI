//! The Helm releases screen: a placeholder until its tasks land (`docs/plans/wave-6.md`, tasks
//! H2 and H4). It reads the `releases` feed so the wiring is exercised, and draws Install chart
//! and Upgrade disabled with the mock's hover text (`SCREENS.helm` in `design/mock/index.html`).

use super::Feeds;
use crate::shell::ContentCtx;
use egui::{Button, RichText, Ui};
use lens_core::QueryResult;

/// The mock's hover text on Install chart.
pub(crate) const INSTALL_HOVER: &str =
    "Install needs chart repositories and the network. It is built in a later wave.";

/// The mock's hover text on Upgrade.
pub(crate) const UPGRADE_HOVER: &str =
    "Upgrade needs chart repositories and the network. It is built in a later wave.";

/// Draws the Helm releases body.
pub(crate) fn show(ui: &mut Ui, ctx: &ContentCtx<'_>, feeds: &Feeds<'_>) {
    let p = ctx.theme.palette;
    ui.horizontal(|ui| {
        ui.add_enabled(false, Button::new("Install chart"))
            .on_disabled_hover_text(INSTALL_HOVER);
        ui.add_enabled(false, Button::new("Upgrade"))
            .on_disabled_hover_text(UPGRADE_HOVER);
    });
    ui.add_space(12.0);
    let line = match feeds.releases.as_ref().and_then(|f| f.result) {
        None => "Reading Helm storage...".to_owned(),
        Some(QueryResult::Value(_)) => "Helm storage was read.".to_owned(),
        Some(QueryResult::Unsupported { reason }) => reason.clone(),
        Some(QueryResult::Error(error)) => error.message.clone(),
    };
    ui.label(RichText::new(line).color(p.ink_2));
    ui.add_space(6.0);
    ui.label(RichText::new("The Helm releases screen is built in a later task.").color(p.ink_3));
}
