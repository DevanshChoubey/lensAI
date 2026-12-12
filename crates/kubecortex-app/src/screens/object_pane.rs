//! The side panes as a tab of their own shows them (Wave 22 Y6): one object, as the whole page.

use super::Screens;
use crate::shell::{NavItem, Screen};
use kubecortex_core::ObjectRef;

impl Screens {
    /// Selects the namespace `name` in the Namespaces list.
    pub(crate) fn select_namespace(&mut self, name: &str) {
        self.namespaces.selected = Some(name.to_owned());
    }

    /// Shows `object` as the whole page of the screen `item`. Pods have their own
    /// ([`Screens::pods_pane_event`]).
    pub(crate) fn expand_object(&mut self, item: NavItem, object: &ObjectRef) {
        match item.screen() {
            Screen::Deployments => self.deployments.expand(object),
            Screen::Nodes => self.nodes.expand(object),
            Screen::Kind(list) => self.kinds.expand(list, object),
            Screen::Secrets => self.secrets.expand(object),
            Screen::Pods
            | Screen::Namespaces
            | Screen::Events
            | Screen::Problems
            | Screen::Overview
            | Screen::CustomResources
            | Screen::PortForwards
            | Screen::Terminals
            | Screen::Helm
            | Screen::Topology
            | Screen::Timeline
            | Screen::Compare
            | Screen::Ops(_)
            | Screen::Toolbox
            | Screen::AppLog
            | Screen::SreAgent
            | Screen::UpgradeCheck
            | Screen::BestPractice
            | Screen::Vulnerabilities
            | Screen::Cost
            | Screen::Permissions => {}
        }
    }

    /// The object that is the whole page of the screen `item`, if one is.
    pub(crate) fn expanded_object(&self, item: NavItem) -> Option<ObjectRef> {
        match item.screen() {
            Screen::Deployments => self.deployments.expanded(),
            Screen::Nodes => self.nodes.expanded(),
            Screen::Kind(_) => self.kinds.expanded(),
            Screen::Secrets => self.secrets.expanded(),
            Screen::Pods
            | Screen::Namespaces
            | Screen::Events
            | Screen::Problems
            | Screen::Overview
            | Screen::CustomResources
            | Screen::PortForwards
            | Screen::Terminals
            | Screen::Helm
            | Screen::Topology
            | Screen::Timeline
            | Screen::Compare
            | Screen::Ops(_)
            | Screen::Toolbox
            | Screen::AppLog
            | Screen::SreAgent
            | Screen::UpgradeCheck
            | Screen::BestPractice
            | Screen::Vulnerabilities
            | Screen::Cost
            | Screen::Permissions => None,
        }
    }

    /// Closes the pane of the screen `item`: the tab that showed it is left.
    pub(crate) fn close_object(&mut self, item: NavItem) {
        match item.screen() {
            Screen::Deployments => self.deployments.close_pane(),
            Screen::Nodes => self.nodes.close_pane(),
            Screen::Kind(_) => self.kinds.close_pane(),
            Screen::Secrets => self.secrets.close_pane(),
            Screen::Pods
            | Screen::Namespaces
            | Screen::Events
            | Screen::Problems
            | Screen::Overview
            | Screen::CustomResources
            | Screen::PortForwards
            | Screen::Terminals
            | Screen::Helm
            | Screen::Topology
            | Screen::Timeline
            | Screen::Compare
            | Screen::Ops(_)
            | Screen::Toolbox
            | Screen::AppLog
            | Screen::SreAgent
            | Screen::UpgradeCheck
            | Screen::BestPractice
            | Screen::Vulnerabilities
            | Screen::Cost
            | Screen::Permissions => {}
        }
    }
}
