//! Tabs from several contexts in one strip (Wave 21, X1 to X5). Each context's tabs are a
//! [`TabSet`]; the strip shows them in groups, in the order the groups were opened. The active
//! context's set is `Shell::tabs`, the others are in `Shell::sets`.
//!
//! The app owns which context is on show. A click on another group's tab or label asks for that
//! context with [`ShellEvent::ContextSelected`], as the rail does, and the shell follows the
//! app's answer (`sync_context`), so the sidebar, the switcher, the protected strip and the
//! status bar follow the tab with nothing extra.
//!
//! The calls below are the tab API of the strip: another part of the app (the top bar and the
//! right-click menus of Wave 22) opens and closes tabs on a given context through them. Each
//! returns the events the app must act on.

use super::rail::RailAction;
use super::sidebar::NavItem;
use super::tab_set::{Closing, TabSet};
use super::tabs::{GroupBar, GroupLabel, Routed, TabAction};
use super::{ContextView, Shell, ShellEvent, ShellView};
use lensai_core::ContextId;
use std::collections::{BTreeMap, BTreeSet};
use std::time::SystemTime;

impl Shell {
    /// Tells the shell which other contexts still have their watches running and when the paused
    /// ones were paused (X5). A context with tabs that is neither on show nor in `live` is
    /// paused: its label says so and nothing on its tabs reads as live. The app calls this each
    /// frame.
    pub fn set_background(
        &mut self,
        live: BTreeSet<ContextId>,
        paused_since: BTreeMap<ContextId, SystemTime>,
    ) {
        self.live = live;
        self.paused_since = paused_since;
    }

    /// Whether `context` has an open tab, on show or in the background.
    pub fn has_tabs_in(&self, context: &ContextId) -> bool {
        if self.context.as_ref() == Some(context) {
            !self.tabs.is_empty()
        } else {
            self.sets.get(context).is_some_and(|set| !set.is_empty())
        }
    }

    /// The contexts that have open tabs, in strip order.
    pub fn tab_contexts(&self) -> Vec<ContextId> {
        self.groups().into_iter().flatten().collect()
    }

    /// The tabs open on `context`, in strip order.
    pub fn tabs_in(&self, context: &ContextId) -> Vec<NavItem> {
        if self.context.as_ref() == Some(context) {
            self.tabs.items()
        } else {
            self.sets.get(context).map_or_else(Vec::new, TabSet::items)
        }
    }

    /// The tab `context` shows when it is shown: the one last used there.
    pub fn last_used_in(&self, context: &ContextId) -> Option<NavItem> {
        if self.context.as_ref() == Some(context) {
            self.tabs.active()
        } else {
            self.sets.get(context).and_then(TabSet::active)
        }
    }

    /// Shows `context` at its last used tab (clicking its tile in the rail or its group label,
    /// X3). A context with no tab gets its Overview in a new group.
    pub fn show_context(&mut self, context: &ContextId) -> Vec<ShellEvent> {
        let mut events = Vec::new();
        if self.context.as_ref() == Some(context) {
            self.reopen_empty_context_of(context, &mut events);
        } else {
            events.push(ShellEvent::ContextSelected(context.clone()));
        }
        events
    }

    /// Opens `item` in a new, kept tab of `context`'s group (Open in new tab), and shows it. The
    /// group is made when the context has none.
    pub fn open_in_new_tab(&mut self, context: &ContextId, item: NavItem) -> Vec<ShellEvent> {
        let mut events = Vec::new();
        if self.context.as_ref() == Some(context) {
            self.navigate(item, true);
            events.push(ShellEvent::NavSelected(item));
        } else {
            self.sets
                .entry(context.clone())
                .or_insert_with(|| TabSet::of(&[]))
                .navigate(item, true);
            events.push(ShellEvent::ContextSelected(context.clone()));
        }
        self.commit_order();
        events
    }

    /// Closes the other tabs of `context`'s group but the pinned ones, and shows `item`.
    pub fn close_others_in(&mut self, context: &ContextId, item: NavItem) -> Vec<ShellEvent> {
        self.run_in(context, TabAction::CloseOthers(item.into()))
    }

    /// Closes the tabs to the right of `item` in `context`'s group but the pinned ones.
    pub fn close_right_in(&mut self, context: &ContextId, item: NavItem) -> Vec<ShellEvent> {
        self.run_in(context, TabAction::CloseRight(item.into()))
    }

