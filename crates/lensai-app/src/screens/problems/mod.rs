//! The Problems screen (`SCREENS.problems` in `design/mock/index.html`): everything the engine
//! flagged as failing or stuck, worst first, each with its severity, what kind of problem it is,
//! the object it is about (a link where the app can go there), why, and since when.
//!
//! - The list is `feeds.problems`, worked out by `Api::problems`; the screen keeps its order
//!   (severity, then object, then kind) and counts nothing (rules A7, C5).
//! - A partial result puts "Problems may be incomplete: ..." with the engine's list of what is
//!   missing above the rows, and is never an all-clear, even when no problem was found (rule A1).
//!   No result yet is "connecting", not "no problems".
//! - A problem worked out from a dropped or one-off list says so in an Evidence column (rule A2).
//! - The mock's "Ask why" button on a row is still left out. Wave 7 step 0 built the assistant and
//!   wired the pod crash notice's button, not this one: a row names no object the assistant can
//!   be asked about by itself (`docs/plans/wave-7.md`, "Step 0 as built"). Task E7 may add it.
//! - A click on an object is left in [`State`] for the app, as on the Events screen.

mod banner;
mod list;
pub(super) use list::{RowAction, kind_label, row_action, severity_tone, status_word};
#[cfg(test)]
mod tests;

use super::events::Target;
use super::states::{self, Body};
use super::{Feeds, Request, context_name, scope_words};
use crate::shell::ContentCtx;
use egui::{RichText, Ui};

/// What the Problems screen remembers between frames.
#[derive(Debug, Clone, Default)]
pub(crate) struct State {
    /// The object the user clicked, for the app to open ([`super::Request::Open`]).
    pub(super) open: Option<Target>,
}

/// What the Problems list is worked out from: the four watches `ProblemSources` takes. Releases,
/// which the mock also names, are not an input yet.
const PROBLEM_SOURCES: &str = "pods, deployments, nodes and events";

/// Draws the Problems screen's body: the freshness line, then the list or the state it is in.
pub(crate) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    feeds: &Feeds<'_>,
    _out: &mut Vec<Request>,
) {
    // The line names the watches the list is worked out from (the mock: "watching pods, nodes
    // and releases"), not a count of rows: the count is the list's, the freshness is the inputs'.
    ctx.set_reading_again(feeds.problems_again);
    ctx.named_list_freshness_line(ui, feeds.problems, PROBLEM_SOURCES, None);
    ui.add_space(12.0);
    let theme = ctx.theme;
    let theme = &theme;
    let context = context_name(ctx).to_owned();
    let scope = scope_words(ctx.view.scope).to_owned();
    match states::classify(feeds.problems) {
        Body::Connecting => {
            states::loading(ui, theme, ("problems", &context), &list::COLUMNS, None);
        }
        Body::Forbidden(error) => states::forbidden(ui, theme, "problems", &context, &scope, error),
        Body::Failed(error) => states::failed(ui, theme, "problems", &context, error),
        Body::Unsupported(reason) => states::unsupported(ui, theme, "problems", reason),
        Body::Rows {
            rows,
            live,
            missing,
        } => {
            ui.label(
                RichText::new(
                    "Everything in this cluster that is failing or stuck, worst first. \
                     Each row says why the backend flagged it.",
                )
                .color(theme.palette.ink_3),
            );
            ui.add_space(10.0);
            if let Some(missing) = missing {
                banner::incomplete(ui, theme, missing);
            }
            match (rows.is_empty(), missing.is_some()) {
                (false, _) => list::show(ui, ctx, rows, &mut state.open),
                (true, true) => banner::none_found_but_incomplete(ui, theme),
                (true, false) => banner::all_clear(ui, theme, live),
            }
        }
    }
}
