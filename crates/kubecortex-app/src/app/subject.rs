//! The pod the "logs" and "delete" keys and palette commands act on.

use super::Running;
use crate::screens::{DetailTab, PodDetailScreen, side_pane};
use crate::shell::NavItem;
use kubecortex_core::{Action as CoreAction, ObjectRef, ResourceKind};

impl Running {
    /// Opens the detail of a pod of the open context: reads it and watches its events. A detail
    /// that was open is replaced, which drops its watch.
    pub(super) fn open_pod(&mut self, namespace: &str, name: &str) {
        // The second click of a double click, and every repeat of an arrow key, ask for the pod
        // that is already shown: that keeps its reads and its tab.
        let shown = self.detail.as_ref().is_some_and(|d| {
            let target = d.target();
            Some(&target.context) == self.current.as_ref()
                && target.namespace.as_deref() == Some(namespace)
                && target.name == name
        });
        if shown {
            return;
        }
        if let Some(context) = &self.current {
            self.detail = Some(PodDetailScreen::open(
                &self.api,
                context,
                namespace,
                name,
                self.clock.now(),
            ));
        }
    }

    /// Opens a pod's detail as the full page: a link, the palette or a log source named the pod,
    /// so there is no list row beside which a pane would sit.
    pub(super) fn open_pod_page(&mut self, namespace: &str, name: &str) {
        self.open_pod(namespace, name);
        self.screens.pods_pane_event(side_pane::Event::Expand);
    }

    /// The pod the "logs" and "delete" commands act on: the open detail's, else the selected
    /// row's, as (namespace, name).
    pub(super) fn subject(&self) -> Option<(String, String)> {
        let from_detail = self.detail.as_ref().and_then(|detail| {
            let target = detail.target();
            Some((target.namespace.clone()?, target.name.clone()))
        });
        from_detail.or_else(|| {
            self.screens
                .selected_pod()
                .map(|(ns, name)| (ns.to_owned(), name.to_owned()))
        })
    }

    /// Shows the logs of the subject pod: its detail on the Logs tab.
    pub(super) fn open_logs_of_subject(&mut self) {
        let Some((namespace, name)) = self.subject() else {
            return;
        };
        self.open_logs_of(&namespace, &name);
    }

    /// Shows the logs of the pod `name` in `namespace`.
    pub(super) fn open_logs_of(&mut self, namespace: &str, name: &str) {
        let (namespace, name) = (namespace.to_owned(), name.to_owned());
        let showing = self.detail.as_ref().is_some_and(|detail| {
            let target = detail.target();
            target.namespace.as_deref() == Some(namespace.as_str()) && target.name == name
        });
        if !showing {
            self.shell.go(NavItem::Pods);
            self.open_pod_page(&namespace, &name);
        }
        if let Some(detail) = &mut self.detail {
            detail.select_tab(DetailTab::Logs);
        }
    }

    /// Asks to delete the subject pod. The confirmation names context, namespace, kind, name and
    /// effect (rule A4); nothing is deleted here.
    pub(super) fn delete_subject(&mut self) {
        if let (Some(context), Some((namespace, name))) = (&self.current, self.subject()) {
            let target = ObjectRef {
                context: context.clone(),
                namespace: Some(namespace),
                kind: ResourceKind::Pod,
                name,
            };
            self.confirm
                .request(&self.api, CoreAction::DeletePod, target);
        }
    }
}
