//! The Topology screen: a placeholder until its tasks land (`docs/plans/wave-6.md`, tasks H3 and
//! H5). It reads the `topology` feed so the wiring is exercised and names no nodes.

use super::Feeds;
use crate::shell::ContentCtx;
use egui::{RichText, Ui};
use lens_core::TopologyOutcome;

/// Draws the Topology body.
pub(crate) fn show(ui: &mut Ui, ctx: &ContentCtx<'_>, feeds: &Feeds<'_>) {
    let p = ctx.theme.palette;
    let line = match feeds.topology.as_ref().and_then(|f| f.outcome) {
        None => "Reading the cluster's resources...".to_owned(),
        Some(TopologyOutcome::Unsupported { reason }) => reason.clone(),
        Some(_) => "The topology was read.".to_owned(),
    };
    ui.label(RichText::new(line).color(p.ink_2));
    ui.add_space(6.0);
    ui.label(RichText::new("The Topology screen is built in a later task.").color(p.ink_3));
}
