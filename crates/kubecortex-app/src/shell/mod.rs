//! The window shell: the sidebar (232 px) and the main sheet with its tab bar and a content slot
//! (`.win` in `design/mock/index.html`, the design contract, rule F5). Wave 28 removed the cluster
//! rail: clusters are switched with the sidebar's card (and C), Alt+1 to Alt+9, Ctrl K and the
//! grouped tabs.
//!
//! The shell draws and reports. It owns only what is purely about the chrome (open tabs, collapsed
//! nav groups). The app owns everything else: which context is open, the namespace scope, and the
//! watches that depend on them. The shell tells the app what the user did through [`ShellEvent`]s,
//! and the app drops or starts watches in response (rule D4).
//!
//! Screens draw into the content slot. They get a [`ContentCtx`] with the palette, the active
//! context and helpers for the two widgets every screen shares, drawn in the top bar:
//! [`ContentCtx::filter_field`] and [`ContentCtx::freshness_line`].

mod bar;
pub mod chrome;
mod content_ctx;
mod empty_tabs;
mod fit;
mod freshness;
mod group_strip;
mod groups;
mod header;
mod list_filter;
pub mod mcp_indicator;
mod nav_rows;
mod object_tabs;
mod ops_nav;
pub(crate) mod parts;
mod protected_strip;
mod scope;
mod sidebar;
mod sidebar_links;
mod status;
mod switcher;
mod tab_fit;
mod tab_menu;
mod tab_ops;
mod tab_set;
mod tabs;
mod time;
mod tools;
mod views;
pub mod window_frame;

pub use bar::sheet;
pub(crate) use bar::{SHEET_BOTTOM, SHEET_RIGHT, round_corners};
pub use content_ctx::ContentCtx;
pub use fit::{CONTEXT_CHIP_CHARS, mid_fit, mid_label};
pub use freshness::{
    FreshnessOpts, FreshnessText, LineAction, LineKind, SLOW_CONNECT, freshness_line,
    freshness_text, line_action, take_refresh_request,
};
pub use header::{HeaderText, Note, ROW_HEIGHT, header_text};
pub use list_filter::request_focus as request_filter_focus;
pub use list_filter::{FilterSpec, matches_any};
pub use scope::{NamespaceChoices, namespace_choices, scope_label, scope_short};
pub(crate) use scope::{join_and, open_picker};
pub use sidebar::{NAV_GROUPS, NOT_BUILT, NavItem, OpsScreen, Screen, server_host};
pub use status::{
    RailHealth, RailStatus, StatusAction, StatusWord, rail_status, status_right, status_word,
};
pub(crate) use switcher::open_switcher;
pub use tab_ops::TabKey;
pub(crate) use tab_set::TabId;
pub use time::{ClockZone, format_date_time, format_day, format_hm, format_hms, format_span};
pub use views::context_views_of;

use crate::menu::ScreenPress;
use crate::theme::{CONTEXT_COLORS, Theme};
use egui::{Color32, Frame, Margin, Ui};
use kubecortex_core::{
    ContextDisplay, ContextId, ContextInfo, NamespaceRow, NamespaceScope, QueryResult,
};
use std::collections::{BTreeMap, BTreeSet};
use std::time::SystemTime;

/// What the user did in the shell. The app reacts; the shell has already updated its own tabs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellEvent {
    /// A context was picked in the switcher or the palette, or Alt+1 to Alt+9 was pressed. The app opens it, drops the
    /// old context's watches and resets the scope.
    ContextSelected(ContextId),
    /// A namespace was picked in the scope chip. The app restarts the namespaced watches.
    ScopeChanged(NamespaceScope),
    /// A sidebar entry or a tab was selected.
    NavSelected(NavItem),
    /// A tab was closed.
    TabClosed(NavItem),
    /// The Theme button at the sidebar's foot was clicked.
    ThemeToggled,
    /// The "Go to" row or the search box was clicked: the app opens the palette.
    PaletteRequested,
    /// The terminal icon in the tab bar was clicked: show or hide the dock.
    DockToggled,
    /// The Assistant icon in the top bar was clicked: show or hide the panel.
    AssistantToggled,
    /// Settings at the sidebar's foot, or the switcher's "Manage connections", was clicked.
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

