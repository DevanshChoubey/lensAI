//! The generic list and detail for the fourteen "other kinds" (`KINDS` and `kindDetail` in
//! `design/mock/index.html`): `StatefulSets` to Roles and bindings. One screen draws them all;
//! the columns are `KindList::columns()` and the rows are `KindRow`s from `kubecortex-api`.
//!
//! - Cells map to widgets by variant only ([`cell`]). The screen never compares a number or works
//!   out a state (rule C5): tones are the converter's, a column sorts by `Cell::sort_key` and the
//!   name filter is the one thing it decides.
//! - It says what the result is in words, never an empty table pretending zero (rule A1):
//!   connecting, forbidden, partial (naming what is missing), unsupported, failed, empty.
//! - The list is virtualised (rule D10) by the shared table.
//! - The detail panel shows the facts and sections of `Api::get_kind_detail`. That read is a
//!   ticket the app owns (a screen's state is `Clone`, a ticket is not): the screen asks for it
//!   with [`Request::ReadKindDetail`] and finds the answer in `Feeds::kind_detail`. A link opens
//!   its target through [`Request::Open`] when it has one.
//! - Keys: the keymap's `Scope::Kinds` (`Rows`, `Open`, `Filter`, `Esc`), applied when the list is
//!   drawn, as on Deployments and Nodes.
//! - A selection and an open detail belong to the context and list they were made in; they are
//!   dropped when either changes.

pub(in crate::screens) mod cell;
mod detail;
pub(in crate::screens) mod list;
mod words;
pub(in crate::screens) use words::nav_item;

#[cfg(test)]
pub(in crate::screens) mod rig;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_detail;
#[cfg(test)]
mod tests_wiring;

use super::metrics::object_tab::{ObjectMetricsTab, ObjectTab, Open, Subject};
use super::side_pane::{self, Pane};
use super::states::{self, Body};
use super::table::{self, Sort};
use super::{Feeds, Request, context_name, scope_words};
use crate::screens::beside_pane;
use crate::shell::{ContentCtx, FilterSpec};
use egui::{Id, Ui};
use kubecortex_core::{
    ContextId, KindDetail, KindList, KindRow, ObjectRef, QueryResult, ResourceKind,
};

/// An object of a list, named by where it lives. The context is part of it: a name in another
/// context is another object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RowKey {
    pub(super) context: ContextId,
    pub(super) kind: Option<ResourceKind>,
    pub(super) namespace: Option<String>,
    pub(super) name: String,
}

impl RowKey {
    fn of(context: &ContextId, row: &KindRow) -> Self {
        Self {
            context: context.clone(),
            kind: row.kind,
            namespace: row.namespace.clone(),
            name: row.name.clone(),
        }
    }

    /// The object this key names, for the detail read. `None` for a row with no kind.
    pub(super) fn object(&self) -> Option<ObjectRef> {
        Some(ObjectRef {
            context: self.context.clone(),
            namespace: self.namespace.clone(),
            kind: self.kind?,
            name: self.name.clone(),
        })
    }

    fn is(&self, row: &KindRow) -> bool {
        self.kind == row.kind && self.namespace == row.namespace && self.name == row.name
    }
}

/// The one-shot read of an object's detail, as the app holds it for the screen.
#[derive(Debug)]
pub(crate) struct DetailRead {
    /// What was asked for.
    pub target: ObjectRef,
    /// The answer, `None` while it is pending.
    pub result: Option<QueryResult<KindDetail>>,
    /// The ticket was lost: the runtime stopped before it answered.
    pub lost: bool,
    /// When the read was asked, for the loading label's "N s".
    pub asked: std::time::SystemTime,
}

/// What the screen remembers between frames.
#[derive(Debug, Clone)]
pub(crate) struct State {
    /// The list the rest was made for; a different list starts afresh.
    list: Option<KindList>,
    sort: Sort,
    selected: Option<RowKey>,
    /// The object whose side pane is open, and whether it is expanded.
    pane: Pane<RowKey>,
    /// Net Up and Down presses since the list was last drawn.
    step: i32,
    /// Enter was pressed: open the selected row's detail.
    open: bool,
    /// Esc was pressed: close the detail.
    close_detail: bool,
    /// Overview or Metrics in a workload's or claim's detail (Wave 17).
    tab: ObjectTab,
    /// That detail's Metrics tab.
    metrics: ObjectMetricsTab,
    /// That detail's Path tab (Wave 38).
    path: super::path_tab::PathTab,
}

