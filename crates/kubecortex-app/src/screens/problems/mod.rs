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
//! - A click on an object is left in [`State`] for the app, as on the Events screen.

mod banner;
mod causes;
mod list;
pub(crate) use causes::Mode;
pub(super) use list::{RowAction, kind_label, row_action, severity_tone, status_word};
#[cfg(test)]
mod tests;

use super::events::Target;
use super::states::{self, Body};
use super::{Feeds, Request, context_name};
use crate::shell::ContentCtx;
use egui::{RichText, Ui};
use kubecortex_api::sre::ProblemsView;
use kubecortex_core::QueryResult;

/// What the Problems screen remembers between frames.
#[derive(Debug, Clone, Default)]
pub(crate) struct State {
    /// The object the user clicked, for the app to open ([`super::Request::Open`]).
    pub(super) open: Option<Target>,
    /// Whether rows that share a cause are grouped.
    pub(super) mode: Mode,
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
    if let Some(QueryResult::Value(snapshot)) = feeds.problems_view {
        by_cause(ui, ctx, state, &snapshot.value, snapshot.scope.missing());
        return;
    }
    match states::classify(feeds.problems) {
        Body::Connecting => {
            states::loading(ui, theme, ("problems", &context), &list::COLUMNS, None);
        }
        Body::Forbidden(error) => states::refused(ui, ctx, "problems", error),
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
                banner::incomplete(ui, theme, &missing.missing().unwrap_or_default());
            }
            match (rows.is_empty(), missing.is_some()) {
                (false, _) => list::show(ui, ctx, rows, &mut state.open),
                (true, true) => banner::none_found_but_incomplete(ui, theme),
                (true, false) => banner::all_clear(ui, theme, live),
            }
        }
    }
}

/// The view of Wave 37: the toggle, the one compact line for what could not be checked, then the
/// rows. An empty list is an all-clear only when every check ran and every read was whole.
fn by_cause(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &mut State,
    view: &ProblemsView,
    missing: Option<Vec<String>>,
) {
    let theme = ctx.theme;
    let p = theme.palette;
    ui.label(
        RichText::new(
            "Everything in this cluster that is failing or stuck, worst first. \
             Each row says why the backend flagged it.",
        )
        .color(p.ink_3),
    );
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!(
                "{} problems in {} causes. Checks run: {} of {}.",
                view.count(),
                view.causes.len(),
                view.ran.0,
                view.ran.1
            ))
            .color(p.ink_2),
        );
        ui.add_space(12.0);
        ui.selectable_value(&mut state.mode, Mode::ByCause, "By cause");
        ui.selectable_value(&mut state.mode, Mode::OneEach, "One row each");
    });
    ui.add_space(8.0);
    let missing = missing.unwrap_or_default();
    causes::unchecked_line(ui, ctx, view, &missing);
    if view.causes.is_empty() {
        if view.unchecked.is_empty() && missing.is_empty() {
            banner::all_clear(ui, &theme, true);
        } else {
            banner::none_found_but_incomplete(ui, &theme);
        }
        return;
    }
    causes::show(ui, ctx, view, state.mode, &mut state.open);
}
