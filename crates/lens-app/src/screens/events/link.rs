//! Where a click on an object name goes. The involved object of an event is a free (kind, name)
//! string pair, because events can be about kinds the app does not handle; a problem's object is
//! a typed [`ObjectRef`]. Both end in a [`Target`], or in `None`: plain text, never a link that
//! goes nowhere.

use crate::screens::{link_cell, text_cell_response};
use crate::shell::NavItem;
use crate::theme::Theme;
use egui::{RichText, Ui};
use lens_core::{ObjectRef, ResourceKind};

/// Somewhere the app can go from a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    /// The detail of one pod.
    Pod {
        /// The pod's namespace.
        namespace: String,
        /// The pod's name.
        name: String,
    },
    /// A list screen that is built, for the kinds that have no detail yet.
    Screen(NavItem),
}

impl Target {
    /// The screen `item`, if it is built; a screen that is not built is not a place to go.
    fn screen(item: NavItem) -> Option<Self> {
        item.is_built().then_some(Self::Screen(item))
    }
}

/// The target of an event's involved object. `kind` is the server's word (`Pod`); an unknown kind
/// is plain text.
pub(crate) fn for_event(kind: &str, namespace: &str, name: &str) -> Option<Target> {
    match kind {
        "Pod" if !namespace.is_empty() => Some(Target::Pod {
            namespace: namespace.to_owned(),
            name: name.to_owned(),
        }),
        "Deployment" => Target::screen(NavItem::Deployments),
        "Node" => Target::screen(NavItem::Nodes),
        "Namespace" => Target::screen(NavItem::Namespaces),
        _ => None,
    }
}

/// The target of a problem's object. Exhaustive over [`ResourceKind`] (rule A3).
pub(crate) fn for_object(object: &ObjectRef) -> Option<Target> {
    match object.kind {
        ResourceKind::Pod => object.namespace.as_ref().map(|namespace| Target::Pod {
            namespace: namespace.clone(),
            name: object.name.clone(),
        }),
        ResourceKind::Deployment => Target::screen(NavItem::Deployments),
        ResourceKind::Node => Target::screen(NavItem::Nodes),
        ResourceKind::Namespace => Target::screen(NavItem::Namespaces),
        // Wave 4 kinds have no screen to open yet: no link, not a guess (rule A3).
        ResourceKind::Event
        | ResourceKind::StatefulSet
        | ResourceKind::DaemonSet
        | ResourceKind::Job
        | ResourceKind::CronJob
        | ResourceKind::Service
        | ResourceKind::Ingress
        | ResourceKind::NetworkPolicy
        | ResourceKind::ConfigMap
        | ResourceKind::Secret
        | ResourceKind::HorizontalPodAutoscaler
        | ResourceKind::PersistentVolumeClaim
        | ResourceKind::PersistentVolume
        | ResourceKind::StorageClass
        | ResourceKind::ServiceAccount
        | ResourceKind::RoleBinding
        | ResourceKind::ClusterRoleBinding => None,
    }
}

/// A table cell naming an object: `label` as a link when it has a `target` (a click is recorded in
/// `open`), as text when it has none, and `sub` (the namespace) in small type under it.
pub(crate) fn object_cell(
    ui: &mut Ui,
    theme: &Theme,
    label: &str,
    target: Option<&Target>,
    sub: &str,
    open: &mut Option<Target>,
) {
    let p = &theme.palette;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        match target {
            Some(target) => {
                if link_cell(ui, theme, label) {
                    *open = Some(target.clone());
                }
            }
            None => {
                text_cell_response(ui, RichText::new(label).color(p.ink)).on_hover_text(label);
            }
        }
        if !sub.is_empty() {
            ui.add(
                egui::Label::new(RichText::new(sub).size(11.0).color(p.ink_3))
                    .selectable(false)
                    .truncate(),
            );
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use lens_core::ContextId;

    fn object(kind: ResourceKind, namespace: Option<&str>) -> ObjectRef {
        ObjectRef {
            context: ContextId("lab".to_owned()),
            namespace: namespace.map(str::to_owned),
            kind,
            name: "x".to_owned(),
        }
    }

    // provenance: derived from rule A1 and the Wave 4 plan: the sixteen new kinds have no screen
    // yet, so a problem about one is plain text until its screen lands.
    #[test]
    fn the_wave_four_kinds_have_no_link_yet() {
        for kind in [
            ResourceKind::StatefulSet,
            ResourceKind::Job,
            ResourceKind::Secret,
            ResourceKind::ClusterRoleBinding,
        ] {
            assert_eq!(for_object(&object(kind, Some("payments"))), None, "{kind}");
        }
    }

    // provenance: derived from the mock's twcite handler (Pod opens the pod when it is listed,
    // Deployment and Node go to their screens) and rule A1 (no link that goes nowhere).
    #[test]
    fn an_event_about_a_pod_goes_to_the_pod_and_an_unknown_kind_is_plain_text() {
        assert_eq!(
            for_event("Pod", "payments", "gw-1"),
            Some(Target::Pod {
                namespace: "payments".to_owned(),
                name: "gw-1".to_owned()
            })
        );
        assert_eq!(for_event("Pod", "", "gw-1"), None);
        assert_eq!(for_event("Job", "payments", "export"), None);
        assert_eq!(
            for_event("Node", "", "node-a"),
            Some(Target::Screen(NavItem::Nodes))
        );
    }

    #[test]
    fn a_problems_object_goes_where_its_kind_lives() {
        assert_eq!(
            for_object(&object(ResourceKind::Deployment, Some("payments"))),
            Some(Target::Screen(NavItem::Deployments))
        );
        assert_eq!(for_object(&object(ResourceKind::Pod, None)), None);
        assert_eq!(for_object(&object(ResourceKind::Event, Some("a"))), None);
        assert!(matches!(
            for_object(&object(ResourceKind::Pod, Some("a"))),
            Some(Target::Pod { .. })
        ));
    }
}
