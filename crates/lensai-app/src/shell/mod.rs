//! The window shell: rail (72 px), sidebar (232 px) and the main sheet with its tab bar and a
//! content slot (`.win` in `design/mock/index.html`, the design contract, rule F5).
//!
//! The shell draws and reports. It owns only what is purely about the chrome (open tabs, collapsed
//! nav groups). The app owns everything else: which context is open, the namespace scope, and the
//! watches that depend on them. The shell tells the app what the user did through [`ShellEvent`]s,
//! and the app drops or starts watches in response (rule D4).
//!
//! Screens draw into the content slot. They get a [`ContentCtx`] with the palette, the active
//! context and helpers for the two shared header widgets: [`ContentCtx::scope_chips`] and
//! [`ContentCtx::freshness_line`].

pub mod chrome;
mod empty_tabs;
mod fit;
mod freshness;
mod group_strip;
mod groups;
mod header;
mod list_filter;
mod nav_rows;
mod ops_nav;
mod protected_strip;
mod rail;
mod scope;
mod sidebar;
mod status;
mod switcher;
mod tab_fit;
mod tab_menu;
mod tab_ops;
mod tab_set;
mod tabs;
mod time;
mod views;
pub mod window_frame;

pub use fit::{CONTEXT_CHIP_CHARS, mid_fit, mid_label};
pub use freshness::{
    FreshnessOpts, FreshnessText, LineAction, LineKind, SLOW_CONNECT, freshness_line,
    freshness_text, line_action, take_refresh_request,
};
pub use header::{HeaderText, Note, ROW_HEIGHT, edge as header_edge, header_text};
pub use list_filter::request_focus as request_filter_focus;
pub use list_filter::{FilterSpec, forget_focus as forget_filter_focus, matches_any};
pub(crate) use scope::open_picker;
pub use scope::{NamespaceChoices, namespace_choices, scope_label};
pub use sidebar::{NAV_GROUPS, NOT_BUILT, NavItem, OpsScreen, Screen, server_host};
pub use status::{
    RailHealth, RailStatus, StatusAction, StatusWord, rail_status, status_right, status_word,
};
pub(crate) use switcher::open_switcher;
pub use tab_ops::TabKey;
pub use time::{ClockZone, format_day, format_hm, format_hms, format_span};
pub use views::context_views_of;

use crate::theme::{CONTEXT_COLORS, Theme};
use egui::{Color32, CornerRadius, Frame, Margin, Ui};
use lensai_core::{
    ContextDisplay, ContextId, ContextInfo, NamespaceRow, NamespaceScope, QueryResult,
};
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::time::SystemTime;

/// What the user did in the shell. The app reacts; the shell has already updated its own tabs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellEvent {
    /// A context tile was clicked, or Alt+1 to Alt+9 was pressed. The app opens it, drops the
    /// old context's watches and resets the scope.
    ContextSelected(ContextId),
    /// A namespace was picked in the scope chip. The app restarts the namespaced watches.
    ScopeChanged(NamespaceScope),
    /// A sidebar entry or a tab was selected.
    NavSelected(NavItem),
    /// A tab was closed.
    TabClosed(NavItem),
    /// The Theme item was clicked.
    ThemeToggled,
    /// The "Go to" row or the search box was clicked: the app opens the palette.
    PaletteRequested,
    /// The terminal icon in the tab bar was clicked: show or hide the dock.
    DockToggled,
    /// The Assistant item (rail) or icon (tab bar) was clicked: show or hide the panel.
    AssistantToggled,
    /// The Settings item in the rail was clicked.
    SettingsRequested,
    /// Refresh or Reconnect was asked for (a freshness line's button, the status bar, F5): the app
    /// restarts the open context's watches (UXR-F1, F3).
    Reconnect,
}

impl ShellEvent {
    /// Whether the event is about the context that was open when it was raised. The app drops such
    /// an event when another context has been opened since: a scope, a closed tab or a refresh of
    /// one cluster is never applied to another (rule A5).
    pub fn is_about_open_context(&self) -> bool {
        match self {
            Self::ScopeChanged(_) | Self::NavSelected(_) | Self::TabClosed(_) | Self::Reconnect => {
                true
            }
            Self::ContextSelected(_)
            | Self::ThemeToggled
            | Self::PaletteRequested
            | Self::DockToggled
            | Self::AssistantToggled
            | Self::SettingsRequested => false,
        }
    }
}

