//! What a screen gets to draw with: the theme, the open context, and the two widgets that go in
//! the top bar (the list filter with the namespace scope, and the freshness pill).

use super::{
    ContextView, FilterSpec, FreshnessOpts, LineKind, NavItem, ShellEvent, ShellView, bar,
    empty_tabs, freshness_line, freshness_text, header, list_filter, parts, tabs,
};
use crate::theme::Theme;
use egui::Ui;
use kubecortex_core::{NamespaceScope, QueryResult};
use std::cell::Cell;
use std::time::SystemTime;

/// What a screen gets in the content slot.
pub struct ContentCtx<'a> {
    /// The active theme (palette, radii, shadows, spacing).
    pub theme: Theme,
    /// The open screen.
    pub nav: NavItem,
    /// The shell's view of the app, as passed to [`super::Shell::show`].
    pub view: ShellView<'a>,
    /// The reduced-motion setting.
    pub reduce_motion: bool,
    pub(super) events: &'a mut Vec<ShellEvent>,
    /// What the empty sheet asked for, applied by the shell after the content is drawn.
    pub(super) tab_actions: Vec<tabs::TabAction>,
    /// The closed tabs, for the empty sheet (`None` while a tab is open).
    pub(super) closed: Option<Vec<super::tab_set::OpenTab>>,
    /// The top bar's room not yet taken: the freshness pill and the filter are drawn there, from
    /// the right, and the tabs get what is left.
    pub(super) header: Cell<Option<egui::Rect>>,
    /// The freshness state drawn in the top bar.
    pub(super) header_kind: Cell<Option<LineKind>>,
    /// The list filter's text for this context and screen; the shell keeps it between frames.
    pub(super) filter: String,
    /// When the rows of the list the screen is about to draw were read, while they are read
    /// again ([`ContentCtx::set_reading_again`]).
    pub(super) reading_again: Cell<Option<SystemTime>>,
}

