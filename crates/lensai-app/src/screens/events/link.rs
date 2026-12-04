//! Where a click on an object name goes. The involved object of an event is a free (kind, name)
//! string pair, because events can be about kinds the app does not handle; a problem's object is
//! a typed [`ObjectRef`]. Both end in a [`Target`], or in `None`: plain text, never a link that
//! goes nowhere.

use crate::screens::{target_link, text_cell_response};
use crate::shell::NavItem;
use crate::theme::Theme;
use egui::{RichText, Ui};
use lensai_core::{KindList, ObjectRef, ResourceKind};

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

/// The target of an event's involved object. `kind` is the server's word (`Pod`); a kind the app
/// does not handle is plain text.
pub(crate) fn for_event(kind: &str, namespace: &str, name: &str) -> Option<Target> {
    let kind = ResourceKind::from_name(kind)?;
    if kind != ResourceKind::Pod {
        return screen_of(kind);
    }
    (!namespace.is_empty()).then(|| Target::Pod {
        namespace: namespace.to_owned(),
        name: name.to_owned(),
    })
}

/// The target of a problem's object. Exhaustive over [`ResourceKind`] (rule A3).
pub(crate) fn for_object(object: &ObjectRef) -> Option<Target> {
    if object.kind != ResourceKind::Pod {
        return screen_of(object.kind);
    }
    object.namespace.as_ref().map(|namespace| Target::Pod {
        namespace: namespace.clone(),
        name: object.name.clone(),
    })
}

/// The list screen of a kind that has no detail of its own, when it is built. Exhaustive over
/// [`ResourceKind`] (rule A3): a new kind must say where it goes. A pod opens its detail, not a
/// screen, and an event has no screen.
fn screen_of(kind: ResourceKind) -> Option<Target> {
    match kind {
        ResourceKind::Deployment => Target::screen(NavItem::Deployments),
        ResourceKind::Node => Target::screen(NavItem::Nodes),
        ResourceKind::Namespace => Target::screen(NavItem::Namespaces),
        ResourceKind::Secret => Target::screen(NavItem::Secrets),
        ResourceKind::StatefulSet
        | ResourceKind::DaemonSet
        | ResourceKind::Job
        | ResourceKind::CronJob
        | ResourceKind::Service
        | ResourceKind::Ingress
        | ResourceKind::NetworkPolicy
        | ResourceKind::ConfigMap
        | ResourceKind::HorizontalPodAutoscaler
        | ResourceKind::PersistentVolumeClaim
        | ResourceKind::PersistentVolume
        | ResourceKind::StorageClass
        | ResourceKind::ServiceAccount
        | ResourceKind::RoleBinding
        | ResourceKind::ClusterRoleBinding => KindList::of_kind(kind)
            .map(crate::screens::kinds::nav_item)
            .and_then(Target::screen),
        ResourceKind::Pod | ResourceKind::Event => None,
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
                if target_link(ui, theme, label, target) {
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
    use lensai_core::ContextId;

    fn object(kind: ResourceKind, namespace: Option<&str>) -> ObjectRef {
        ObjectRef {
            context: ContextId("lab".to_owned()),
            namespace: namespace.map(str::to_owned),
            kind,
            name: "x".to_owned(),
        }
    }

    // provenance: derived from rule A1 and the Wave 4 plan: every kind that has a built list
    // screen links to it (owner change at the Wave 4 close-out: this test used to pin "no link"
    // for the Wave 4 kinds, before their screens existed). The sidebar entries are the mock's.
    #[test]
    fn the_wave_four_kinds_open_their_list_screens() {
        for (kind, item) in [
            (ResourceKind::StatefulSet, NavItem::StatefulSets),
            (ResourceKind::DaemonSet, NavItem::DaemonSets),
            (ResourceKind::Job, NavItem::Jobs),
            (ResourceKind::CronJob, NavItem::CronJobs),
            (ResourceKind::Service, NavItem::Services),
            (ResourceKind::Ingress, NavItem::Ingresses),
            (ResourceKind::NetworkPolicy, NavItem::NetworkPolicies),
            (ResourceKind::ConfigMap, NavItem::ConfigMaps),
            (ResourceKind::Secret, NavItem::Secrets),
            (ResourceKind::HorizontalPodAutoscaler, NavItem::Autoscalers),
            (ResourceKind::PersistentVolumeClaim, NavItem::VolumeClaims),
            (ResourceKind::PersistentVolume, NavItem::Volumes),
            (ResourceKind::StorageClass, NavItem::StorageClasses),
            (ResourceKind::ServiceAccount, NavItem::ServiceAccounts),
            (ResourceKind::RoleBinding, NavItem::RolesAndBindings),
            (ResourceKind::ClusterRoleBinding, NavItem::RolesAndBindings),
        ] {
            assert_eq!(
                for_object(&object(kind, Some("payments"))),
                Some(Target::Screen(item)),
                "{kind}"
            );
        }
    }

    // provenance: derived from the mock's twcite handler (a cited object opens its screen) and
    // the Wave 4 close-out request: a Problems row (typed object) and an Events row (the
    // server's kind word) about a Service both open the Services list.
    #[test]
    fn a_problem_and_an_event_about_a_service_open_the_services_list() {
        let services = Some(Target::Screen(NavItem::Services));
        assert_eq!(
            for_object(&object(ResourceKind::Service, Some("payments"))),
            services
        );
        assert_eq!(for_event("Service", "payments", "gateway"), services);
        assert_eq!(
            for_event("Secret", "payments", "gw-tls"),
            Some(Target::Screen(NavItem::Secrets))
        );
        assert_eq!(for_event("Widget", "payments", "x"), None);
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
        assert_eq!(
            for_event("Job", "payments", "export"),
            Some(Target::Screen(NavItem::Jobs))
        );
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
