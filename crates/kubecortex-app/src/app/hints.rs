//! What the bottom hint bar shows, from the open screen and context.

mod keys;
#[cfg(test)]
mod tests;

use super::Running;
use crate::keymap::{Action, HintOn};
use crate::shell::chrome::{self, NavCount};
use crate::shell::{
    ContextView, NavItem, SLOW_CONNECT, Screen, ShellEvent, StatusAction, scope_label, scope_short,
    status_right, status_word,
};
use keys::PodsState;
use kubecortex_api::{ChangeKind, ProductionVerdict};
use kubecortex_core::QueryResult;

impl Running {
    /// Draws the bottom hint bar; its connection button's Reconnect becomes
    /// [`ShellEvent::Reconnect`] (UXR-F3).
    ///
    /// It also tells the shell what the chrome needs this frame ([`chrome::publish`]): the bar is
    /// drawn first, from a shared borrow, so it is the one place that can hand it over.
    pub(super) fn hint_bar(&self, ui: &mut egui::Ui, views: &[ContextView]) -> Option<ShellEvent> {
        let theme = super::current_theme(ui);
        let context = self
            .current
            .as_ref()
            .and_then(|id| views.iter().find(|view| &view.id == id));
        let latest = self.namespaces.as_ref().and_then(super::Watch::latest);
        // U18: the header row says it on the screens that have one, so the bar does not repeat it.
        let word = (!chrome::header_has_state(ui.ctx()))
            .then(|| status_word(latest.as_deref(), self.zone));
        let scope = (scope_short(&self.scope), scope_label(&self.scope));
        let mut action = None;
        chrome::publish(ui.ctx(), self.chrome_frame());
        let mcp = self.mcp_view();
        let right = |ui: &mut egui::Ui| {
            action = status_right(
                ui,
                &theme.palette,
                (&scope.0, &scope.1),
                context,
                word.as_ref(),
            );
            crate::shell::mcp_indicator::status(ui, &theme, &mcp);
        };
        let on = self.hint_context();
        if self.shell.current().screen() == Screen::SreAgent {
            let chips = keys::sre_chips(self.screens.sre_expanded());
            crate::keymap::view::chip_bar(ui, &theme, &chips, right);
        } else if on == HintOn::Pods {
            let chips = keys::pod_chips(self.pods_hint_state());
            crate::keymap::view::chip_bar(ui, &theme, &chips, right);
        } else {
            // A11: the bar lists only keys the API offers on this context; Delete is not offered
            // on production (the gate decides, not the bar).
            let hidden = self.hidden_hints();
            crate::keymap::view::hint_bar(ui, &theme, on, &hidden, right);
        }
        action.map(|action| match action {
            StatusAction::Reconnect => ShellEvent::Reconnect,
        })
    }

    /// What the shell needs besides the views: whether Settings is open and the counts the engine
    /// has for its entries (U9). The sidebar is drawn on every screen (PR 56 review).
    fn chrome_frame(&self) -> chrome::Frame {
        let mut counts = Vec::new();
        // The red count comes from kubecortex-api's classification (the Overview's rule), over the
        // same list the total counts; `None` there means no red count, never a guess (U9).
        let mut add = |item, total: Option<usize>, of: &str, bad: Option<(usize, String)>| {
            if let Some(total) = total {
                let (bad, bad_of) = bad.unwrap_or((0, String::new()));
                counts.push((
                    item,
                    NavCount {
                        total: Some(total),
                        bad,
                        total_of: of.to_owned(),
                        bad_of,
                        warn: None,
                    },
                ));
            }
        };
        let pods = self.pods.as_ref().and_then(super::Watch::latest);
        let pods_bad = kubecortex_api::pods_not_ready(pods.as_deref()).map(|n| {
            (
                n.total(),
                format!("not ready ({} failing, {} pending)", n.failing, n.pending),
            )
        });
        add(
            NavItem::Pods,
            complete_len(pods.as_deref()),
            "pods in the namespaces shown",
            pods_bad,
        );
        let nodes = self.nodes.as_ref().and_then(super::Watch::latest);
        let nodes_bad =
            kubecortex_api::nodes_not_ready(nodes.as_deref()).map(|n| (n, "not ready".to_owned()));
        add(
            NavItem::Nodes,
            complete_len(nodes.as_deref()),
            "nodes",
            nodes_bad,
        );
        let events = self.events.as_ref().and_then(super::Watch::latest);
        let events_bad =
            kubecortex_api::event_warnings(events.as_deref()).map(|n| (n, "warnings".to_owned()));
        add(
            NavItem::Events,
            complete_len(events.as_deref()),
            "events",
            events_bad,
        );
        // The SRE agent's entry, under Go to: the engine's count and amber reason (Wave 34).
        counts.push((NavItem::SreAgent, self.sre_nav_count()));
        chrome::Frame {
            settings_open: self.w7.settings.is_some(),
            counts,
        }
    }

