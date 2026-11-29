//! The Helm releases screen (`SCREENS.helm`, `helmDetail` and `helmBanner` in
//! `design/mock/index.html`): the releases as a snapshot with its time, and for the selected one
//! the Values, Diff, History and Notes tabs, Roll back and Uninstall.
//!
//! - Reads and runs are the engine's (`lens-api`); this screen draws what they return and says
//!   what each failure is in words (rule A1): forbidden, partial, empty, unreadable, pending,
//!   no `helm`, a dry run Helm refused, a release that moved, a run that failed. It works
//!   nothing out (rule C5): the previous revision, why a button is off, the effect line and the
//!   banner's figures are all the engine's.
//! - The state holds no ticket and no value (rule D7). A rollback or uninstall is a
//!   [`HelmRequest`] for the app, which opens the confirmation through the shared gate (rule
//!   A4); the Values tab only draws the [`HelmValuesView`] it is handed for the frame.
//! - Left out, not faked: the mock's "pods failing" badge (no pod status in the release read;
//!   `docs/interface-requests.md`), "Copy the refusal", Install chart and Upgrade (disabled with
//!   the mock's hover text), and the Toolbox link (the screen is not built).

mod code;
mod detail;
mod list;
mod notices;
mod tabs;
mod words;

#[cfg(test)]
mod rig;
#[cfg(test)]
mod tests;

use super::states::{self, Tone};
use super::{Feeds, Request, context_name};
use crate::shell::{ContentCtx, FreshnessOpts, freshness_line};
use egui::{Button, CornerRadius, Rect, RichText, Stroke, Ui, UiBuilder, vec2};
use lens_core::{
    ContextId, HelmBlock, QueryError, QueryErrorKind, QueryResult, ReleaseDetail, ReleaseDiff,
    ReleaseList, ReleaseRef, ReleaseRow, ResultScope, Snapshot,
};
use std::time::Duration;
pub(crate) use words::Banner;

/// How often the list is read again (the mock's "every 30 seconds"). The app's timer uses it.
pub(crate) const RELEASES_EVERY: Duration = Duration::from_secs(30);

/// The mock's hover text on Install chart.
pub(crate) const INSTALL_HOVER: &str =
    "Install needs chart repositories and the network. It is built in a later wave.";

/// The mock's hover text on Upgrade.
pub(crate) const UPGRADE_HOVER: &str =
    "Upgrade needs chart repositories and the network. It is built in a later wave.";

/// Width of the detail panel (`.split.helm{grid-template-columns:minmax(0,1fr) 480px}`).
const DETAIL_WIDTH: f32 = 480.0;
/// Below this width the panel takes the whole window (the mock stacks the panes).
const NARROWEST_SPLIT: f32 = 760.0;

/// What the app read for the selected release, for the frame. Each part is `None` until it
/// answers, and belongs to `release` only: the screen checks that before drawing any of it.
pub(crate) struct HelmDetailFeed<'a> {
    /// The release these reads are for.
    pub release: &'a ReleaseRef,
    /// Its history and notes.
    pub detail: Option<&'a QueryResult<ReleaseDetail>>,
    /// Its newest revision against the one before.
    pub diff: Option<&'a QueryResult<ReleaseDiff>>,
    /// Why write actions are off; the outer `None` is "not read yet", the inner is "nothing
    /// blocks them".
    pub block: Option<&'a Option<HelmBlock>>,
    /// The revision whose values were shown and are hidden again, if this release's.
    pub hidden_again: Option<i64>,
}

/// What the screen asks of the app.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum HelmRequest {
    /// Read the list again now (F5, Refresh).
    Refresh,
    /// Look for `helm` and the release's state again (Check again).
    CheckAgain,
    /// Ask to confirm a rollback to revision `to`; nothing runs yet.
    Rollback {
        /// The release.
        release: ReleaseRef,
        /// The revision whose content comes back.
        to: i64,
    },
    /// Ask to confirm an uninstall; nothing runs yet.
    Uninstall {
        /// The release.
        release: ReleaseRef,
    },
    /// Ask to confirm showing the values of `revision`; nothing is read yet.
    RevealValues {
        /// The release.
        release: ReleaseRef,
        /// The revision whose values are shown.
        revision: i64,
    },
    /// Hide the values now.
    HideValues,
}

/// The detail tabs, in the mock's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Tab {
    Values,
    #[default]
    Diff,
    History,
    Notes,
}