    /// Closes every unpinned tab of `context` (Close all its tabs). When it was on show and
    /// another group has tabs, the app is asked to show that one.
    pub fn close_context_tabs(&mut self, context: &ContextId) -> Vec<ShellEvent> {
        self.run_in(context, TabAction::CloseGroup)
    }

    /// Pins or unpins `item` in `context`'s group.
    pub fn toggle_pin_in(&mut self, context: &ContextId, item: NavItem) -> Vec<ShellEvent> {
        self.run_in(context, TabAction::TogglePin(item.into()))
    }

    /// Carries out what the rail asked for.
    pub(super) fn apply_rail(&mut self, action: RailAction, events: &mut Vec<ShellEvent>) {
        match action {
            RailAction::Event(event) => events.push(event),
            RailAction::OverviewTab(id) => {
                events.extend(self.open_in_new_tab(&id, NavItem::Overview));
            }
            RailAction::CloseTabs(id) => events.extend(self.close_context_tabs(&id)),
        }
    }

    fn run_in(&mut self, context: &ContextId, action: TabAction) -> Vec<ShellEvent> {
        let mut events = Vec::new();
        let routed = Routed {
            ctx: Some(context.clone()),
            action,
        };
        self.apply_routed(routed, &mut events, 0.0);
        events
    }

    /// The set of `context`'s tabs.
    fn set_of_mut(&mut self, context: &ContextId) -> Option<&mut TabSet> {
        if self.context.as_ref() == Some(context) {
            Some(&mut self.tabs)
        } else {
            self.sets.get_mut(context)
        }
    }

    /// The groups in strip order: the remembered order, then any group that has none yet.
    /// `None` is the group of tabs open before any context is.
    pub(super) fn groups(&self) -> Vec<Option<ContextId>> {
        let mut out: Vec<Option<ContextId>> = self
            .order
            .iter()
            .filter(|id| self.has_tabs_in(id))
            .cloned()
            .map(Some)
            .collect();
        let mut add = |id: Option<ContextId>| {
            if !out.contains(&id) {
                out.push(id);
            }
        };
        if !self.tabs.is_empty() {
            add(self.context.clone());
        }
        for (id, set) in &self.sets {
            if !set.is_empty() {
                add(Some(id.clone()));
            }
        }
        out
    }

    /// Remembers the groups' order, dropping the groups that have no tab left.
    pub(super) fn commit_order(&mut self) {
        self.order = self.groups().into_iter().flatten().collect();
    }

    /// What the strip draws: a group per context with open tabs.
    pub(super) fn bar_groups<'a>(&'a self, view: &ShellView<'_>) -> Vec<GroupBar<'a>> {
        self.groups()
            .into_iter()
            .filter_map(|ctx| {
                let active = ctx == self.context;
                let set = if active {
                    &self.tabs
                } else {
                    ctx.as_ref().and_then(|id| self.sets.get(id))?
                };
                let paused = !active && ctx.as_ref().is_some_and(|id| !self.live.contains(id));
                let paused_since = ctx
                    .as_ref()
                    .filter(|_| paused)
                    .and_then(|id| self.paused_since.get(id).copied());
                Some(GroupBar {
                    label: ctx.as_ref().map(|id| label_of(id, view.contexts)),
                    paused,
                    paused_since,
                    tabs: set.tabs(),
                    selected: if active { set.active_id() } else { None },
                    can_reopen: !set.closed().is_empty(),
                    ctx,
                    active,
                })
            })
            .collect()
    }

    /// Applies an action of the strip made in the group of `routed.ctx`.
    pub(super) fn apply_routed(&mut self, routed: Routed, events: &mut Vec<ShellEvent>, now: f64) {
        let Routed { ctx, action } = routed;
        match ctx {
            Some(id) if self.context.as_ref() != Some(&id) => {
                self.apply_in_background(&id, action, events, now);
            }
            Some(_) | None => self.apply_tab(action, events, now),
        }
        self.commit_order();
    }

