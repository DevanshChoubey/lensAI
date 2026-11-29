//! The Nodes screen (`SCREENS.nodes` in `design/mock/index.html`). A placeholder until task
//! M fills it: it draws the freshness line and says the screen is coming, so the sidebar,
//! the palette and the keys already reach it.
//!
//! The app's content slot draws the header (breadcrumb, title, scope chips) and then calls
//! [`show`]; the screen starts at the freshness line. Task M replaces this body and keeps
//! the signature:
//!
//! ```ignore
//! pub(crate) fn show(
//!     ui: &mut Ui,
//!     ctx: &mut ContentCtx<'_>,
//!     state: &mut State,
//!     feeds: &Feeds<'_>,
//!     out: &mut Vec<Request>,
//! )
//! ```
//!
//! - `state` is what the screen remembers between frames (sort, filter, selection). Extend
//!   [`State`]; `Screens` already owns one and clears nothing by itself.
//! - `feeds` holds the latest result of every watch the app runs for the open context, each with
//!   when it was started, the [`Api`](lens_api::Api) for derived figures, and the engine's
//!   problems. This screen reads `feeds.nodes`, `feeds.pods`.
//!   A watch is `None` before the first answer; never fill that in.
//! - `out` is how the screen asks the app for something: a confirmation for an action, or to
//!   open a pod. The screen never changes the cluster itself (rule A4).

use super::{Feeds, Request};
use crate::shell::ContentCtx;
use egui::{RichText, Ui};

/// What the Nodes screen remembers between frames.
#[derive(Debug, Clone, Default)]
pub(crate) struct State {}

/// Draws the Nodes screen's body: the freshness line, then the list or the state it is in.
pub(crate) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    _state: &mut State,
    feeds: &Feeds<'_>,
    _out: &mut Vec<Request>,
) {
    ctx.list_freshness_line(
        ui,
        feeds.nodes.result,
        ("node", "nodes"),
        feeds.nodes.started,
    );
    ui.add_space(12.0);
    ui.label(RichText::new("Nodes arrives in this wave").color(ctx.theme.palette.ink_3));
}