/// What the screen remembers between frames. No value, no ticket (rule D7).
#[derive(Debug, Clone, Default)]
pub(crate) struct State {
    /// The row the user picked, as (namespace, name). Without one the first row is shown.
    selected: Option<(String, String)>,
    /// The release and revision drawn last frame: what a revealed value must match.
    shown: Option<(ReleaseRef, i64)>,
    tab: Tab,
    /// What the last run left, until dismissed.
    banner: Option<Banner>,
    /// Narrow window: the panel is open over the list.
    panel_open: bool,
    /// The context the selection was made in.
    context: Option<ContextId>,
}

impl State {
    /// The release and revision on screen, for the holder of revealed values.
    pub(crate) fn selection(&self) -> Option<(ReleaseRef, i64)> {
        self.shown.clone()
    }

    /// Forgets the selection, the banner and the tab: they were another context's.
    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Shows what a run left.
    pub(crate) fn set_banner(&mut self, banner: Option<Banner>) {
        self.banner = banner;
    }

    fn enter(&mut self, current: Option<&ContextId>) {
        if self.context.as_ref() != current {
            self.clear();
            self.context = current.cloned();
        }
    }
}

/// Draws the screen's body: the freshness line, then the list and panel or the state it is in.
pub(crate) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    feeds: &Feeds<'_>,
    out: &mut Vec<Request>,
) {
    state.enter(ctx.view.current);
    let feed = feeds.releases.as_ref();
    let result = feed.and_then(|f| f.result);
    top(ui, ctx, result, feed.and_then(|f| f.started), out);
    ui.add_space(12.0);
    let theme = ctx.theme;
    let theme = &theme;
    let name = context_name(ctx).to_owned();
    match result {
        None => states::connecting(ui, theme, "Helm releases", &name),
        Some(QueryResult::Unsupported { reason }) => {
            states::unsupported(ui, theme, "Helm releases", reason);
        }
        Some(QueryResult::Error(error)) => error_state(ui, ctx, &name, error),
        Some(QueryResult::Value(snapshot)) => value(ui, ctx, state, snapshot, feeds, out),
    }
}

/// The freshness line, then the sentence about the snapshot with Refresh and Install chart.
fn top(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    result: Option<&QueryResult<ReleaseList>>,
    started: Option<std::time::SystemTime>,
    out: &mut Vec<Request>,
) {
    let what = match result {
        Some(QueryResult::Value(snapshot)) => match snapshot.value.rows.len() {
            1 => "1 release".to_owned(),
            n => format!("{n} releases"),
        },
        Some(QueryResult::Unsupported { .. } | QueryResult::Error(_)) | None => {
            "releases".to_owned()
        }
    };
    let opts = FreshnessOpts {
        now: ctx.view.now,
        zone: ctx.view.zone,
        what: &what,
        connecting_since: started,
        reduce_motion: ctx.reduce_motion,
        // The partial banner below says it.
        partial_note: false,
    };
    freshness_line(ui, &ctx.theme.palette, result, &opts);
    ui.add_space(6.0);
    let p = ctx.theme.palette;
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(format!(
                "Helm storage has no watch: the list is read again every {} seconds and with F5.",
                RELEASES_EVERY.as_secs()
            ))
            .size(12.0)
            .color(p.ink_3),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_enabled(false, Button::new("Install chart"))
                .on_disabled_hover_text(INSTALL_HOVER);
            if ui
                .add(Button::new(format!(
                    "{} Refresh",
                    crate::theme::icons::ARROW_CLOCKWISE
                )))
                .on_hover_text("Read the list again (F5)")
                .clicked()
            {
                out.push(Request::Helm(HelmRequest::Refresh));
            }
        });
    });
}

/// A failed list read, as the state it is (rule A1).
fn error_state(ui: &mut Ui, ctx: &ContentCtx<'_>, context: &str, error: &QueryError) {
    let theme = &ctx.theme;
    match error.kind {
        QueryErrorKind::Forbidden => states::card(
            ui,
            theme,
            Tone::Warn,
            crate::theme::icons::LOCK_SIMPLE,
            "You cannot read Helm releases here",
            &words::forbidden_lines(context, ctx.view.scope, &error.message),
        ),
        QueryErrorKind::Unsupported => {
            states::unsupported(ui, theme, "Helm releases", &error.message);
        }
        QueryErrorKind::NotServed
        | QueryErrorKind::ConnectionFailed
        | QueryErrorKind::AuthExpired
        | QueryErrorKind::BadKubeconfig
        | QueryErrorKind::Conflict
        | QueryErrorKind::Refused
        | QueryErrorKind::Other => states::failed(ui, theme, "Helm releases", context, error),
    }
}

