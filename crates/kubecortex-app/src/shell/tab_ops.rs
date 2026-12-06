//! What the shell does with its tabs (UXR-T1 to T9): the tab bar's actions, the tab keys, the
//! sidebar's navigation, and one tab set per context (T9). The rules are [`TabSet`]'s; this turns
//! what changed into [`ShellEvent`]s for the app.

use super::sidebar::NavItem;
use super::tab_set::{Closing, TabId, TabSet};
use super::tabs::TabAction;
use super::{Shell, ShellEvent};
use kubecortex_core::ContextId;

/// A tab key (`Ctrl+W` and the rest, in [`crate::keymap`]), as the shell applies it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TabKey {
    /// `Ctrl+W`, `Ctrl+F4`: close the active tab.
    Close,
    /// `Ctrl+Shift+T`: reopen the last closed tab.
    Reopen,
    /// `Ctrl+Tab`, `Ctrl+PgDn`.
    Next,
    /// `Ctrl+Shift+Tab`, `Ctrl+PgUp`.
    Previous,
    /// `Ctrl+1` to `Ctrl+8`: the tab at this place (0 is the first).
    Pick(u8),
    /// `Ctrl+9`: the last tab.
    Last,
    /// `Ctrl+Shift+PgUp`: move the active tab left.
    MoveLeft,
    /// `Ctrl+Shift+PgDn`: move the active tab right.
    MoveRight,
    /// `Ctrl+B`: collapse the sidebar to icons, or show its labels again (Wave 19 U21).
    ToggleSidebar,
}

/// How long a tab-bar notice ("Pinned: unpin to close") stays, in seconds.
pub(super) const NOTICE_SECONDS: f64 = 3.0;

impl Shell {
    /// Opens `item` from navigation: an open tab is selected; otherwise it replaces the preview
    /// tab or is added (T5). `keep` is Ctrl+click: a kept tab.
    pub(super) fn navigate(&mut self, item: NavItem, keep: bool) {
        self.tabs.navigate(item, keep);
        self.current = item;
    }

    /// Keeps the active tab if it is a preview tab: it was used (a filter, a sort, a row).
    pub fn keep_current(&mut self) {
        if let Some(id) = self.tabs.active_id() {
            self.tabs.keep(id);
        }
    }

    /// Whether the active tab is a preview tab.
    pub(super) fn active_is_preview(&self) -> bool {
        self.tabs
            .active_id()
            .and_then(|id| self.tabs.get(id))
            .is_some_and(|t| t.preview)
    }

    /// Applies a tab key and returns what the app must know.
    pub fn tab_key(&mut self, key: TabKey, now: f64) -> Vec<ShellEvent> {
        let mut events = Vec::new();
        match key {
            TabKey::Close => {
                if let Some(id) = self.tabs.active_id() {
                    let closing = self.tabs.close(id);
                    self.closed(closing, &mut events, now);
                }
            }
            TabKey::Reopen => self.reopen(None, &mut events),
            TabKey::Next => self.selected(|t| t.cycle(true), &mut events),
            TabKey::Previous => self.selected(|t| t.cycle(false), &mut events),
            TabKey::Pick(index) => {
                self.selected(|t| t.select_index(usize::from(index)), &mut events);
            }
            TabKey::Last => self.selected(TabSet::select_last, &mut events),
            TabKey::MoveLeft => {
                self.tabs.move_active(false);
            }
            TabKey::MoveRight => {
                self.tabs.move_active(true);
            }
            TabKey::ToggleSidebar => self.sidebar = self.sidebar.toggled(),
        }
        events
    }

