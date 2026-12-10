//! The Secrets screen (`SCREENS.secrets` and the secrets part of `kindDetail` in
//! `design/mock/index.html`): the list with its keys and sizes, the detail panel with every key's
//! size and a Reveal button, and the confirmed, time-limited reveal.
//!
//! - Values are hidden. A reveal is asked for with [`Request::Reveal`], goes through the
//!   confirmation in [`crate::confirm`] (destructive style, typed name on protected contexts)
//!   and comes back only as a [`RevealView`] for the frame. This screen's state holds no value,
//!   no ticket and nothing that prints one (rule D7); it is `Clone` and `Debug` like the others.
//! - It says what the result is in words, never an empty table pretending zero (rule A1):
//!   connecting, forbidden, partial (naming what is missing), unsupported, failed, empty.
//! - Rows come from `kubecortex-api` as given. The screen sorts them by `CellKey` and the header's
//!   list filter matches name, type and namespace, never key names or values (Wave 15); it works
//!   nothing else out (rule C5). The mock's "Used by" fact and its "14 secrets" count are
//!   left out: no engine source for the first, and the freshness line already counts the rows.
//! - Keys: the keymap's `Scope::Kinds` (rows, open, filter, Esc), as on the generic lists. `↓`
//!   or `Enter` in the filter moves to the rows.
//! - A selection, an open panel and a value belong to the context they were made in.

mod certs;
mod detail;
mod list;

#[cfg(test)]
mod rig;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_filter;
#[cfg(test)]
mod tests_leaks;

use super::side_pane::{self, Pane};
use super::states::{self, Body};
use super::table::{self, Sort};
use super::{Feeds, Request, context_name, scope_words};
use crate::confirm::RevealView;
use crate::shell::{ContentCtx, FilterSpec};
use egui::{Id, Ui, vec2};
use kubecortex_core::{ContextId, ObjectRef, ResourceKind, SecretRow};

/// A secret, named by where it lives. The context is part of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Key {
    context: ContextId,
    namespace: String,
    name: String,
}

impl Key {
    fn of(context: &ContextId, row: &SecretRow) -> Self {
        Self {
            context: context.clone(),
            namespace: row.namespace.clone(),
            name: row.name.clone(),
        }
    }

    fn is(&self, row: &SecretRow) -> bool {
        self.namespace == row.namespace && self.name == row.name
    }

    /// The Secret this key names, for a reveal.
    pub(super) fn object(&self) -> ObjectRef {
        ObjectRef {
            context: self.context.clone(),
            namespace: Some(self.namespace.clone()),
            kind: ResourceKind::Secret,
            name: self.name.clone(),
        }
    }
}

/// What the screen shows: every Secret, or the certificates of the TLS ones (Wave 39b).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum View {
    /// The Secrets list.
    #[default]
    All,
    /// The Certificates view.
    Certificates,
}

/// What the screen remembers between frames. No value, no ticket (rule D7).
#[derive(Debug, Clone)]
pub(crate) struct State {
    view: View,
    sort: Sort,
    selected: Option<Key>,
    /// The secret whose side pane is open, and whether it is expanded.
    pane: Pane<Key>,
    /// Net Up and Down presses since the list was last drawn.
    step: i32,
    open: bool,
    close_detail: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            view: View::default(),
            sort: Sort {
                column: list::NAME,
                descending: false,
            },
            selected: None,
            pane: Pane::default(),
            step: 0,
            open: false,
            close_detail: false,
        }
    }
}

impl State {
    /// Shows `object` as the whole page (a tab of its own).
    pub(super) fn expand(&mut self, object: &ObjectRef) {
        self.selected = object.namespace.clone().map(|namespace| Key {
            context: object.context.clone(),
            namespace,
            name: object.name.clone(),
        });
        if let Some(key) = self.selected.clone() {
            self.pane.expand(key);
        }
    }

    /// The object that is the whole page, if one is.
    pub(super) fn expanded(&self) -> Option<ObjectRef> {
        let key = self.pane.key().filter(|_| self.pane.is_expanded());
        key.map(Key::object)
    }

    /// Closes the pane.
    pub(super) fn close_pane(&mut self) {
        self.pane.close();
    }