/// One context as the rail, sidebar and chips draw it. The app builds these from
/// [`ContextInfo`], its [`ContextDisplay`] (names, letters and colour slot, all worked out in
/// `lensai-core`, rule C5) and the ring status it worked out with [`rail_status`].
#[derive(Debug, Clone, PartialEq)]
pub struct ContextView {
    /// The context's id.
    pub id: ContextId,
    /// The name to show: the alias, or the cluster name inside an EKS, GKE or AKS name.
    pub name: String,
    /// The kubeconfig name as written, for tooltips and the switcher.
    pub full: String,
    /// Two letters for the badge, from [`ContextView::name`] (told apart from the other listed
    /// contexts' by `lensai_core::assign_rail_labels` when built with [`context_views_of`]).
    pub short: String,
    /// The label under the rail tile (UXR-C2), from `lensai_core::assign_rail_labels`.
    pub rail: String,
    /// Its colour (from `theme::CONTEXT_COLORS`, by the slot `lensai-core` assigned).
    pub color: Color32,
    /// The second line under the name: where it runs (a region), else the API server's host and
    /// port.
    pub place: String,
    /// The API server's host and port, for the sidebar card.
    pub server_host: String,
    /// Whether it is a protected context (lock on the tile, typed confirmations later).
    pub protected: bool,
    /// The health ring and its words.
    pub status: RailStatus,
}

impl ContextView {
    /// Builds the view of a context that is the only one listed (or whose neighbours are not
    /// known): its name's preferred colour slot.
    pub fn from_info(
        _index: usize,
        info: &ContextInfo,
        protected: bool,
        status: RailStatus,
    ) -> Self {
        let display = info.display(None);
        let slot = display.color_slot;
        Self::from_display(info, display, slot, protected, status)
    }

    /// Builds a view from `display` and the colour `slot` [`lensai_core::assign_color_slots`]
    /// gave it among the listed contexts.
    pub fn from_display(
        info: &ContextInfo,
        display: ContextDisplay,
        slot: u8,
        protected: bool,
        status: RailStatus,
    ) -> Self {
        let color = CONTEXT_COLORS
            .get(usize::from(slot))
            .copied()
            .unwrap_or(Color32::GRAY);
        let server_host = server_host(&info.server);
        let rail = lensai_core::assign_rail_labels(std::slice::from_ref(&display))
            .pop()
            .map_or_else(|| display.name.clone(), |label| label.label);
        Self {
            rail,
            id: info.id.clone(),
            short: display.initials,
            place: display.secondary.unwrap_or_else(|| server_host.clone()),
            name: display.name,
            full: display.full,
            color,
            server_host,
            protected,
            status,
        }
    }
}

/// The badge letters of `name` (`staging-eu` is `SE`); worked out in `lensai-core`.
pub fn short_name(name: &str) -> String {
    lensai_core::initials(name)
}

/// What the app tells the shell each frame.
#[derive(Debug, Clone, Copy)]
pub struct ShellView<'a> {
    /// Every listed context, in order (Alt+1 is the first).
    pub contexts: &'a [ContextView],
    /// The open context.
    pub current: Option<&'a ContextId>,
    /// The namespace scope.
    pub scope: &'a NamespaceScope,
    /// The open context's namespaces, for the scope chip's list.
    pub namespaces: Option<&'a QueryResult<Vec<NamespaceRow>>>,
    /// The current time from the injected clock (rule C6).
    pub now: SystemTime,
    /// The zone times are shown in.
    pub zone: ClockZone,
}

