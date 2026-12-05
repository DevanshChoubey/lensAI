//! The tabs that show one object (Wave 22 Y6, "Open in new tab"): opening one, reading which tab
//! is active, and going back to the screen's own tab when its object is no longer the page.

use super::sidebar::NavItem;
use super::tab_set::TabId;
use super::{Shell, ShellEvent};
use kubecortex_core::ObjectRef;

impl Shell {
    /// Opens `object` of the context on show in a tab of its own on the screen `item`, or selects
    /// the tab it has. `None` when the object is another context's.
    pub fn open_object_tab(&mut self, item: NavItem, object: &ObjectRef) -> Option<ShellEvent> {
        if self.context.as_ref() != Some(&object.context) {
            return None;
        }
        self.tabs.open_object(item, object);
        self.current = item;
        Some(ShellEvent::NavSelected(item))
    }

    /// The active tab, and the object it was opened for.
    pub(crate) fn active_tab(&self) -> Option<(TabId, Option<&ObjectRef>)> {
        let id = self.tabs.active_id()?;
        Some((id, self.tabs.get(id)?.object.as_ref()))
    }

    /// The label of the active tab.
    pub fn active_label(&self) -> Option<String> {
        let id = self.tabs.active_id()?;
        Some(self.tabs.get(id)?.label())
    }

    /// The object of the active tab is no longer the whole page (it was closed, or put beside its
    /// list): shows the screen's own tab, and closes the object's unless it is pinned, so no tab
    /// names an object it does not show.
    pub(crate) fn leave_object_tab(&mut self) {
        let Some(id) = self.tabs.active_id() else {
            return;
        };
        self.tabs.navigate(id.item, true);
        if id != id.item.into() {
            self.tabs.close(id);
        }
    }
}
