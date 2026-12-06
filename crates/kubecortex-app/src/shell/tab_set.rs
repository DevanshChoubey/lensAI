//! The open tabs of one context, and the operations on them (UXR-T1 and T3 to T7 in
//! `docs/plans/ux-recheck.md`; the mock's `closeTabs`, `reopenTab`, `cycleTab`, `moveTab`,
//! `orderPinned` and the preview rule in `renderTabs`).
//!
//! - A tab is a screen, or one object opened in a tab of its own (Wave 22 Y6). Each screen and
//!   each object is open at most once.
//! - Closing the active tab selects the tab that takes its place (its right neighbour), else the
//!   one on its left. The last tab can be closed; then nothing is active.
//! - Pinned tabs sit first. Close, Close others, Close tabs to the right and Close all keep them.
//! - Navigating reuses the preview tab (at most one) instead of adding a tab. A preview tab is
//!   kept once it is used, double-clicked or pinned.
//! - Closed tabs go on a stack of [`CLOSED_KEPT`], and Ctrl+Shift+T reopens the last one where it
//!   was.
//!
//! Nothing here draws; the shell applies these and reports what changed.

use super::sidebar::NavItem;
use kubecortex_core::ObjectRef;

/// How many closed tabs are kept for Reopen closed tab (the mock's `closedTabs.slice(-20)`).
pub(crate) const CLOSED_KEPT: usize = 20;

/// Which tab: the screen it shows, and which of that screen's tabs it is. Slot 0 is the screen's
/// own tab; an object opened in a new tab has a slot of its own, never used again in this set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct TabId {
    /// The screen.
    pub(crate) item: NavItem,
    slot: u32,
}

impl From<NavItem> for TabId {
    fn from(item: NavItem) -> Self {
        Self { item, slot: 0 }
    }
}

/// One open tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OpenTab {
    /// Which tab it is.
    pub(crate) id: TabId,
    /// The object it was opened for; `None` for a screen's own tab.
    pub(crate) object: Option<ObjectRef>,
    /// Pinned: first in the strip, a pin instead of the cross, kept by the bulk closes.
    pub(crate) pinned: bool,
    /// A preview tab (italic): the next navigation replaces it.
    pub(crate) preview: bool,
}

impl OpenTab {
    /// A kept tab of the screen `item`.
    pub(crate) const fn kept(item: NavItem) -> Self {
        Self {
            id: TabId { item, slot: 0 },
            object: None,
            pinned: false,
            preview: false,
        }
    }

    /// The tab's full label: the screen's title, or the object ("Pod: api-7f9c").
    pub(crate) fn label(&self) -> String {
        self.object.as_ref().map_or_else(
            || self.id.item.title().to_owned(),
            |o| format!("{}: {}", o.kind, o.name),
        )
    }
}

/// A closed tab, for Reopen.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Closed {
    tab: OpenTab,
    at: usize,
}

/// What a close did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Closing {
    /// Nothing was closed (the tab is not open).
    Nothing,
    /// The tab is pinned: "Pinned: unpin to close".
    Pinned,
    /// Tabs were closed. `selected` is the tab that became active, when the active one closed
    /// and a tab is left.
    Closed {
        /// The tabs closed, in strip order.
        closed: Vec<NavItem>,
        /// The tab now active, when the active tab was among them and a tab is left.
        selected: Option<NavItem>,
    },
}

/// The open tabs of one context.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TabSet {
    tabs: Vec<OpenTab>,
    active: Option<TabId>,
    closed: Vec<Closed>,
    /// The slot the last object tab got.
    last_slot: u32,
}

impl TabSet {
    /// Kept tabs for `items`, the first one active.
    pub(crate) fn of(items: &[NavItem]) -> Self {
        let mut tabs: Vec<OpenTab> = Vec::new();
        for item in items {
            if !tabs.iter().any(|t| t.id.item == *item) {
                tabs.push(OpenTab::kept(*item));
            }
        }
        Self {
            active: tabs.first().map(|t| t.id),
            tabs,
            closed: Vec::new(),
            last_slot: 0,
        }
    }

    /// The same tabs with no closed-tab history: what a context opened for the first time this
    /// session starts with, so the screen does not jump on a switch (UXR-T9).
    pub(crate) fn fresh_copy(&self) -> Self {
        Self {
            tabs: self.tabs.clone(),
            active: self.active,
            closed: Vec::new(),
            last_slot: self.last_slot,
        }
    }

    /// Whether no tab is open.
    pub(crate) fn is_empty(&self) -> bool {
        self.tabs.is_empty()
    }

    /// The tabs, in strip order.
    pub(crate) fn tabs(&self) -> &[OpenTab] {
        &self.tabs
    }

    /// The screens of the tabs, in strip order.
    pub(crate) fn items(&self) -> Vec<NavItem> {
        self.tabs.iter().map(|t| t.id.item).collect()
    }

    /// The screen of the active tab, if any is open.
    pub(crate) fn active(&self) -> Option<NavItem> {
        self.active.map(|id| id.item)
    }

    /// The active tab, if any is open.
    pub(crate) fn active_id(&self) -> Option<TabId> {
        self.active
    }

