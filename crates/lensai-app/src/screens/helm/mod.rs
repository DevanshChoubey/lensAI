//! The Helm releases screen (`SCREENS.helm`, `helmDetail` and `helmBanner` in
//! `design/mock/index.html`): the releases as a snapshot with its time, and for the selected one
//! the Values, Diff, History and Notes tabs, Roll back and Uninstall.
//!
//! - Reads and runs are the engine's (`lensai-api`); this screen draws what they return and says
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
#[cfg(test)]
mod tests_filter;

use super::side_pane::{self, Pane};
use super::states::{self, Tone};
use super::{Feeds, Request, context_name};
use crate::shell::{ContentCtx, FilterSpec, FreshnessOpts};
use egui::{Button, RichText, Ui};
use lensai_core::{
    ContextId, HelmBlock, NamespaceScope, QueryError, QueryErrorKind, QueryResult, ReleaseDetail,
    ReleaseDiff, ReleaseList, ReleaseRef, ReleaseRow, ResultScope, Snapshot,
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

/// A release, named by where it lives: (namespace, name).
type RowKey = (String, String);

/// What the keymap asked of the next frame, which knows the rows as shown.
#[derive(Debug, Clone, Copy, Default)]
struct Keys {
    /// Rows to move by: negative is up.
    step: i32,
    /// Enter: expand the open release.
    open: bool,
    /// Esc: step the pane back.
    close: bool,
}

/// What the screen remembers between frames. No value, no ticket (rule D7).
#[derive(Debug, Clone, Default)]
pub(crate) struct State {
    /// The release whose side pane is open, and whether it is expanded ([`side_pane`]). Nothing
    /// is open until a row is picked (the mock's closed list).
    pane: Pane<RowKey>,
    /// The release and revision drawn last frame: what a revealed value must match.
    shown: Option<(ReleaseRef, i64)>,
    tab: Tab,
    /// What the last run left, until dismissed.
    banner: Option<Banner>,
    /// The context the selection was made in.
    context: Option<ContextId>,
    keys: Keys,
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

    /// Takes a key of the keymap's `Scope::Kinds`; the next frame applies it to the rows as shown.
    pub(crate) fn key(&mut self, key: crate::keymap::Action) {
        use crate::keymap::Action;
        match key {
            Action::Up => self.keys.step -= 1,
            Action::Down => self.keys.step += 1,
            Action::Open => self.keys.open = true,
            Action::CloseDetail => self.keys.close = true,
            Action::FocusFilter
            | Action::OpenPalette
            | Action::OpenKeymap
            | Action::ToggleTheme
            | Action::SwitchContext(_)
            | Action::Go(_)
            | Action::OpenLogs
            | Action::ShowYaml
            | Action::EditYaml
            | Action::ToggleDock
            | Action::ToggleAssistant
            | Action::Lock
            | Action::OpenSettings
            | Action::Ux(_)
            | Action::CloseEditor
            | Action::OpenShell
            | Action::DryRun
            | Action::ApplyEdit
            | Action::DeleteSelected
            | Action::Back
            | Action::Close => {}
        }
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
    top(
        ui,
        ctx,
        result,
        (
            feed.and_then(|f| f.started),
            feed.and_then(|f| f.reading_again),
        ),
        out,
    );
    ui.add_space(12.0);
    let theme = ctx.theme;
    let theme = &theme;
    let name = context_name(ctx).to_owned();
    match result {
        None => states::loading(
            ui,
            theme,
            ("Helm releases", &name),
            &list::columns(),
            feed.and_then(|f| f.started),
        ),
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
    (started, reading_again): (Option<std::time::SystemTime>, Option<std::time::SystemTime>),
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
        reading_again,
    };
    ctx.freshness_with(ui, result, &opts);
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
    let by_namespace = matches!(ctx.view.scope, NamespaceScope::All);
    let shown = list::Shown::of(list, ctx.filter(), by_namespace).len();
    let spec = FilterSpec {
        noun: "releases",
        shown,
        total: list.rows.len() + list.unreadable.len(),
        by_namespace,
        hint: Some(if by_namespace {
            "Filter by release, chart or namespace"
        } else {
            "Filter by release or chart"
        }),
        to_rows: true,
    };
    if ctx.filter_field(ui, &spec) {
        state.keys.step += 1;
    }
    split(ui, ctx, state, (list, missing), feeds, out);
}

/// The list alone, or the list with the release's side pane beside it, or the pane alone.
fn split(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    (list, missing): (&ReleaseList, Option<&[String]>),
    feeds: &Feeds<'_>,
    out: &mut Vec<Request>,
) {
    let by_namespace = matches!(ctx.view.scope, NamespaceScope::All);
    let filter = ctx.filter().to_owned();
    let shown = list::Shown::of(list, &filter, by_namespace);
    // The keys move over the rows the filter shows.
    apply_keys(state, &shown.rows);
    // A release that is gone (uninstalled, or the list read again without it) closes its pane.
    // One the filter hides stays open (as on Pods).
    state.pane.close_if(|(ns, name)| {
        !list
            .rows
            .iter()
            .any(|r| &r.namespace == ns && &r.name == name)
    });
    let current = current_row(state, &list.rows);
    state.shown = current.and_then(|row| {
        let context = ctx.view.current?;
        Some((release_ref(context, row), row.revision))
    });
    let (Some(row), Some(context)) = (current, ctx.view.current) else {
        list_pane(ui, ctx, state, (list, &shown, missing), (None, false));
        return;
    };
    let theme = ctx.theme;
    let release = release_ref(context, row);
    let split = side_pane::begin(ui, state.pane.mode());
    split.list_ui(ui, |ui| {
        list_pane(ui, ctx, state, (list, &shown, missing), (Some(row), true));
    });
    let feed = feeds.helm_detail.as_ref().filter(|f| *f.release == release);
    let values = feeds
        .helm_values
        .filter(|v| *v.release == release && v.revision == row.revision);
    let event = split.pane_ui(ui, &theme, ("Release", "Close details"), |ui| {
        let inputs = detail::Inputs {
            row,
            release: &release,
            feed,
            values,
        };
        detail::show(ui, ctx, &inputs, &mut state.tab, out);
    });
    if let Some(event) = event {
        state.pane.apply(event);
    }
}

/// Applies the keys the keymap handed over to the rows as shown: Esc steps the pane back, Up
/// and Down move the open release (the pane follows), Enter expands it.
fn apply_keys(state: &mut State, rows: &[&ReleaseRow]) {
    let keys = std::mem::take(&mut state.keys);
    if keys.close {
        state.pane.escape();
    }
    if state.pane.is_expanded() {
        return;
    }
    if keys.step != 0 {
        let at = state.pane.key().and_then(|(ns, name)| {
            rows.iter()
                .position(|r| &r.namespace == ns && &r.name == name)
        });
        let target = list::step_index(at, keys.step, rows.len()).and_then(|i| rows.get(i));
        if let Some(row) = target {
            state.pane.select((row.namespace.clone(), row.name.clone()));
        }
    }
    if keys.open
        && let Some(key) = state.pane.key().cloned()
    {
        state.pane.expand(key);
    }
}

/// The row whose pane is open.
fn current_row<'a>(state: &State, rows: &'a [ReleaseRow]) -> Option<&'a ReleaseRow> {
    state
        .pane
        .key()
        .and_then(|(ns, name)| rows.iter().find(|r| &r.namespace == ns && &r.name == name))
}

