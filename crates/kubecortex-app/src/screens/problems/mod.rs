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
use crate::shell::{ContentCtx, format_hm};
use egui::{RichText, Ui};
use kubecortex_api::sre::ProblemsView;
use kubecortex_core::QueryResult;
use std::time::{SystemTime, UNIX_EPOCH};

/// Keeps `at` as the time the user last looked at `context`'s problems.
fn remember(api: &kubecortex_api::Api, context: &str, at: SystemTime) {
    let secs = at
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_secs()).ok());
    if let Some(secs) = secs {
        // A settings file that cannot be written only means the next look is a first look.
        drop(
            api.settings_store()
                .update(|s| drop(s.problems_seen.insert(context.to_owned(), secs))),
        );
    }
}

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
        by_cause(
            ui,
            ctx,
            state,
            (&snapshot.value, feeds.api),
            snapshot.scope.missing(),
        );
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
    (view, api): (&ProblemsView, &kubecortex_api::Api),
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
    let context = context_name(ctx).to_owned();
    let store = api.settings_store();
    let looked = store
        .settings()
        .problems_seen
        .get(&context)
        .map(|t| UNIX_EPOCH + std::time::Duration::from_secs(u64::try_from(*t).unwrap_or(0)));
    let now = ctx.view.now;
    // A first look at a context: nothing is new, and now is the time the next look compares with.
    // The screen keeps saying so for the rest of the session, or until Mark as seen.
    let first_look = egui::Id::new(("problems-first-look", &context));
    if looked.is_none() {
        remember(api, &context, now);
        ui.data_mut(|d| d.insert_temp(first_look, true));
    }
    let first = ui.data(|d| d.get_temp::<bool>(first_look)).unwrap_or(false);
    let looked = if first { None } else { looked };
    let fresh = causes::new_count(view, looked);
    ui.horizontal(|ui| {
        let line = match looked {
            None => "First look at this context: nothing is marked new.".to_owned(),
            Some(at) => format!(
                "You last looked at {}. {fresh} new since then.",
                format_hm(at, ctx.view.zone)
            ),
        };
        ui.label(
            RichText::new(format!(
                "{} problems in {} causes, worst first. {line}",
                view.count(),
                view.causes.len(),
            ))
            .color(p.ink_2),
        );
        if fresh > 0 && ui.button("Mark as seen").clicked() {
            remember(api, &context, now);
            ui.data_mut(|d| d.insert_temp(first_look, false));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.selectable_value(&mut state.mode, Mode::OneEach, "One row each");
            ui.selectable_value(&mut state.mode, Mode::ByCause, "By cause");
        });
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
    causes::show(ui, ctx, (view, looked), state.mode, &mut state.open);
}
