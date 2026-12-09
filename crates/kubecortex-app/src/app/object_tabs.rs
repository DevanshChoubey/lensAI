//! What a tab opened for one object shows (Wave 22 Y6). The screens keep one open detail each; an
//! object's tab is that detail as the whole page. When the active tab changes, its object is
//! opened again, so two pods in two tabs each show their own pod.

use super::Running;
use crate::menu::{self, Ask};
use crate::screens::{DetailTab, Request, Target};
use crate::shell::{NavItem, ShellEvent, TabId};
use egui::Ui;
use kubecortex_core::{ContextId, NamespaceScope, ObjectOp, ObjectRef, ResourceKind};
use std::collections::BTreeMap;

/// The tab the content was last made for.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    context: ContextId,
    id: TabId,
    object: Option<ObjectRef>,
}

/// Which tab the content is drawn for, and the section each pod's tab was left on.
#[derive(Debug, Default)]
pub(super) struct ObjectTabs {
    shown: Option<Shown>,
    again: bool,
    sections: BTreeMap<ObjectRef, DetailTab>,
}

impl ObjectTabs {
    /// The logs of `object` were closed: its tab shows the object again.
    pub(super) fn logs_closed(&mut self, object: &ObjectRef) {
        self.sections.remove(object);
    }

    /// The open detail was dropped: the active tab's object must be opened again.
    pub(super) fn show_again(&mut self) {
        self.again = true;
    }
}

impl Running {
    /// Whether the active tab is an object's own.
    pub(super) fn on_object_tab(&self) -> bool {
        self.shell
            .active_tab()
            .is_some_and(|(_, object)| object.is_some())
    }

    /// Opens `object` in a tab of its own on the screen `item`; a pod's on its logs with `logs`.
    pub(super) fn open_object_tab(&mut self, item: NavItem, object: &ObjectRef, logs: bool) {
        if self.shell.open_object_tab(item, object).is_none() {
            return;
        }
        if logs {
            self.object_tabs
                .sections
                .insert(object.clone(), DetailTab::Logs);
        }
        self.detail = None;
        self.w5.edit = None;
        self.close_settings();
        self.object_tabs.show_again();
    }

    /// Makes the content that of the active tab. `true` when it changed something on screen.
    pub(super) fn follow_tab(&mut self) -> bool {
        let now = self.current.clone().and_then(|context| {
            let (id, object) = self.shell.active_tab()?;
            let object = object.cloned();
            Some(Shown {
                context,
                id,
                object,
            })
        });
        let again = std::mem::take(&mut self.object_tabs.again);
        if !again && now == self.object_tabs.shown {
            return self.keep_object_tab();
        }
        let old = std::mem::replace(&mut self.object_tabs.shown, now.clone());
        if let Some(old) = old.filter(|old| old.object.is_some() && Some(old) != now.as_ref()) {
            self.screens.close_object(old.id.item);
        }
        let Some((id, object)) = now.and_then(|now| Some((now.id, now.object?))) else {
            return false;
        };
        self.show_object(id.item, &object);
        true
    }

    /// The tab has not changed: when it is an object's, that object must still be the whole page.
    fn keep_object_tab(&mut self) -> bool {
        let Some((id, object)) = self
            .object_tabs
            .shown
            .as_ref()
            .and_then(|s| Some((s.id, s.object.clone()?)))
        else {
            return false;
        };
        if id.item == NavItem::Pods {
            let detail = self.detail.as_ref().filter(|d| *d.target() == object);
            if let Some(detail) = detail.filter(|_| self.screens.pods_expanded()) {
                self.object_tabs.sections.insert(object, detail.tab());
                return false;
            }
        } else if self.screens.expanded_object(id.item).as_ref() == Some(&object) {
            return false;
        }
        self.shell.leave_object_tab();
        if let Some(shown) = self.object_tabs.shown.as_mut() {
            shown.id = id.item.into();
            shown.object = None;
        }
        true
    }

    fn show_object(&mut self, item: NavItem, object: &ObjectRef) {
        if object.kind != ResourceKind::Pod {
            self.screens.expand_object(item, object);
            if self.object_tabs.sections.get(object) == Some(&DetailTab::Logs) {
                self.open_workload_logs(object.clone());
            }
            return;
        }
        let Some(namespace) = &object.namespace else {
            return;
        };
        self.screens.select_pod(namespace, &object.name);
        self.open_pod_page(namespace, &object.name);
        let section = self.object_tabs.sections.get(object).copied();
        if let (Some(detail), Some(section)) = (self.detail.as_mut(), section) {
            detail.select_tab(section);
        }
    }
}

impl Running {
    /// Carries out what the right-click menus and their shortcuts asked for (Y6). What names an
    /// object of a context that is no longer open is dropped, and so is everything asked on a
    /// screen of `drawn` once another context is open.
    pub(super) fn menu_asks(&mut self, ui: &Ui, drawn: Option<&ContextId>) {
        for ask in menu::take(ui.ctx()) {
            if self.current.as_ref() != drawn {
                continue;
            }
            ui.ctx().request_repaint();
            let open = |object: &ObjectRef| self.current.as_ref() == Some(&object.context);
            match ask {
                Ask::Open(pod) if open(&pod) => {
                    if let ObjectRef {
                        namespace: Some(namespace),
                        name,
                        ..
                    } = pod
                    {
                        self.apply_request(Request::Open(Target::Pod { namespace, name }));
                    }
                }
                Ask::ObjectTab { item, object, logs } if open(&object) => {
                    self.open_object_tab(item, &object, logs);
                }
                Ask::NamespaceTab(object) if open(&object) => {
                    self.screens.select_namespace(&object.name);
                    self.open_screen_tab(ui, NavItem::Namespaces);
                }
                Ask::Scope(object) if open(&object) => {
                    let scope = NamespaceScope::One(object.name);
                    self.apply(ui, ShellEvent::ScopeChanged(scope));
                }
                Ask::AddToScope(object) if open(&object) => {
                    // A full scope stays as it is: its menu offers no "Add".
                    if let Ok(scope) = self.scope.with(&object.name) {
                        self.apply(ui, ShellEvent::ScopeChanged(scope));
                    }
                }
                Ask::RemoveFromScope(object) if open(&object) => {
                    let scope = self.scope.without(&object.name);
                    self.apply(ui, ShellEvent::ScopeChanged(scope));
                }
                Ask::ScreenTab(item) => self.open_screen_tab(ui, item),
                Ask::Do(job, object) if open(&object) => self.do_job(job, object),
                Ask::DeleteCustom(target) if self.current.as_ref() == Some(&target.context) => {
                    self.prepare_op(ObjectOp::Delete, target);
                }
                Ask::AiCli { object, problem } if open(&object) => {
                    self.open_handoff(Some(&object), problem);
                }
                Ask::OpenIssue(id) => self.open_sre_issue(&id),
                Ask::Open(_)
                | Ask::AiCli { .. }
                | Ask::ObjectTab { .. }
                | Ask::NamespaceTab(_)
                | Ask::Scope(_)
                | Ask::Do(..)
                | Ask::DeleteCustom(_)
                | Ask::AddToScope(_)
                | Ask::RemoveFromScope(_) => {}
            }
        }
    }

    fn open_screen_tab(&mut self, ui: &Ui, item: NavItem) {
        let Some(context) = self.current.clone() else {
            return;
        };
        for event in self.shell.open_in_new_tab(&context, item) {
            self.apply(ui, event);
        }
    }
}