    /// Takes a key of the list scope; the list applies it when it is drawn.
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
            // The header's list filter takes `/` (`crate::shell::request_filter_focus`).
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

    /// Drops a selection or panel made in another context.
    fn enter(&mut self, current: Option<&ContextId>) {
        let stale = |key: &Option<Key>| {
            key.as_ref()
                .is_some_and(|key| Some(&key.context) != current)
        };
        if stale(&self.selected) {
            self.selected = None;
        }
        self.pane.close_if(|key| Some(&key.context) != current);
    }
}

/// Draws the screen's body: the freshness line, then the table or the state it is in.
pub(crate) fn show(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    feeds: &Feeds<'_>,
    out: &mut Vec<Request>,
) {
    state.enter(ctx.view.current);
    view_toggle(ui, ctx, state);
    if state.view == View::Certificates {
        certs::show(ui, ctx, state, feeds, out);
        return;
    }
    let feed = feeds.secrets.as_ref();
    let result = feed.and_then(|feed| feed.result);
    ctx.set_reading_again(feed.and_then(|feed| feed.reading_again));
    ctx.list_freshness_line(
        ui,
        result,
        ("secret", "secrets"),
        feed.and_then(|feed| feed.started),
    );
    ui.add_space(12.0);
    let theme = ctx.theme;
    let theme = &theme;
    let name = context_name(ctx).to_owned();
    let scope = scope_words(ctx.view.scope);
    let (name, scope) = (name.as_str(), scope.as_str());
    match states::classify(result) {
        Body::Connecting => states::loading(
            ui,
            theme,
            ("secrets", name),
            &list::columns(),
            feed.and_then(|feed| feed.started),
        ),
        Body::Forbidden(error) => states::refused(ui, ctx, "secrets", error),
        Body::Failed(error) => states::failed(ui, theme, "secrets", name, error),
        Body::Unsupported(reason) => states::unsupported(ui, theme, "secrets", reason),
        Body::Rows {
            rows,
            live,
            missing,
        } => {
            if !rows.is_empty() {
                filter_field(ui, ctx, state, rows);
            }
            if let Some(missing) = missing {
                states::partial_notice(ui, theme, "secrets", missing);
            }
            // An object's own page says what became of it, also when the list has no row.
            if !rows.is_empty() || state.pane.is_expanded() {
                body(ui, ctx, state, rows, (feeds.reveal, feeds.api), out);
            } else if missing.is_some() {
                states::empty_but_partial(ui, theme, "secrets");
            } else {
                states::empty(ui, theme, "secrets", scope, live);
            }
        }
    }
}

/// "All Secrets" and "Certificates" (the mock's `gsec` segmented control). Switching closes a
/// pane, as the mock does.
fn view_toggle(ui: &mut Ui, ctx: &ContentCtx<'_>, state: &mut State) {
    let p = ctx.theme.palette;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("Show").color(p.ink_3));
        for (view, label) in [
            (View::All, "All Secrets"),
            (View::Certificates, "Certificates"),
        ] {
            let on = state.view == view;
            let response = ui.add(egui::Button::new(label).selected(on));
            response.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::Button,
                    true,
                    on,
                    format!("Show {label}"),
                )
            });
            if response.clicked() && !on {
                state.view = view;
                state.pane.close();
                state.selected = None;
            }
        }
    });
    ui.add_space(8.0);
}

/// Whether the list spans namespaces, so the filter matches the namespace too (the Wave 14 rule).
fn by_namespace(ctx: &ContentCtx<'_>) -> bool {
    ctx.view.scope.spans_namespaces()
}

/// The list filter in the header, over a list with rows (the forbidden and empty states have
/// none). `↓` or `Enter` in it moves to the first row shown.
fn filter_field(ui: &mut Ui, ctx: &mut ContentCtx<'_>, state: &mut State, rows: &[SecretRow]) {
    let by_namespace = by_namespace(ctx);
    let shown = rows
        .iter()
        .filter(|r| list::matches(r, ctx.filter(), by_namespace))
        .count();
    let spec = FilterSpec {
        noun: "secrets",
        shown,
        total: rows.len(),
        by_namespace,
        hint: Some(if by_namespace {
            "Filter by name, type or namespace"
        } else {
            "Filter by name or type"
        }),
        to_rows: true,
    };
    if ctx.filter_field(ui, &spec) {
        state.step += 1;
    }
}

