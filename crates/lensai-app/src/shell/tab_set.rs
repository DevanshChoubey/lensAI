//! The open tabs of one context, and the operations on them (UXR-T1 and T3 to T7 in
//! `docs/plans/ux-recheck.md`; the mock's `closeTabs`, `reopenTab`, `cycleTab`, `moveTab`,
//! `orderPinned` and the preview rule in `renderTabs`).
//!
//! - A tab is a screen. Each screen is open at most once.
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

/// How many closed tabs are kept for Reopen closed tab (the mock's `closedTabs.slice(-20)`).
pub(crate) const CLOSED_KEPT: usize = 20;

/// One open tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OpenTab {
    /// The screen.
    pub(crate) item: NavItem,
    /// Pinned: first in the strip, a pin instead of the cross, kept by the bulk closes.
    pub(crate) pinned: bool,
    /// A preview tab (italic): the next navigation replaces it.
    pub(crate) preview: bool,
}

impl OpenTab {
    const fn kept(item: NavItem) -> Self {
        Self {
            item,
            pinned: false,
            preview: false,
        }
    }
}

/// A closed tab, for Reopen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Closed {
    item: NavItem,
    pinned: bool,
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
    active: Option<NavItem>,
    closed: Vec<Closed>,
}

impl TabSet {
    /// Kept tabs for `items`, the first one active.
    pub(crate) fn of(items: &[NavItem]) -> Self {
        let mut tabs: Vec<OpenTab> = Vec::new();
        for item in items {
            if !tabs.iter().any(|t| t.item == *item) {
                tabs.push(OpenTab::kept(*item));
            }
        }
        Self {
            active: tabs.first().map(|t| t.item),
            tabs,
            closed: Vec::new(),
        }
    }