    /// The screens of the closed tabs, the most recently closed last.
    pub(crate) fn closed(&self) -> Vec<NavItem> {
        self.closed.iter().map(|c| c.tab.id.item).collect()
    }

    /// The closed tabs, the most recently closed last.
    pub(crate) fn closed_tabs(&self) -> Vec<OpenTab> {
        self.closed.iter().map(|c| c.tab.clone()).collect()
    }

    fn index_of(&self, id: TabId) -> Option<usize> {
        self.tabs.iter().position(|t| t.id == id)
    }

    /// The tab `id`, if open.
    pub(crate) fn get(&self, id: impl Into<TabId>) -> Option<&OpenTab> {
        let id = id.into();
        self.tabs.iter().find(|t| t.id == id)
    }

    /// Selects an open tab. False when it is not open.
    pub(crate) fn select(&mut self, id: impl Into<TabId>) -> bool {
        let id = id.into();
        let open = self.index_of(id).is_some();
        if open {
            self.active = Some(id);
        }
        open
    }

    /// Opens `object` in a kept tab of its own on the screen `item`, or selects the tab it has.
    pub(crate) fn open_object(&mut self, item: NavItem, object: &ObjectRef) -> TabId {
        let open = self.tabs.iter().find(|t| t.object.as_ref() == Some(object));
        let id = open.map_or_else(
            || {
                self.last_slot = self.last_slot.saturating_add(1);
                TabId {
                    item,
                    slot: self.last_slot,
                }
            },
            |tab| tab.id,
        );
        if self.index_of(id).is_none() {
            self.tabs.push(OpenTab {
                id,
                object: Some(object.clone()),
                pinned: false,
                preview: false,
            });
        }
        self.active = Some(id);
        id
    }

    /// Opens `item` from the sidebar, the palette or a key. An open tab is selected. Otherwise
    /// the new tab replaces the preview tab, if there is one, or is added at the end. `keep`
    /// (Ctrl+click) adds a kept tab and leaves the preview tab alone.
    pub(crate) fn navigate(&mut self, item: NavItem, keep: bool) {
        if self.select(item) {
            if keep {
                self.keep(item);
            }
            return;
        }
        let tab = OpenTab {
            preview: !keep,
            ..OpenTab::kept(item)
        };
        let preview_at = self.tabs.iter().position(|t| t.preview);
        match (keep, preview_at) {
            (false, Some(at)) => {
                if let Some(slot) = self.tabs.get_mut(at) {
                    *slot = tab;
                }
            }
            (true, _) | (false, None) => self.tabs.push(tab),
        }
        self.active = Some(item.into());
    }

    /// Makes a preview tab a kept one (used, double-clicked). False when nothing changed.
    pub(crate) fn keep(&mut self, id: impl Into<TabId>) -> bool {
        let id = id.into();
        match self.tabs.iter_mut().find(|t| t.id == id) {
            Some(tab) if tab.preview => {
                tab.preview = false;
                true
            }
            Some(_) | None => false,
        }
    }

    /// Closes one tab. A pinned tab is not closed.
    pub(crate) fn close(&mut self, id: impl Into<TabId>) -> Closing {
        let id = id.into();
        match self.get(id) {
            None => Closing::Nothing,
            Some(tab) if tab.pinned => Closing::Pinned,
            Some(_) => self.close_many(&[id]),
        }
    }

    /// Closes every unpinned tab but `id`, and selects `id`.
    pub(crate) fn close_others(&mut self, id: impl Into<TabId>) -> Closing {
        let id = id.into();
        if !self.select(id) {
            return Closing::Nothing;
        }
        let others: Vec<TabId> = self
            .tabs
            .iter()
            .map(|t| t.id)
            .filter(|i| *i != id)
            .collect();
        self.close_many(&others)
    }

    /// Closes the unpinned tabs to the right of `id`. When the active tab is among them,
    /// `id` is selected first (the mock's `tabcloseright`).
    pub(crate) fn close_right(&mut self, id: impl Into<TabId>) -> Closing {
        let id = id.into();
        let Some(at) = self.index_of(id) else {
            return Closing::Nothing;
        };
        let right: Vec<TabId> = self
            .tabs
            .iter()
            .skip(at.saturating_add(1))
            .map(|t| t.id)
            .collect();
        if self.active.is_some_and(|a| right.contains(&a)) {
            self.active = Some(id);
        }
        self.close_many(&right)
    }

    /// Closes every unpinned tab.
    pub(crate) fn close_all(&mut self) -> Closing {
        let all: Vec<TabId> = self.tabs.iter().map(|t| t.id).collect();
        self.close_many(&all)
    }