/// The table on the left and, when a row is open, the side pane on the right.
fn body(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    rows: &[SecretRow],
    (reveal, api): (RevealView<'_>, &kubecortex_api::Api),
    out: &mut Vec<Request>,
) {
    if std::mem::take(&mut state.close_detail) {
        state.pane.escape();
    }
    let open = state
        .pane
        .key()
        .cloned()
        .map(|key| (key.clone(), rows.iter().find(|r| key.is(r))));
    // A value is shown only in the panel of its own secret: closing the panel, opening another
    // one or losing the row hides it (rule D7).
    let shown_here = open.as_ref().is_some_and(|(key, row)| {
        row.is_some() && reveal.shown.is_some_and(|s| s.target == &key.object())
    });
    if reveal.shown.is_some() && !shown_here {
        out.push(Request::HideReveal);
    }
    let Some((key, row)) = open else {
        state.selected = None;
        list_pane(ui, ctx, state, rows, false);
        return;
    };
    let theme = ctx.theme;
    let split = side_pane::begin(ui, state.pane.mode());
    split.list_ui(ui, |ui| list_pane(ui, ctx, state, rows, true));
    let event = split.pane_ui(ui, &theme, ("Secret", "Close details"), |ui| {
        let Some(row) = row else {
            // The latest list does not have it: said plainly (rule A1).
            detail::gone(ui, ctx, &key);
            return;
        };
        detail::show(ui, ctx, &key, row, (reveal, api), out);
    });
    if let Some(event) = event {
        state.pane.apply(event);
    }
}

#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn list_pane(
    ui: &mut Ui,
    ctx: &mut ContentCtx<'_>,
    state: &mut State,
    rows: &[SecretRow],
    narrowed: bool,
) {
    let shown = list::visible(rows, (ctx.filter(), by_namespace(ctx)), state.sort);
    if shown.is_empty() {
        state.step = 0;
        state.open = false;
        let filter = ctx.filter().trim().to_owned();
        let miss = states::Miss {
            nouns: ("secret", "secrets"),
            filter: &filter,
            total: rows.len(),
            scope: Some(ctx.view.scope),
        };
        if states::list_no_match(ui, &ctx.theme, &miss) {
            ctx.clear_filter();
        }
        note(ui, ctx);
        return;
    }
    keys(ui, state, &shown, ctx);
    // The note under the table is reserved first: the table fills whatever height is left.
    let height = (ui.available_height() - note_height(ui)).max(0.0);
    let picked = ui
        .allocate_ui(vec2(ui.available_width(), height), |ui| {
            // All of it is the list's: the count of hidden columns is at its bottom.
            ui.set_min_height(height);
            list::show(ui, ctx, state, &shown, narrowed)
        })
        .inner;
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
    note(ui, ctx);
}

const NOTE_GAP: f32 = 10.0;
const NOTE: &str = "Values stay hidden until you reveal them, and they never go to logs or an \
                    AI tool. The filter matches name, type and namespace only, never key names \
                    or values.";

/// The line under the list (the mock's `.muted` under the Secrets table): values stay hidden,
/// and the filter never matches key names or values.
fn note(ui: &mut Ui, ctx: &ContentCtx<'_>) {
    ui.add_space(NOTE_GAP);
    let text = egui::RichText::new(NOTE).color(ctx.theme.palette.ink_3);
    ui.add(egui::Label::new(text).wrap());
}

/// The room [`note`] takes: it has more lines beside a pane.
#[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
fn note_height(ui: &Ui) -> f32 {
    let (wrap, font) = (egui::TextWrapMode::Wrap, egui::TextStyle::Body);
    let text = egui::WidgetText::from(NOTE).into_galley(ui, Some(wrap), ui.available_width(), font);
    NOTE_GAP + text.size().y + 2.0 * ui.spacing().item_spacing.y
}

/// Applies the keys the keymap handed over to the list as shown.
fn keys(ui: &mut Ui, state: &mut State, shown: &[&SecretRow], ctx: &ContentCtx<'_>) {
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
        state.selected = shown.get(target).map(|r| Key::of(current, r));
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
    let id = ui.make_persistent_id(Id::new("secrets-table"));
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