    /// The same tabs with no closed-tab history: what a context opened for the first time this
    /// session starts with, so the screen does not jump on a switch (UXR-T9).
    pub(crate) fn fresh_copy(&self) -> Self {
        Self {
            tabs: self.tabs.clone(),
            active: self.active,
            closed: Vec::new(),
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
        self.tabs.iter().map(|t| t.item).collect()
    }

    /// The active tab, if any is open.
    pub(crate) fn active(&self) -> Option<NavItem> {
        self.active
    }

    /// The closed tabs, the most recently closed last.
    pub(crate) fn closed(&self) -> Vec<NavItem> {
        self.closed.iter().map(|c| c.item).collect()
    }

    fn index_of(&self, item: NavItem) -> Option<usize> {
        self.tabs.iter().position(|t| t.item == item)
    }

    /// The tab of `item`, if open.
    pub(crate) fn get(&self, item: NavItem) -> Option<&OpenTab> {
        self.tabs.iter().find(|t| t.item == item)
    }

    /// Selects an open tab. False when it is not open.
    pub(crate) fn select(&mut self, item: NavItem) -> bool {
        let open = self.index_of(item).is_some();
        if open {
            self.active = Some(item);
        }
        open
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
            item,
            pinned: false,
            preview: !keep,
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
        self.active = Some(item);
    }

    /// Makes a preview tab a kept one (used, double-clicked). False when nothing changed.
    pub(crate) fn keep(&mut self, item: NavItem) -> bool {
        match self.tabs.iter_mut().find(|t| t.item == item) {
            Some(tab) if tab.preview => {
                tab.preview = false;
                true
            }
            Some(_) | None => false,
        }
    }

    /// Closes one tab. A pinned tab is not closed.
    pub(crate) fn close(&mut self, item: NavItem) -> Closing {
        match self.get(item) {
            None => Closing::Nothing,
            Some(tab) if tab.pinned => Closing::Pinned,
            Some(_) => self.close_many(&[item]),
        }
    }

    /// Closes every unpinned tab but `item`, and selects `item`.
    pub(crate) fn close_others(&mut self, item: NavItem) -> Closing {
        if !self.select(item) {
            return Closing::Nothing;
        }
        let others: Vec<NavItem> = self
            .tabs
            .iter()
            .map(|t| t.item)
            .filter(|i| *i != item)
            .collect();
        self.close_many(&others)
    }

    /// Closes the unpinned tabs to the right of `item`. When the active tab is among them,
    /// `item` is selected first (the mock's `tabcloseright`).
    pub(crate) fn close_right(&mut self, item: NavItem) -> Closing {
        let Some(at) = self.index_of(item) else {
            return Closing::Nothing;
        };
        let right: Vec<NavItem> = self
            .tabs
            .iter()
            .skip(at.saturating_add(1))
            .map(|t| t.item)
            .collect();
        if self.active.is_some_and(|a| right.contains(&a)) {
            self.active = Some(item);
        }
        self.close_many(&right)
    }

    /// Closes every unpinned tab.
    pub(crate) fn close_all(&mut self) -> Closing {
        let all = self.items();
        self.close_many(&all)
    }

    /// Closes the unpinned tabs among `items` (the mock's `closeTabs`).
    fn close_many(&mut self, items: &[NavItem]) -> Closing {
        let active_at = self.active.and_then(|a| self.index_of(a));
        let kill: Vec<(usize, OpenTab)> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, t)| items.contains(&t.item) && !t.pinned)
            .map(|(at, t)| (at, t.clone()))
            .collect();
        if kill.is_empty() {
            return Closing::Nothing;
        }
        for (at, tab) in &kill {
            self.closed.push(Closed {
                item: tab.item,
                pinned: tab.pinned,
                at: *at,
            });
        }
        let excess = self.closed.len().saturating_sub(CLOSED_KEPT);
        self.closed.drain(..excess);
        let closed: Vec<NavItem> = kill.iter().map(|(_, t)| t.item).collect();
        self.tabs.retain(|t| !closed.contains(&t.item));
        let mut selected = None;
        if self.active.is_some_and(|a| closed.contains(&a)) {
            // The right neighbour takes the place, else the left one.
            let at = active_at
                .unwrap_or(0)
                .min(self.tabs.len().saturating_sub(1));
            self.active = self.tabs.get(at).map(|t| t.item);
            selected = self.active;
        }
        Closing::Closed { closed, selected }
    }

    /// Reopens the most recently closed tab (or the last closed `item`), where it was, and
    /// selects it. `None` when there is nothing to reopen.
    pub(crate) fn reopen(&mut self, item: Option<NavItem>) -> Option<NavItem> {
        let at = match item {
            Some(item) => self.closed.iter().rposition(|c| c.item == item)?,
            None => self.closed.len().checked_sub(1)?,
        };
        let closed = self.closed.remove(at);
        if self.index_of(closed.item).is_none() {
            let place = closed.at.min(self.tabs.len());
            self.tabs.insert(
                place,
                OpenTab {
                    item: closed.item,
                    pinned: closed.pinned,
                    preview: false,
                },
            );
            self.order_pinned();
        }
        self.active = Some(closed.item);
        Some(closed.item)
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
        self.active = self.tabs.get(next).map(|t| t.item);
        self.active
    }

    /// Selects the tab at `index` (Ctrl+1 is 0). `None` when there is no such tab.
    pub(crate) fn select_index(&mut self, index: usize) -> Option<NavItem> {
        let item = self.tabs.get(index)?.item;
        self.active = Some(item);
        Some(item)
    }

    /// Selects the last tab (Ctrl+9).
    pub(crate) fn select_last(&mut self) -> Option<NavItem> {
        let item = self.tabs.last()?.item;
        self.active = Some(item);
        Some(item)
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

    /// Pins or unpins `item`. A pinned tab is kept and moves in front of the unpinned ones.
    pub(crate) fn toggle_pin(&mut self, item: NavItem) -> bool {
        let Some(tab) = self.tabs.iter_mut().find(|t| t.item == item) else {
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