    /// The Pods list's state, for its hint bar (U24): what the list is doing and whether a row
    /// is selected, and which of Shell and Delete this context offers.
    fn pods_hint_state(&self) -> PodsState {
        let result = self.pods.as_ref().and_then(super::Watch::latest);
        match result.as_deref() {
            None => {
                let waited_long = self.pods_started.is_some_and(|started| {
                    self.clock
                        .now()
                        .duration_since(started)
                        .is_ok_and(|waited| waited >= SLOW_CONNECT)
                });
                if waited_long {
                    PodsState::TimedOut
                } else {
                    PodsState::Loading
                }
            }
            Some(QueryResult::Error(_)) => PodsState::Disconnected,
            Some(QueryResult::Unsupported { .. }) => PodsState::Loading,
            Some(QueryResult::Value(snapshot)) if snapshot.value.is_empty() => PodsState::Empty,
            Some(QueryResult::Value(_)) => {
                if self.screens.selected_pod().is_none() {
                    PodsState::NoSelection
                } else {
                    PodsState::Selected {
                        shell: self.offers(ChangeKind::PodExec),
                        delete: self.offers(ChangeKind::DeletePod),
                    }
                }
            }
        }
    }

    /// Whether the open context's gate lets `change` through directly (rule A11).
    fn offers(&self, change: ChangeKind) -> bool {
        self.current.as_ref().is_none_or(|context| {
            matches!(
                self.api.production_gate(context, change),
                ProductionVerdict::Allowed
            )
        })
    }

    /// The actions the bottom bar leaves out on the open context: Delete selected while the
    /// gate does not offer a pod delete there (rule A11).
    fn hidden_hints(&self) -> Vec<Action> {
        if self.offers(ChangeKind::DeletePod) {
            Vec::new()
        } else {
            vec![Action::DeleteSelected]
        }
    }

    /// What the bottom bar lists keys for: the pod detail, the Pods list, or any other screen.
    pub(super) fn hint_context(&self) -> HintOn {
        match (self.shell.current().screen(), self.detail.is_some()) {
            (Screen::Pods, true) if self.screens.pods_expanded() => HintOn::Detail,
            (Screen::Pods, _) => HintOn::Pods,
            (Screen::Deployments, _) => HintOn::Deployments,
            (Screen::Nodes, _) => HintOn::Nodes,
            (Screen::Kind(_) | Screen::Secrets | Screen::CustomResources | Screen::Ops(_), _) => {
                HintOn::Kinds
            }
            // With no context open there is no list, only the context picker.
            (Screen::Namespaces, _) if self.current.is_some() => HintOn::Namespaces,
            (
                Screen::Namespaces
                | Screen::Events
                | Screen::Problems
                | Screen::Overview
                | Screen::PortForwards
                | Screen::Terminals
                | Screen::Helm
                | Screen::Topology
                | Screen::Timeline
                | Screen::Compare
                | Screen::Toolbox
                | Screen::AppLog
                // Its bar is drawn from its own chips (`keys::sre_chips`).
                | Screen::SreAgent
                | Screen::UpgradeCheck
                | Screen::BestPractice
                | Screen::Vulnerabilities
                | Screen::Cost
                | Screen::Permissions,
                _,
            ) => HintOn::Home,
        }
    }
}

/// The number of rows of a complete, live list: a count only when nothing is missing or old
/// (rules A1, A2). A live list with no rows is 0; no answer yet is `None`, never 0.
fn complete_len<T>(result: Option<&QueryResult<Vec<T>>>) -> Option<usize> {
    match result? {
        QueryResult::Value(snapshot)
            if snapshot.scope == kubecortex_core::ResultScope::Complete
                && snapshot.freshness == kubecortex_core::Freshness::Live =>
        {
            Some(snapshot.value.len())
        }
        QueryResult::Value(_) | QueryResult::Unsupported { .. } | QueryResult::Error(_) => None,
    }
}