    /// Applies an action of the tab bar, its menus or the empty sheet.
    pub(super) fn apply_tab(&mut self, action: TabAction, events: &mut Vec<ShellEvent>, now: f64) {
        match action {
            TabAction::Select(id) => {
                if self.tabs.select(id) {
                    self.current = id.item;
                    events.push(ShellEvent::NavSelected(id.item));
                }
            }
            TabAction::Go(item) => {
                self.navigate(item, false);
                events.push(ShellEvent::NavSelected(item));
            }
            TabAction::OpenPalette => events.push(ShellEvent::PaletteRequested),
            TabAction::Dock => events.push(ShellEvent::DockToggled),
            TabAction::Assistant => events.push(ShellEvent::AssistantToggled),
            TabAction::Close(item) => {
                let closing = self.tabs.close(item);
                self.closed(closing, events, now);
            }
            TabAction::CloseOthers(item) => {
                let was = self.tabs.active_id();
                let closing = self.tabs.close_others(item);
                self.after_bulk(was, closing, events, now);
            }
            TabAction::CloseRight(item) => {
                let was = self.tabs.active_id();
                let closing = self.tabs.close_right(item);
                self.after_bulk(was, closing, events, now);
            }
            TabAction::CloseAll | TabAction::CloseGroup => {
                let closing = self.tabs.close_all();
                self.closed(closing, events, now);
            }
            // Already on show: the app may still have Settings over it, and closes that.
            TabAction::ShowGroup => {
                events.extend(self.context.clone().map(ShellEvent::ContextSelected));
            }
            TabAction::TogglePin(item) => {
                self.tabs.toggle_pin(item);
            }
            TabAction::Keep(item) => {
                self.tabs.keep(item);
            }
            TabAction::Reopen(item) => self.reopen(item, events),
            TabAction::Move { from, to } => {
                self.tabs.move_to(from, to);
            }
        }
    }

    /// A bulk close that may have selected another tab before closing (Close others selects the
    /// tab it was opened on).
    fn after_bulk(
        &mut self,
        was: Option<TabId>,
        closing: Closing,
        events: &mut Vec<ShellEvent>,
        now: f64,
    ) {
        let active = self.tabs.active_id();
        self.closed(closing, events, now);
        if active != was
            && let Some(id) = active
            && self.tabs.active_id() == Some(id)
        {
            self.current = id.item;
            events.push(ShellEvent::NavSelected(id.item));
        }
    }

    /// Reports what a close did: the closed tabs, then the tab that took the active one's place.
    fn closed(&mut self, closing: Closing, events: &mut Vec<ShellEvent>, now: f64) {
        match closing {
            Closing::Nothing => {}
            Closing::Pinned => self.notice = Some(("Pinned: unpin to close", now)),
            Closing::Closed { closed, selected } => {
                events.extend(closed.into_iter().map(ShellEvent::TabClosed));
                if let Some(item) = selected {
                    self.current = item;
                    events.push(ShellEvent::NavSelected(item));
                }
                self.hand_over(events);
            }
        }
    }

    fn reopen(&mut self, id: Option<TabId>, events: &mut Vec<ShellEvent>) {
        if let Some(item) = self.tabs.reopen(id) {
            self.current = item;
            events.push(ShellEvent::NavSelected(item));
        }
    }

    /// Runs a selection change and reports the newly active tab.
    fn selected(
        &mut self,
        change: impl FnOnce(&mut TabSet) -> Option<NavItem>,
        events: &mut Vec<ShellEvent>,
    ) {
        let was = self.tabs.active_id();
        if let Some(item) = change(&mut self.tabs)
            && self.tabs.active_id() != was
        {
            self.current = item;
            events.push(ShellEvent::NavSelected(item));
        }
    }

    /// The app opened `context`: its tabs are on show from now on, so a screen the app opens in
    /// the same frame opens among them.
    pub fn follow(&mut self, context: &ContextId) {
        // The app has already dropped what it showed of the old context; it needs no event.
        self.sync_context(Some(context), &mut Vec::new());
        self.commit_order();
    }

    /// Swaps in the tab set of the context the app now shows (T9, Wave 21 X3). A context with
    /// tabs gets them back, at the tab it last used. One with none opens its Overview in a new
    /// group. The tabs open before any context was opened go to the first one, so the screen
    /// does not jump.
    pub(super) fn sync_context(
        &mut self,
        current: Option<&ContextId>,
        events: &mut Vec<ShellEvent>,
    ) {
        if self.context.as_ref() == current {
            return;
        }
        let old = std::mem::replace(&mut self.tabs, TabSet::of(&[]));
        let old_context = self.context.take();
        let stashed = current.and_then(|id| self.sets.remove(id));
        let next = match stashed {
            Some(set) if !set.is_empty() => set,
            _ if old_context.is_none() && !old.is_empty() => old.fresh_copy(),
            Some(mut history) => {
                history.navigate(NavItem::Overview, true);
                history
            }
            None => TabSet::of(&[NavItem::Overview]),
        };
        if let Some(id) = old_context {
            self.sets.insert(id, old);
        }
        self.tabs = next;
        self.context = current.cloned();
        self.strip.filter.clear();
        if let Some(item) = self.tabs.active()
            && item != self.current
        {
            self.current = item;
            events.push(ShellEvent::NavSelected(item));
        }
    }
}
