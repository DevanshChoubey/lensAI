//! The pod the "logs" and "delete" keys and palette commands act on.

use super::Running;
use crate::screens::DetailTab;
use crate::shell::NavItem;
use lens_core::{Action as CoreAction, ObjectRef, ResourceKind};

impl Running {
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
        self.shell.go(NavItem::Pods);
        let showing = self.detail.as_ref().is_some_and(|detail| {
            let target = detail.target();
            target.namespace.as_deref() == Some(namespace.as_str()) && target.name == name
        });
        if !showing {
            self.open_pod(&namespace, &name);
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