impl State {
    /// Shows `object` as the whole page (a tab of its own).
    pub(super) fn expand(&mut self, list: KindList, object: &ObjectRef) {
        self.enter(list, Some(&object.context));
        self.selected = Some(RowKey {
            context: object.context.clone(),
            kind: Some(object.kind),
            namespace: object.namespace.clone(),
            name: object.name.clone(),
        });
        if let Some(key) = self.selected.clone() {
            self.pane.expand(key);
        }
    }

    /// The object that is the whole page, if one is.
    pub(super) fn expanded(&self) -> Option<ObjectRef> {
        let key = self.pane.key().filter(|_| self.pane.is_expanded());
        key.and_then(RowKey::object)
    }

    /// Closes the pane.
    pub(super) fn close_pane(&mut self) {
        self.pane.close();
    }

    /// The selected row as an object, for Edit YAML. `None` for a row with no kind.
    pub(crate) fn selected_object(&self) -> Option<ObjectRef> {
        self.selected.as_ref().and_then(RowKey::object)
    }

    /// Takes a key of this list's keymap scope. The list applies it when it is drawn, where the
    /// rows as shown are known.
    pub(crate) fn key(&mut self, key: crate::keymap::Action) {
        use crate::keymap::Action;
        // The list is not drawn behind an expanded pane, so only Esc means anything.
        if self.pane.is_expanded() && !matches!(key, Action::CloseDetail) {
            return;
        }
        match key {
            Action::Up => self.step -= 1,
            Action::Down => self.step += 1,
            Action::Open => self.open = true,
            Action::CloseDetail => self.close_detail = true,
            // The list filter in the header takes `/` (`crate::shell::request_filter_focus`).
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

    /// Starts afresh when this is another list than the one the state was made for, and drops
    /// a selection or detail made in another context.
    fn enter(&mut self, list: KindList, current: Option<&ContextId>) {
        if self.list != Some(list) {
            *self = Self {
                list: Some(list),
                ..Self::default()
            };
        }
        let stale = |key: &Option<RowKey>| {
            key.as_ref()
                .is_some_and(|key| Some(&key.context) != current)
        };
        if stale(&self.selected) {
            self.selected = None;
        }
        self.pane.close_if(|key| Some(&key.context) != current);
    }
}

impl Default for State {
    fn default() -> Self {
        Self {
            list: None,
            sort: Sort {
                column: list::NAME,
                descending: false,
            },
            selected: None,
            pane: Pane::default(),
            step: 0,
            open: false,
            close_detail: false,
            tab: ObjectTab::Overview,
            metrics: ObjectMetricsTab::default(),
            path: super::path_tab::PathTab::default(),
        }
    }
}

/// Draws the screen's body for `list`: the freshness line, then the table or the state it is in.
pub(crate) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    list: KindList,
    feeds: &Feeds<'_>,
    out: &mut Vec<Request>,
) {
    state.enter(list, ctx.view.current);
    // A feed of another list is the one the app has not replaced yet: connecting, not rows.
    let feed = feeds.kind.as_ref().filter(|(of, _)| *of == list);
    let result = feed.and_then(|(_, feed)| feed.result);
    let (singular, plural) = words::nouns(list);
    ctx.set_reading_again(feed.and_then(|(_, feed)| feed.reading_again));
    ctx.list_freshness_line(
        ui,
        result,
        (singular, plural),
        feed.and_then(|(_, feed)| feed.started),
    );
    ui.add_space(12.0);
    let theme = ctx.theme;
    let theme = &theme;
    let name = context_name(ctx).to_owned();
    let scope = if words::cluster_scoped(list) {
        "this cluster".to_owned()
    } else {
        scope_words(ctx.view.scope)
    };
    let (name, scope) = (name.as_str(), scope.as_str());
    match states::classify(result) {
        Body::Connecting => states::loading(
            ui,
            theme,
            (plural, name),
            &list::columns(list),
            feed.and_then(|(_, feed)| feed.started),
        ),
        Body::Forbidden(error) if words::cluster_scoped(list) => {
            states::forbidden(ui, theme, plural, name, scope, error);
        }
        Body::Forbidden(error) => states::refused(ui, ctx, plural, error),
        Body::Failed(error) => states::failed(ui, theme, plural, name, error),
        Body::Unsupported(reason) => states::unsupported(ui, theme, plural, reason),
        Body::Rows {
            rows,
            live,
            missing,
        } => {
            if let Some(missing) = missing {
                states::partial_notice(ui, theme, plural, missing);
            }
            // An object's own page says what became of it, also when the list has no row.
            if !rows.is_empty() || state.pane.is_expanded() {
                body(ui, ctx, state, list, rows, feeds, out);
            } else if missing.is_some() {
                states::empty_but_partial(ui, theme, plural);
            } else {
                states::empty(ui, theme, plural, scope, live);
            }
        }
    }
}

/// The filter and table on the left and, when a row is open, the side pane on the right.
fn body(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    list: KindList,
    rows: &[KindRow],
    feeds: &Feeds<'_>,
    out: &mut Vec<Request>,
) {
    // Esc steps the pane back whatever else is on screen, including a list narrowed to nothing.
    if std::mem::take(&mut state.close_detail) {
        state.pane.escape();
    }
    let Some(key) = state.pane.key().cloned() else {
        // The mock clears the selection with the pane (design/mock/NOTES.md, Object side pane).
        state.selected = None;
        if feeds.kind_detail.is_some() {
            out.push(Request::DropKindDetail);
        }
        list_pane(ui, ctx, state, (list, rows), false);
        return;
    };
    ask_for_detail(&key, feeds, out);
    let theme = ctx.theme;
    let split = side_pane::begin(ui, state.pane.mode());
    split.list_ui(ui, |ui| list_pane(ui, ctx, state, (list, rows), true));
    let label = words::nouns(list).0;
    let event = split.pane_ui(ui, &theme, (label, "Close details"), |ui| {
        let row = rows.iter().find(|r| key.is(r));
        let read = feeds
            .kind_detail
            .filter(|read| key.object().as_ref() == Some(&read.target));
        let shared: &ContentCtx<'_> = ctx;
        let (tab, tab_state, asks) = (&mut state.tab, &mut state.metrics, &mut *out);
        let path = &mut state.path;
        let created = row.and_then(|r| r.created);
        let target = key.object();
        let metrics = has_history(list)
            .then_some(())
            .and(target.clone())
            .map(move |target| {
                let draw = metrics_subject(list).map(|subject| {
                    move |ui: &mut Ui| {
                        let open = Open {
                            api: feeds.api,
                            target,
                            subject,
                            started: subject.started(created),
                            pods_now: None,
                        };
                        tab_state.show_in(ui, shared, open, asks);
                    }
                });
                (tab, draw)
            });
        match detail::show(
            ui,
            shared,
            list,
            &key,
            row,
            (read, feeds.api, path),
            metrics,
        ) {
            Some(detail::Event::Open(target)) => out.push(Request::Open(target)),
            Some(detail::Event::Edit(target)) => out.push(Request::Edit(target)),
            Some(detail::Event::Forward(target)) => out.push(Request::Forward(target)),
            Some(detail::Event::Permissions(target)) => {
                // A ServiceAccount is always namespaced; one without a namespace is not asked about.
                if target.namespace.is_some() {
                    out.push(Request::Permissions(kubecortex_core::Subject {
                        kind: kubecortex_core::SubjectKind::ServiceAccount,
                        name: target.name,
                        namespace: target.namespace,
                    }));
                }
            }
            Some(detail::Event::Compare(a)) => out.push(Request::Compare { a, b: None }),
            None => {}
        }
    });
    if let Some(event) = event {
        state.pane.apply(event);
    }
}

/// The lists whose detail has a History tab (Wave 37): the kinds the recorder watches.
fn has_history(list: KindList) -> bool {
    match list {
        KindList::StatefulSets
        | KindList::DaemonSets
        | KindList::VolumeClaims
        | KindList::Services
        | KindList::Ingresses
        | KindList::ConfigMaps => true,
        KindList::Jobs
        | KindList::CronJobs
        | KindList::NetworkPolicies
        | KindList::Autoscalers
        | KindList::Volumes
        | KindList::StorageClasses
        | KindList::ServiceAccounts
        | KindList::Roles => false,
    }
}

/// The lists whose detail has a Metrics tab (Wave 17): workloads and claims.
fn metrics_subject(list: KindList) -> Option<Subject> {
    match list {
        KindList::StatefulSets | KindList::DaemonSets => Some(Subject::Workload),
        KindList::VolumeClaims => Some(Subject::Claim),
        KindList::Jobs
        | KindList::CronJobs
        | KindList::Services
        | KindList::Ingresses
        | KindList::NetworkPolicies
        | KindList::ConfigMaps
        | KindList::Autoscalers
        | KindList::Volumes
        | KindList::StorageClasses
        | KindList::ServiceAccounts
        | KindList::Roles => None,
    }
}

/// Asks the app to read the open object's detail unless it already is (idempotent: asking again
/// before the app has acted is harmless).
fn ask_for_detail(key: &RowKey, feeds: &Feeds<'_>, out: &mut Vec<Request>) {
    let Some(object) = key.object() else {
        return;
    };
    if feeds.kind_detail.map(|read| &read.target) != Some(&object) {
        out.push(Request::ReadKindDetail(object));
    }
}

fn list_pane(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    (list, rows): (KindList, &[KindRow]),
    narrowed: bool,
) {
    let theme = ctx.theme;
    let by_namespace = list.is_namespaced() && ctx.view.scope.spans_namespaces();
    let shown = list::visible_in(rows, (ctx.filter(), by_namespace), state.sort);
    ctx.filter_field(
        ui,
        &FilterSpec {
            noun: words::nouns(list).1,
            shown: shown.len(),
            total: rows.len(),
            by_namespace,
            hint: None,
            to_rows: false,
        },
    );
    if shown.is_empty() {
        // Nothing to move over or open: the keys do not wait for rows that may come later.
        state.step = 0;
        state.open = false;
        let miss = states::Miss {
            nouns: words::nouns(list),
            filter: ctx.filter().trim(),
            total: rows.len(),
            scope: list.is_namespaced().then_some(ctx.view.scope),
        };
        if states::list_no_match(ui, &theme, &miss) {
            ctx.clear_filter();
        }
        return;
    }
    keys(ui, state, &shown, ctx);
    let mut columns = list::columns(list);
    if narrowed {
        beside_pane::fit_columns(ui, &ctx.theme, &mut columns);
    }
    let picked = list::show(ui, ctx, state, &columns, &shown);
    if let Some(column) = picked.sort {
        state.sort = state.sort.clicked(column);
    }
    if let Some(key) = picked.clicked {
        // A single click selects the row and opens its pane.
        state.selected = Some(key.clone());
        state.pane.select(key);
        side_pane::picked(ui.ctx());
    }
    if let Some(key) = picked.opened {
        state.pane.expand(key);
    }
}

/// Applies the keys the keymap handed over ([`State::key`]) to the list as shown.
fn keys(ui: &mut Ui, state: &mut State, shown: &[&KindRow], ctx: &ContentCtx<'_>) {
    let step = i64::from(std::mem::take(&mut state.step));
    let enter = std::mem::take(&mut state.open);
    let Some(current) = ctx.view.current else {
        return;
    };
    if step != 0 {
        let position = state
            .selected
            .as_ref()
            .and_then(|s| shown.iter().position(|r| s.is(r)));
        let last = shown.len().saturating_sub(1);
        let target = match position {
            None => 0,
            Some(index) => usize::try_from(
                i64::try_from(index)
                    .unwrap_or(i64::MAX)
                    .saturating_add(step)
                    .max(0),
            )
            .unwrap_or(0)
            .min(last),
        };
        state.selected = shown.get(target).map(|r| RowKey::of(current, r));
        // The pane follows the selection.
        if let Some(key) = state.selected.clone() {
            state.pane.select(key);
        }
        scroll_to(ui, target);
    }
    if enter && let Some(selected) = state.selected.clone() {
        state.pane.expand(selected);
    }
}

/// Scrolls the table so row `index` is in view.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn scroll_to(ui: &Ui, index: usize) {
    let id = ui.make_persistent_id(Id::new("kinds-table"));
    let mut scroll = egui::scroll_area::State::load(ui.ctx(), id).unwrap_or_default();
    let top = table::row_height(ui.ctx()) * f32::from(u16::try_from(index).unwrap_or(u16::MAX));
    let view = (ui.available_height() - table::HEADER_HEIGHT).max(table::row_height(ui.ctx()));
    if top < scroll.offset.y {
        scroll.offset.y = top;
    } else if top + table::row_height(ui.ctx()) > scroll.offset.y + view {
        scroll.offset.y = top + table::row_height(ui.ctx()) - view;
    }
    scroll.store(ui.ctx(), id);
}