    /// Closes the unpinned tabs among `ids` (the mock's `closeTabs`).
    fn close_many(&mut self, ids: &[TabId]) -> Closing {
        let active_at = self.active.and_then(|a| self.index_of(a));
        let kill: Vec<(usize, OpenTab)> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, t)| ids.contains(&t.id) && !t.pinned)
            .map(|(at, t)| (at, t.clone()))
            .collect();
        if kill.is_empty() {
            return Closing::Nothing;
        }
        for (at, tab) in &kill {
            self.closed.push(Closed {
                tab: tab.clone(),
                at: *at,
            });
        }
        let excess = self.closed.len().saturating_sub(CLOSED_KEPT);
        self.closed.drain(..excess);
        let gone: Vec<TabId> = kill.iter().map(|(_, t)| t.id).collect();
        self.tabs.retain(|t| !gone.contains(&t.id));
        let mut selected = None;
        if self.active.is_some_and(|a| gone.contains(&a)) {
            // The right neighbour takes the place, else the left one.
            let at = active_at
                .unwrap_or(0)
                .min(self.tabs.len().saturating_sub(1));
            self.active = self.tabs.get(at).map(|t| t.id);
            selected = self.active();
        }
        let closed = gone.iter().map(|id| id.item).collect();
        Closing::Closed { closed, selected }
    }

    /// Reopens the most recently closed tab (or the last closed `id`), where it was, and selects
    /// it. `None` when there is nothing to reopen.
    pub(crate) fn reopen(&mut self, id: Option<TabId>) -> Option<NavItem> {
        let at = match id {
            Some(id) => self.closed.iter().rposition(|c| c.tab.id == id)?,
            None => self.closed.len().checked_sub(1)?,
        };
        let Closed { tab, at } = self.closed.remove(at);
        // The object may have been opened in another tab since.
        let open = self
            .tabs
            .iter()
            .find(|t| t.id == tab.id || (t.object.is_some() && t.object == tab.object))
            .map(|t| t.id);
        let id = open.unwrap_or(tab.id);
        if open.is_none() {
            self.tabs.insert(
                at.min(self.tabs.len()),
                OpenTab {
                    preview: false,
                    ..tab
                },
            );
            self.order_pinned();
        }
        self.active = Some(id);
        Some(id.item)
    }

    /// Moves the selection to the next or previous tab, wrapping round (Ctrl+Tab, Ctrl+PgDn and back).
    pub(crate) fn cycle(&mut self, forward: bool) -> Option<NavItem> {
        let count = self.tabs.len();
        if count == 0 {
            return None;
        }
        let at = self.active.and_then(|a| self.index_of(a)).unwrap_or(0);
        let next = if forward {
            at.saturating_add(1) % count
        } else {
            at.checked_sub(1).unwrap_or(count.saturating_sub(1))
        };
        self.active = self.tabs.get(next).map(|t| t.id);
        self.active()
    }

    /// Selects the tab at `index` (Ctrl+1 is 0). `None` when there is no such tab.
    pub(crate) fn select_index(&mut self, index: usize) -> Option<NavItem> {
        self.active = Some(self.tabs.get(index)?.id);
        self.active()
    }

    /// Selects the last tab (Ctrl+9).
    pub(crate) fn select_last(&mut self) -> Option<NavItem> {
        self.active = Some(self.tabs.last()?.id);
        self.active()
    }

    /// Moves the active tab one place left or right (`Ctrl+Shift+PgUp`, `PgDn`). It never crosses
    /// between the pinned and the unpinned tabs. True when it moved.
    pub(crate) fn move_active(&mut self, right: bool) -> bool {
        let Some(at) = self.active.and_then(|a| self.index_of(a)) else {
            return false;
        };
        let to = if right {
            at.saturating_add(1)
        } else {
            match at.checked_sub(1) {
                Some(to) => to,
                None => return false,
            }
        };
        self.move_to(at, to)
    }

    /// Moves the tab at `from` to `to` (a drag), within its own group (pinned or not). True when
    /// it moved.
    pub(crate) fn move_to(&mut self, from: usize, to: usize) -> bool {
        let Some(tab) = self.tabs.get(from).cloned() else {
            return false;
        };
        let pinned = self.tabs.iter().filter(|t| t.pinned).count();
        let (low, high) = if tab.pinned {
            (0, pinned.saturating_sub(1))
        } else {
            (pinned, self.tabs.len().saturating_sub(1))
        };
        let to = to.clamp(low, high);
        if to == from {
            return false;
        }
        let moved = self.tabs.remove(from);
        self.tabs.insert(to, moved);
        true
    }

    /// Pins or unpins `id`. A pinned tab is kept and moves in front of the unpinned ones.
    pub(crate) fn toggle_pin(&mut self, id: impl Into<TabId>) -> bool {
        let id = id.into();
        let Some(tab) = self.tabs.iter_mut().find(|t| t.id == id) else {
            return false;
        };
        tab.pinned = !tab.pinned;
        tab.preview = false;
        let pinned = tab.pinned;
        self.order_pinned();
        pinned
    }

    fn order_pinned(&mut self) {
        // A stable partition: the pinned tabs first, each group in its own order.
        let (pinned, rest): (Vec<OpenTab>, Vec<OpenTab>) = std::mem::take(&mut self.tabs)
            .into_iter()
            .partition(|t| t.pinned);
        self.tabs = pinned.into_iter().chain(rest).collect();
    }
}

#[cfg(test)]
#[path = "tab_set_tests.rs"]
mod tests;