/// A list that answered: empty, partial, or rows with the panel.
fn value(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    snapshot: &Snapshot<ReleaseList>,
    feeds: &Feeds<'_>,
    out: &mut Vec<Request>,
) {
    let list = &snapshot.value;
    let missing = match &snapshot.scope {
        ResultScope::Complete => None,
        ResultScope::Partial { missing } => Some(missing.as_slice()),
    };
    let theme = ctx.theme;
    if list.rows.is_empty() && list.unreadable.is_empty() {
        if let Some(missing) = missing {
            states::partial_notice(ui, &theme, "release Secrets", missing);
            states::empty_but_partial(ui, &theme, "Helm releases");
        } else {
            states::card(
                ui,
                &theme,
                Tone::Quiet,
                crate::theme::icons::PACKAGE,
                &format!(
                    "No Helm releases in {}",
                    words::scope_phrase(ctx.view.scope)
                ),
                &words::empty_lines(),
            );
        }
        return;
    }
    split(ui, ctx, state, (list, missing), feeds, out);
}

/// The list pane on the left and the panel on the right.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn split(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    (list, missing): (&ReleaseList, Option<&[String]>),
    feeds: &Feeds<'_>,
    out: &mut Vec<Request>,
) {
    let full = ui.available_rect_before_wrap();
    let current = current_row(state, &list.rows);
    state.shown = current.and_then(|row| {
        let context = ctx.view.current?;
        Some((release_ref(context, row), row.revision))
    });
    let narrow = full.width() < NARROWEST_SPLIT;
    let panel_only = narrow && state.panel_open && current.is_some();
    let width = if narrow { full.width() } else { DETAIL_WIDTH };
    if !panel_only {
        let right = if narrow {
            full.right()
        } else {
            full.right() - width
        };
        let left = Rect::from_min_max(full.min, egui::pos2(right, full.bottom()));
        ui.scope_builder(UiBuilder::new().max_rect(left), |ui| {
            list_pane(ui, ctx, state, (list, missing), current);
        });
    }
    let (Some(row), true) = (current, !narrow || panel_only) else {
        return;
    };
    let Some(context) = ctx.view.current else {
        return;
    };
    let panel = Rect::from_min_size(
        egui::pos2(full.right() - width, full.top()),
        vec2(width, full.height()),
    );
    let p = ctx.theme.palette;
    ui.painter().rect_filled(panel, CornerRadius::ZERO, p.sheet);
    ui.painter()
        .vline(panel.left(), panel.y_range(), Stroke::new(1.0, p.line));
    let release = release_ref(context, row);
    let feed = feeds.helm_detail.as_ref().filter(|f| *f.release == release);
    let values = feeds
        .helm_values
        .filter(|v| *v.release == release && v.revision == row.revision);
    ui.scope_builder(UiBuilder::new().max_rect(panel), |ui| {
        let inputs = detail::Inputs {
            row,
            release: &release,
            feed,
            values,
            narrow,
        };
        if detail::show(ui, ctx, &inputs, &mut state.tab, out) == detail::Event::Close {
            state.panel_open = false;
        }
    });
}

/// The row to show: the one picked, or the first (the mock's `cur = ... || rows[0]`).
fn current_row<'a>(state: &State, rows: &'a [ReleaseRow]) -> Option<&'a ReleaseRow> {
    state
        .selected
        .as_ref()
        .and_then(|(ns, name)| rows.iter().find(|r| &r.namespace == ns && &r.name == name))
        .or_else(|| rows.first())
}

fn release_ref(context: &ContextId, row: &ReleaseRow) -> ReleaseRef {
    ReleaseRef {
        context: context.clone(),
        namespace: row.namespace.clone(),
        name: row.name.clone(),
    }
}

/// The banner and notices above the table, then the table.
fn list_pane(
    ui: &mut Ui,
    ctx: &ContentCtx<'_>,
    state: &mut State,
    (list, missing): (&ReleaseList, Option<&[String]>),
    current: Option<&ReleaseRow>,
) {
    let theme = ctx.theme;
    if let Some(banner) = &state.banner
        && notices::banner(ui, &theme, banner)
    {
        state.banner = None;
    }
    if let Some(missing) = missing {
        states::partial_notice(ui, &theme, "release Secrets", missing);
    }
    notices::unreadable(ui, &theme, &list.unreadable);
    let picked = list::show(ui, ctx, list, current);
    if let Some(row) = picked.and_then(|index| list.rows.get(index)) {
        state.selected = Some((row.namespace.clone(), row.name.clone()));
        state.panel_open = true;
    }
}