    /// An action on a group that is not on show. Selecting a tab or the label asks the app for
    /// that context; the closes and the pin change the group's set and nothing else.
    fn apply_in_background(
        &mut self,
        id: &ContextId,
        action: TabAction,
        events: &mut Vec<ShellEvent>,
        now: f64,
    ) {
        let show = ShellEvent::ContextSelected(id.clone());
        match action {
            TabAction::Select(item) => {
                if self.set_of_mut(id).is_some_and(|set| set.select(item)) {
                    events.push(show);
                }
            }
            TabAction::ShowGroup => events.push(show),
            TabAction::Close(item) => {
                let closing = self.set_of_mut(id).map(|set| set.close(item));
                if matches!(closing, Some(Closing::Pinned)) {
                    self.notice = Some(("Pinned: unpin to close", now));
                }
            }
            TabAction::CloseOthers(item) => {
                if let Some(set) = self.set_of_mut(id) {
                    set.close_others(item);
                }
            }
            TabAction::CloseRight(item) => {
                if let Some(set) = self.set_of_mut(id) {
                    set.close_right(item);
                }
            }
            TabAction::CloseAll | TabAction::CloseGroup => {
                if let Some(set) = self.set_of_mut(id) {
                    set.close_all();
                }
            }
            TabAction::TogglePin(item) => {
                if let Some(set) = self.set_of_mut(id) {
                    set.toggle_pin(item);
                }
            }
            TabAction::Keep(item) => {
                if let Some(set) = self.set_of_mut(id) {
                    set.keep(item);
                }
            }
            TabAction::Reopen(item) => {
                if self
                    .set_of_mut(id)
                    .is_some_and(|set| set.reopen(item).is_some())
                {
                    events.push(show);
                }
            }
            TabAction::Move { from, to } => {
                if let Some(set) = self.set_of_mut(id) {
                    set.move_to(from, to);
                }
            }
            // These do not belong to a group: they are applied where the tab bar's own are.
            TabAction::OpenPalette | TabAction::Dock | TabAction::Assistant | TabAction::Go(_) => {
                self.apply_tab(action, events, now);
            }
        }
    }

    /// When the context on show has no tab and the app was asked to show it again (its tile, its
    /// label, Alt+N), opens its Overview in a new group (X3).
    pub(super) fn reopen_empty_context(&mut self, events: &mut Vec<ShellEvent>) {
        let asked: Vec<ContextId> = events
            .iter()
            .filter_map(|e| match e {
                ShellEvent::ContextSelected(id) => Some(id.clone()),
                ShellEvent::ScopeChanged(_)
                | ShellEvent::NavSelected(_)
                | ShellEvent::TabClosed(_)
                | ShellEvent::ThemeToggled
                | ShellEvent::PaletteRequested
                | ShellEvent::DockToggled
                | ShellEvent::AssistantToggled
                | ShellEvent::SettingsRequested
                | ShellEvent::Reconnect => None,
            })
            .collect();
        for id in asked {
            if self.context.as_ref() == Some(&id) {
                self.reopen_empty_context_of(&id, events);
            }
        }
    }

    fn reopen_empty_context_of(&mut self, id: &ContextId, events: &mut Vec<ShellEvent>) {
        if self.context.as_ref() == Some(id) && self.tabs.is_empty() {
            self.navigate(NavItem::Overview, true);
            events.push(ShellEvent::NavSelected(NavItem::Overview));
        }
    }

    /// After the active group lost its last tab: asks for the first other group's context, so
    /// closing a context's last tab shows another context rather than an empty sheet. With no
    /// other group, the empty sheet stays (UXR-T1).
    pub(super) fn hand_over(&mut self, events: &mut Vec<ShellEvent>) {
        if self.context.is_none() || !self.tabs.is_empty() {
            return;
        }
        let next = self
            .groups()
            .into_iter()
            .flatten()
            .find(|id| Some(id) != self.context.as_ref());
        if let Some(id) = next {
            events.push(ShellEvent::ContextSelected(id));
        }
    }
}

/// The label of `id`'s group: from its view, else its id as written.
fn label_of(id: &ContextId, contexts: &[ContextView]) -> GroupLabel {
    contexts.iter().find(|c| &c.id == id).map_or_else(
        || GroupLabel {
            name: id.0.clone(),
            full: id.0.clone(),
            color: egui::Color32::GRAY,
            protected: false,
        },
        |c| GroupLabel {
            name: c.name.clone(),
            full: c.full.clone(),
            color: c.color,
            protected: c.protected,
        },
    )
}