/// One context as the sidebar, the switcher and the tab groups draw it. The app builds these from
/// [`ContextInfo`], its [`ContextDisplay`] (names, letters and colour slot, all worked out in
/// `kubecortex-core`, rule C5) and the ring status it worked out with [`rail_status`].
#[derive(Debug, Clone, PartialEq)]
pub struct ContextView {
    /// The context's id.
    pub id: ContextId,
    /// The name to show: the alias, or the cluster name inside an EKS, GKE or AKS name.
    pub name: String,
    /// The kubeconfig name as written, for tooltips and the switcher.
    pub full: String,
    /// Two letters for the badge, from [`ContextView::name`] (told apart from the other listed
    /// contexts' by `kubecortex_core::assign_rail_labels` when built with [`context_views_of`]).
    pub short: String,
    /// The short label `kubecortex_core::assign_rail_labels` gives it (UXR-C2), told apart from the
    /// other listed contexts'.
    pub rail: String,
    /// Its colour (from `theme::CONTEXT_COLORS`, by the slot `kubecortex-core` assigned).
    pub color: Color32,
    /// The second line under the name: where it runs (a region), else the API server's host and
    /// port.
    pub place: String,
    /// The API server's host and port, for the sidebar card.
    pub server_host: String,
    /// Whether it is a protected context (lock on the card, typed confirmations later).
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

    /// Builds a view from `display` and the colour `slot` [`kubecortex_core::assign_color_slots`]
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
        let rail = kubecortex_core::assign_rail_labels(std::slice::from_ref(&display))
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

/// The badge letters of `name` (`staging-eu` is `SE`); worked out in `kubecortex-core`.
pub fn short_name(name: &str) -> String {
    kubecortex_core::initials(name)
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

        let frame = chrome::current(ui.ctx());
        self.sidebar_panel(ui, &theme, view, current_view, &frame, &mut events);

        egui::CentralPanel::default()
            .frame(Frame::new().fill(theme.palette.chrome))
            .show(ui, |ui| {
                self.main_sheet(ui, &theme, view, current_view, &mut events, content);
            });
        self.reopen_empty_context(&mut events);
        self.commit_order();
        events
    }

    /// Draws the sidebar: full width, or icons only when collapsed (Ctrl+B, U21). Every screen draws
    /// it, Home and Settings included (PR 56 review, which replaced U11's dropped sidebar).
    fn sidebar_panel(
        &mut self,
        ui: &mut Ui,
        theme: &Theme,
        view: &ShellView<'_>,
        current_view: Option<&ContextView>,
        frame: &chrome::Frame,
        events: &mut Vec<ShellEvent>,
    ) {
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
                        // The foot keeps its own 10 px under its buttons (`.nav{padding-bottom:0}`).
                        bottom: 0,
                        // `.nav{padding:10px 10px 0 10px}`: the sidebar is the window's first
                        // column since Wave 28 (it sat beside the rail with 4 px).
                        left: if icons { 4 } else { 10 },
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
                    self.apply_sidebar(action, events);
                }
            });
    }

    fn apply_sidebar(&mut self, action: sidebar::SidebarAction, events: &mut Vec<ShellEvent>) {
        match action {
            sidebar::SidebarAction::Open(item, press) => {
                self.navigate(item, press == ScreenPress::NewTab);
                events.push(ShellEvent::NavSelected(item));
            }
            sidebar::SidebarAction::OpenPalette => events.push(ShellEvent::PaletteRequested),
            sidebar::SidebarAction::Switch(switcher::SwitcherPick::Context(id)) => {
                events.push(ShellEvent::ContextSelected(id));
            }
            sidebar::SidebarAction::Switch(switcher::SwitcherPick::Manage)
            | sidebar::SidebarAction::Foot(sidebar_links::FootAction::Settings) => {
                events.push(ShellEvent::SettingsRequested);
            }
            sidebar::SidebarAction::ToggleIcons => self.sidebar = self.sidebar.toggled(),
            sidebar::SidebarAction::Foot(sidebar_links::FootAction::Theme) => {
                events.push(ShellEvent::ThemeToggled);
            }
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
mod tests_parts;
#[cfg(test)]
mod tests_tabs;
#[cfg(test)]
mod tests_w19;
#[cfg(test)]
mod tests_w28;