fn release_ref(context: &ContextId, row: &ReleaseRow) -> ReleaseRef {
    ReleaseRef {
        context: context.clone(),
        namespace: row.namespace.clone(),
        name: row.name.clone(),
    }
}

/// The banner and notices above the table, then the table of the rows the filter shows, or the
/// "No releases match" card. `beside` is the open row and whether the list is narrowed by a pane.
fn list_pane(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    (list, shown, missing): (&ReleaseList, &list::Shown<'_>, Option<&[String]>),
    (current, narrowed): (Option<&ReleaseRow>, bool),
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
    // The notice names every unreadable release, whatever the filter hides.
    notices::unreadable(ui, &theme, &list.unreadable);
    if shown.is_empty() {
        let filter = ctx.filter().trim().to_owned();
        let miss = states::Miss {
            nouns: ("release", "releases"),
            filter: &filter,
            total: list.rows.len() + list.unreadable.len(),
            scope: Some(ctx.view.scope),
        };
        if states::list_no_match(ui, &theme, &miss) {
            ctx.clear_filter();
        }
        return;
    }
    let picked = list::show(ui, ctx, shown, current, narrowed);
    if let Some(row) = picked.clicked.and_then(|index| shown.rows.get(index)) {
        // A single click opens the row's pane (`picked` records it for a double click whose
        // second click lands on the pane).
        state.pane.select((row.namespace.clone(), row.name.clone()));
        side_pane::picked(ui.ctx());
    }
    if let Some(row) = picked.opened.and_then(|index| shown.rows.get(index)) {
        state.pane.expand((row.namespace.clone(), row.name.clone()));
    }
}