impl ContentCtx<'_> {
    /// Whether a tab is open. With none, the content slot draws [`ContentCtx::empty_sheet`]
    /// instead of a screen (UXR-T1).
    pub fn has_tab(&self) -> bool {
        self.closed.is_none()
    }

    /// Draws "No open tabs" with the recently closed tabs, Go to and Reopen closed tab.
    pub fn empty_sheet(&mut self, ui: &mut Ui) {
        let closed = self.closed.clone().unwrap_or_default();
        let actions = empty_tabs::show(ui, &self.theme, &closed);
        self.tab_actions.extend(actions);
    }

    /// The open context's view, if one is open and listed.
    pub fn context(&self) -> Option<&ContextView> {
        let id = self.view.current?;
        self.view.contexts.iter().find(|c| &c.id == id)
    }

    /// The freshness state the top bar shows; `None` when the screen drew none there.
    pub fn header_kind(&self) -> Option<LineKind> {
        self.header_kind.get()
    }

    /// Asks the shell to open `item`, as its sidebar entry does (the header's linked crumb).
    pub fn go(&mut self, item: NavItem) {
        self.tab_actions.push(tabs::TabAction::Go(item));
    }

    /// The list filter's text for this context and screen.
    pub fn filter(&self) -> &str {
        &self.filter
    }

    /// Empties the list filter (the "No rows match" card's Clear filter).
    pub fn clear_filter(&mut self) {
        self.filter.clear();
    }

    /// Draws the list filter in the top bar, left of the freshness pill. Returns true when `↓` or
    /// `Enter` moved from the field to the rows ([`FilterSpec::to_rows`]): the screen then steps
    /// its selection down one row.
    pub fn filter_field(&mut self, ui: &mut Ui, spec: &FilterSpec<'_>) -> bool {
        let id = egui::Id::new(("list-filter", self.nav));
        let free = self.header.get();
        let (left, down) = list_filter::show(ui, &self.theme, free, (id, &mut self.filter), spec);
        self.take_room(left);
        down
    }

    /// The bar's room is now what is left of `left`.
    pub(super) fn take_room(&self, left: Option<f32>) {
        if let (Some(free), Some(left)) = (self.header.get(), left) {
            self.header.set(Some(bar::left_of(free, left)));
        }
    }

    /// The freshness state as the pill in the top bar on the first call, else (a second state on
    /// the same screen) the full line where the screen is. The other freshness methods fill
    /// `opts` in and call this. What does not fit the pill (a dropped watch, the reason for a
    /// failure) is a banner at the top of the screen.
    pub fn freshness_with<T>(
        &self,
        ui: &mut Ui,
        result: Option<&QueryResult<T>>,
        opts: &FreshnessOpts<'_>,
    ) {
        let palette = &self.theme.palette;
        self.tell_parts(ui, result);
        match self.header.get() {
            Some(free) if self.header_kind.get().is_none() => {
                let mut text = header::header_text(result, opts);
                let mut name = freshness_text(result, opts).full();
                if self.all_refused(result) {
                    // The card under the bar says the rest (Z6).
                    text.kind = LineKind::Part;
                    "No access".clone_into(&mut text.lead);
                    "No access. The cluster refused every namespace in scope."
                        .clone_into(&mut name);
                    text.note = None;
                }
                let left = header::draw_state(ui, palette, free, &text, &name);
                self.take_room(Some(left));
                self.header_kind.set(Some(text.kind));
                if let Some(note) = &text.note {
                    header::draw_note(ui, palette, note);
                }
            }
            Some(_) | None => {
                freshness_line(ui, palette, result, opts);
            }
        }
        // Where every list says it: under the bar, over the screen's own toolbar.
        if let Some(QueryResult::Value(snapshot)) = result
            && let Some(note) = parts::note(&snapshot.scope, opts)
        {
            let of = (self.view.current, self.view.scope);
            parts::draw(ui, &self.theme, &note, of);
        }
    }

    /// Whether every namespace of a scope of several was refused.
    fn all_refused<T>(&self, result: Option<&QueryResult<T>>) -> bool {
        match result {
            Some(QueryResult::Error(error)) => parts::all_refused(error, self.view.scope),
            Some(QueryResult::Value(_) | QueryResult::Unsupported { .. }) | None => false,
        }
    }

    /// Keeps how the namespaces of `result` differ, for its rows and the namespace field.
    fn tell_parts<T>(&self, ui: &Ui, result: Option<&QueryResult<T>>) {
        if let Some(QueryResult::Value(snapshot)) = result {
            parts::tell(ui.ctx(), &snapshot.scope, self.view.zone);
        } else if self.all_refused(result) {
            parts::tell_refused(ui.ctx(), self.view.scope);
        }
    }

    /// Draws the freshness line for `result` (`None` is connecting). `what` names what is watched
    /// ("pods"); `connecting_since` is when the app started the watch.
    pub fn freshness_line<T>(
        &self,
        ui: &mut Ui,
        result: Option<&QueryResult<T>>,
        what: &str,
        connecting_since: Option<SystemTime>,
    ) {
        let opts = FreshnessOpts {
            now: self.view.now,
            zone: self.view.zone,
            what,
            rows: "",
            connecting_since,
            reduce_motion: self.reduce_motion,
            partial_note: true,
            reading_again: self.reading_again.take(),
        };
        self.freshness_with(ui, result, &opts);
    }

    /// The freshness line of a list screen: "Live, watching 15 pods". The count is the number of
    /// rows in the result the screen holds. The partial note is left to the screen's banner.
    pub fn list_freshness_line<T>(
        &self,
        ui: &mut Ui,
        result: Option<&QueryResult<Vec<T>>>,
        (singular, plural): (&str, &str),
        connecting_since: Option<SystemTime>,
    ) {
        let what = match result {
            Some(QueryResult::Value(snapshot)) => match snapshot.value.len() {
                1 => format!("1 {singular}"),
                n => format!("{n} {plural}"),
            },
            Some(QueryResult::Unsupported { .. } | QueryResult::Error(_)) | None => {
                plural.to_owned()
            }
        };
        self.counted_freshness_line(ui, result, (&what, plural), connecting_since);
    }

    /// The freshness line of a list screen whose list is derived from several watches
    /// (Problems): `what` names the sources, as "pods, deployments, nodes and events", instead
    /// of counting rows. The partial note is left to the screen's banner.
    pub fn named_list_freshness_line<T>(
        &self,
        ui: &mut Ui,
        result: Option<&QueryResult<Vec<T>>>,
        what: &str,
        connecting_since: Option<SystemTime>,
    ) {
        self.counted_freshness_line(ui, result, (what, ""), connecting_since);
    }

    /// [`ContentCtx::named_list_freshness_line`] for a list whose `what` counts its rows ("15
    /// pods"); `rows` is their plural.
    pub fn counted_freshness_line<T>(
        &self,
        ui: &mut Ui,
        result: Option<&QueryResult<Vec<T>>>,
        (what, rows): (&str, &str),
        connecting_since: Option<SystemTime>,
    ) {
        let opts = FreshnessOpts {
            now: self.view.now,
            zone: self.view.zone,
            what,
            rows,
            connecting_since,
            reduce_motion: self.reduce_motion,
            partial_note: false,
            reading_again: self.reading_again.take(),
        };
        self.freshness_with(ui, result, &opts);
    }

    /// Tells the next list freshness line that its rows are the last read, taken at `at`, and
    /// that the app is reading again (Wave 18). Used once: the line takes it.
    pub fn set_reading_again(&self, at: Option<SystemTime>) {
        self.reading_again.set(at);
    }

    /// Asks the app to change the namespace scope, as picking it in the scope chip does.
    pub fn set_scope(&mut self, scope: NamespaceScope) {
        self.events.push(ShellEvent::ScopeChanged(scope));
    }
}