/// What a screen gets in the content slot.
pub struct ContentCtx<'a> {
    /// The active theme (palette, radii, shadows, spacing).
    pub theme: Theme,
    /// The open screen.
    pub nav: NavItem,
    /// The shell's view of the app, as passed to [`Shell::show`].
    pub view: ShellView<'a>,
    /// The reduced-motion setting.
    pub reduce_motion: bool,
    events: &'a mut Vec<ShellEvent>,
    /// What the empty sheet asked for, applied by the shell after the content is drawn.
    tab_actions: Vec<tabs::TabAction>,
    /// The closed tabs, for the empty sheet (`None` while a tab is open).
    closed: Option<Vec<NavItem>>,
    /// The header row's room not yet taken, once the content slot has drawn the row
    /// ([`ContentCtx::open_header`]); the freshness state and the filter go there.
    header: Cell<Option<egui::Rect>>,
    /// The freshness state drawn in the header row, for its bottom edge.
    header_kind: Cell<Option<LineKind>>,
    /// The list filter's text for this context and screen; the shell keeps it between frames.
    filter: String,
    /// When the rows of the list the screen is about to draw were read, while they are read
    /// again ([`ContentCtx::set_reading_again`]).
    reading_again: Cell<Option<SystemTime>>,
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

    /// Draws the context chip and the namespace scope chip. A pick becomes a
    /// [`ShellEvent::ScopeChanged`].
    pub fn scope_chips(&mut self, ui: &mut Ui) {
        let picked = scope::scope_chips(
            ui,
            &self.theme.palette,
            self.context(),
            self.view.scope,
            self.view.namespaces,
        );
        if let Some(scope) = picked {
            self.events.push(ShellEvent::ScopeChanged(scope));
        }
    }

    /// Hands the screen the header row's room right of the title and chips. The screen's first
    /// freshness call draws its state there, and its filter goes left of it.
    pub fn open_header(&self, free: egui::Rect) {
        self.header.set(Some(free));
        self.header_kind.set(None);
    }

    /// The freshness state the header row shows, for the style of its bottom edge; `None` when
    /// the screen drew none there.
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

    /// Draws the list filter in the header row, left of the freshness state, or at the top of the
    /// list when the row has no room. Returns true when `↓` or `Enter` moved from the field to
    /// the rows ([`FilterSpec::to_rows`]): the screen then steps its selection down one row.
    pub fn filter_field(&mut self, ui: &mut Ui, spec: &FilterSpec<'_>) -> bool {
        let id = egui::Id::new(("list-filter", self.nav));
        let free = self.header.get();
        let (right, down) = list_filter::show(ui, &self.theme, free, (id, &mut self.filter), spec);
        if let (Some(free), Some(right)) = (free, right) {
            self.header.set(Some(egui::Rect::from_min_max(
                egui::pos2(right, free.top()),
                free.max,
            )));
        }
        down
    }

    /// The freshness state in the header row on the first call while the row has room, else the
    /// full line where the screen is. The other freshness methods fill `opts` in and call this.
    #[expect(clippy::float_arithmetic, reason = "layout in points (rule A8)")]
    pub fn freshness_with<T>(
        &self,
        ui: &mut Ui,
        result: Option<&QueryResult<T>>,
        opts: &FreshnessOpts<'_>,
    ) {
        let palette = &self.theme.palette;
        match self.header.get() {
            Some(free) if self.header_kind.get().is_none() => {
                let text = header::header_text(result, opts);
                let name = freshness_text(result, opts).full();
                let left = header::draw_state(ui, palette, free, &text, &name);
                let rest = egui::Rect::from_min_max(
                    free.min,
                    egui::pos2((left - 12.0).max(free.left()), free.bottom()),
                );
                self.header.set(Some(rest));
                self.header_kind.set(Some(text.kind));
                if let Some(note) = &text.note {
                    header::draw_note(ui, palette, note);
                }
            }
            Some(_) | None => {
                freshness_line(ui, palette, result, opts);
            }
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
        self.named_list_freshness_line(ui, result, &what, connecting_since);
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
        let opts = FreshnessOpts {
            now: self.view.now,
            zone: self.view.zone,
            what,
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

/// The shell's own state: open tabs and collapsed groups.
#[derive(Debug, Clone)]
pub struct Shell {
    tabs: tab_set::TabSet,
    /// The tab sets of the other contexts opened this session (UXR-T9). Their tabs are in the
    /// strip too, in groups (Wave 21); a set with no tab is kept only for its closed history.
    sets: BTreeMap<ContextId, tab_set::TabSet>,
    /// The context `tabs` belongs to.
    context: Option<ContextId>,
    /// The order of the groups in the strip: a group is added when its context gets its first tab
    /// and leaves when its last tab closes (X1).
    order: Vec<ContextId>,
    /// The other contexts whose watches are still running; a group of any other context than the
    /// one on show is paused (X5).
    live: BTreeSet<ContextId>,
    /// When each paused context's watches were paused, for its label's tooltip.
    paused_since: BTreeMap<ContextId, SystemTime>,
    strip: tabs::Strip,
    /// A short notice under the tab bar and when it was raised (`ui` time, seconds).
    notice: Option<(&'static str, f64)>,
    /// The screen on show: the active tab's, else the last one shown.
    current: NavItem,
    collapsed: BTreeSet<&'static str>,
    reduce_motion: bool,
    /// The number the Problems entry shows, as `Api::problems` counted it.
    problems: ProblemsBadge,
    /// Whether the terminal dock is shown, for the pressed look of the tab bar's icon.
    dock_open: bool,
    assistant_open: bool,
    /// The sidebar is collapsed to icons (Ctrl+B, Wave 19 U21).
    sidebar: chrome::SidebarLayout,
    /// The list filters' text, per context and screen (the mock's `lfKey`): a filter never shows
    /// on another tab or in another context.
    filters: BTreeMap<(ContextId, NavItem), String>,
}

/// What the Problems entry's badge is: absent, a shimmer pill while the count is not read yet
/// (Wave 18: never a 0), or the engine's count.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProblemsBadge {
    /// No badge: no answer to count, or none to show.
    Nothing,
    /// The count has not been read yet.
    Reading,
    /// The engine's count.
    Count(usize),
}

impl Default for Shell {
    fn default() -> Self {
        Self::new()
    }
}

impl Shell {
    /// A shell with the Namespaces and Pods tabs open, Namespaces selected.
    pub fn new() -> Self {
        Self {
            tabs: tab_set::TabSet::of(&[NavItem::Namespaces, NavItem::Pods]),
            sets: BTreeMap::new(),
            context: None,
            order: Vec::new(),
            live: BTreeSet::new(),
            paused_since: BTreeMap::new(),
            strip: tabs::Strip::default(),
            notice: None,
            current: NavItem::Namespaces,
            collapsed: BTreeSet::new(),
            reduce_motion: false,
            problems: ProblemsBadge::Nothing,
            dock_open: false,
            assistant_open: false,
            sidebar: chrome::SidebarLayout::Full,
            filters: BTreeMap::new(),
        }
    }

    /// Opens `item` as a tab and selects it, as clicking its sidebar entry does but without the
    /// event (the caller is the one that asked, and already knows).
    pub fn go(&mut self, item: NavItem) {
        self.navigate(item, false);
    }

    /// Says whether the Problems count has not been read yet; the entry then shows a shimmer pill
    /// (Wave 18), never a 0.
    pub fn set_problems_reading(&mut self, reading: bool) {
        if reading {
            self.problems = ProblemsBadge::Reading;
        } else if self.problems == ProblemsBadge::Reading {
            self.problems = ProblemsBadge::Nothing;
        }
    }

    /// Sets the number the Problems entry shows: the engine's count of problems, or `None` when
    /// there is no complete answer to count (rule C5: the shell never counts anything).
    pub fn set_problem_count(&mut self, count: Option<usize>) {
        self.problems = count.map_or(ProblemsBadge::Nothing, ProblemsBadge::Count);
    }

    /// Whether the sidebar is collapsed to icons (Ctrl+B or its Collapse button).
    pub fn sidebar_icons(&self) -> bool {
        self.sidebar == chrome::SidebarLayout::Icons
    }

    /// Tells the tab bar whether the terminal dock is shown: its icon is drawn pressed.
    pub fn set_dock_open(&mut self, open: bool) {
        self.dock_open = open;
    }

    /// Tells the shell whether the assistant panel is shown, for the tab-bar icon's pressed look.
    pub fn set_assistant_open(&mut self, open: bool) {
        self.assistant_open = open;
    }

    /// The selected screen.
    pub fn current(&self) -> NavItem {
        self.current
    }

    /// The open tabs, in order.
    pub fn tabs(&self) -> Vec<NavItem> {
        self.tabs.items()
    }

    /// Whether a tab is open (the last one can be closed, UXR-T1).
    pub fn has_tab(&self) -> bool {
        self.tabs.active().is_some()
    }

    #[cfg(test)]
    pub(crate) fn with_tabs(items: &[NavItem]) -> Self {
        let mut shell = Self::new();
        shell.tabs = tab_set::TabSet::of(items);
        shell.current = items[0];
        shell
    }

    /// Stops the freshness line's moving dot (the user's reduced-motion setting).
    pub fn set_reduce_motion(&mut self, reduce: bool) {
        self.reduce_motion = reduce;
    }

    /// Draws the whole window into `ui` and returns what the user did. `content` draws the
    /// selected screen into the main sheet, below the tab bar.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        view: &ShellView<'_>,
        content: impl FnOnce(&mut Ui, &mut ContentCtx<'_>),
    ) -> Vec<ShellEvent> {
        // The frame's clock and motion choice, for every skeleton drawn below (Wave 18).
        crate::skeleton::begin_frame(ui.ctx(), view.now, self.reduce_motion);
        let theme = if ui.visuals().dark_mode {
            Theme::dark()
        } else {
            Theme::light()
        };
        let mut events = context_key_events(ui, view.contexts);
        self.sync_context(view.current, &mut events);
        self.commit_order();
        let current_view = view
            .current
            .and_then(|id| view.contexts.iter().find(|c| &c.id == id));

        egui::Panel::left("shell-rail")
            .exact_size(72.0)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(theme.palette.chrome)
                    .inner_margin(Margin {
                        top: 10,
                        bottom: 8,
                        left: 0,
                        right: 0,
                    }),
            )
            .show(ui, |ui| {
                events.extend(rail::show(ui, &theme, view.contexts, view.current));
            });

        let frame = chrome::current(ui.ctx());
        if !frame.hide_sidebar {
            self.sidebar_panel(ui, &theme, view, current_view, &frame, &mut events);
        }

        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme.palette.chrome))
            .show(ui, |ui| {
                self.main_sheet(ui, &theme, view, current_view, &mut events, content);
            });
        self.reopen_empty_context(&mut events);
        self.commit_order();
        events
    }

    /// Draws the sidebar: full width, or icons only when collapsed (Ctrl+B, U21). Home and
    /// Settings do not draw it at all (U11).
    fn sidebar_panel(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        view: &ShellView<'_>,
        current_view: Option<&ContextView>,
        frame: &chrome::Frame,
        events: &mut Vec<ShellEvent>,
    ) {
        let keep = ui.input(|i| i.modifiers.command);
        let icons = self.sidebar == chrome::SidebarLayout::Icons;
        let width = if icons {
            nav_rows::ICON_PANEL_WIDTH
        } else {
            nav_rows::FULL_PANEL_WIDTH
        };
        let mut counts: BTreeMap<NavItem, chrome::NavCount> =
            frame.counts.iter().cloned().collect();
        if let ProblemsBadge::Count(n) = self.problems {
            counts.insert(
                NavItem::Problems,
                chrome::NavCount {
                    total: None,
                    bad: n,
                    total_of: String::new(),
                    bad_of: "problems".to_owned(),
                },
            );
        }
        let state = sidebar::SidebarState {
            compact: icons,
            counts: &counts,
            problems_reading: matches!(self.problems, ProblemsBadge::Reading),
        };
        egui::Panel::left("shell-sidebar")
            .exact_size(width)
            .resizable(false)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(theme.palette.chrome)
                    .inner_margin(Margin {
                        top: 10,
                        bottom: 16,
                        left: 4,
                        right: if icons { 6 } else { 10 },
                    }),
            )
            .show(ui, |ui| {
                let actions = sidebar::show(
                    ui,
                    theme,
                    view.contexts,
                    current_view,
                    self.current,
                    &self.collapsed,
                    &state,
                );
                for action in actions {
                    self.apply_sidebar(action, keep, events);
                }
            });
    }

    fn main_sheet(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        view: &ShellView<'_>,
        current_view: Option<&ContextView>,
        events: &mut Vec<ShellEvent>,
        content: impl FnOnce(&mut Ui, &mut ContentCtx<'_>),
    ) {
        let p = &theme.palette;
        let sheet = Frame::new()
            .fill(p.sheet)
            .stroke(egui::Stroke::new(1.0, p.line))
            .shadow(theme.shadows.sh_2)
            .corner_radius(CornerRadius {
                nw: theme.radii.xl,
                ne: 0,
                sw: 0,
                se: 0,
            })
            .outer_margin(Margin {
                top: 6,
                ..Margin::ZERO
            });
        sheet.show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.spacing_mut().item_spacing.y = 0.0;
            let now = ui.input(|i| i.time);
            let mut strip = std::mem::take(&mut self.strip);
            let bar = tabs::Bar {
                groups: self.bar_groups(view),
                zone: view.zone,
                dock_open: self.dock_open,
                assistant_open: self.assistant_open,
            };
            let actions = tabs::show(ui, theme, &bar, &mut strip);
            drop(bar);
            self.strip = strip;
            self.notice = tabs::notice(ui, theme, self.notice, now);
            for routed in actions {
                self.apply_routed(routed, events, now);
            }
            if let Some(context) = current_view {
                protected_strip::show(ui, p, context);
            }
            ui.spacing_mut().item_spacing.y = theme.spacing.item_y;
            let slot = ui.available_rect_before_wrap();
            let key = self.context.clone().map(|c| (c, self.current));
            let filter = key
                .as_ref()
                .and_then(|k| self.filters.remove(k))
                .unwrap_or_default();
            let mut ctx = ContentCtx {
                theme: *theme,
                nav: self.current,
                view: *view,
                reduce_motion: self.reduce_motion,
                events,
                tab_actions: Vec::new(),
                closed: (!self.has_tab()).then(|| self.tabs.closed()),
                header: Cell::new(None),
                header_kind: Cell::new(None),
                reading_again: Cell::new(None),
                filter,
            };
            content(ui, &mut ctx);
            chrome::set_header_state(ui.ctx(), ctx.header_kind().is_some());
            let filter = std::mem::take(&mut ctx.filter);
            if let Some(key) = key
                && !filter.is_empty()
            {
                self.filters.insert(key, filter);
            }
            let actions = std::mem::take(&mut ctx.tab_actions);
            for action in actions {
                self.apply_tab(action, events, now);
            }
            // A preview tab is kept once it is used: a click in its content (UXR-T5).
            let used = ui.input(|i| {
                i.pointer.primary_clicked()
                    && i.pointer.interact_pos().is_some_and(|at| slot.contains(at))
            });
            if used && self.active_is_preview() {
                self.keep_current();
            }
        });
    }

    fn apply_sidebar(
        &mut self,
        action: sidebar::SidebarAction,
        keep: bool,
        events: &mut Vec<ShellEvent>,
    ) {
        match action {
            sidebar::SidebarAction::Open(item) => {
                self.navigate(item, keep);
                events.push(ShellEvent::NavSelected(item));
            }
            sidebar::SidebarAction::OpenPalette => events.push(ShellEvent::PaletteRequested),
            sidebar::SidebarAction::Switch(switcher::SwitcherPick::Context(id)) => {
                events.push(ShellEvent::ContextSelected(id));
            }
            sidebar::SidebarAction::Switch(switcher::SwitcherPick::Manage) => {
                events.push(ShellEvent::SettingsRequested);
            }
            sidebar::SidebarAction::ToggleIcons => self.sidebar = self.sidebar.toggled(),
            sidebar::SidebarAction::ToggleGroup(group) => {
                if !self.collapsed.remove(group) {
                    self.collapsed.insert(group);
                }
            }
        }
    }
}

/// Alt+1 to Alt+9 switch to the first to ninth context. The keys are in [`crate::keymap`]; the
/// shell asks it which of its bindings were pressed and turns each into an event.
fn context_key_events(ui: &Ui, contexts: &[ContextView]) -> Vec<ShellEvent> {
    crate::keymap::take(ui.ctx(), &[crate::keymap::Scope::Contexts])
        .into_iter()
        .filter_map(|action| {
            let crate::keymap::Action::SwitchContext(index) = action else {
                return None;
            };
            let context = contexts.get(usize::from(index))?;
            Some(ShellEvent::ContextSelected(context.id.clone()))
        })
        .collect()
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_groups;
#[cfg(test)]
mod tests_tabs;
#[cfg(test)]
mod tests_w19;
