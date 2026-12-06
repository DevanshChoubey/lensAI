//! The Logs tab of the pod detail: when its stream starts and what it is given. The view itself is
//! the logs view (`screens/logs`); the stream lives only while this tab is shown (rule D4).

use super::{DetailTab, DetailView, PodDetailScreen, ReadState, body};
use crate::screens::logs::{LogsCtx, LogsView};
use egui::Ui;
use kubecortex_api::Api;
use kubecortex_core::QueryResult;

impl PodDetailScreen {
    /// Whether a log stream is running (only while the Logs tab is shown).
    #[cfg(test)]
    pub(crate) fn logs_active(&self) -> bool {
        self.logs.is_some()
    }

    /// Leaving the Logs tab ends its stream (rule D4); the next visit starts a new one.
    pub(super) fn drop_logs_unless_shown(&mut self) {
        if self.tab != DetailTab::Logs {
            self.logs = None;
            self.logs_container = None;
        }
    }

    /// The Logs tab: starts the stream once the pod's containers are known (so the first chip
    /// is the one streamed), then draws it.
    pub(super) fn show_logs(
        &mut self,
        ui: &mut Ui,
        view: &DetailView<'_>,
        context: &str,
        api: &Api,
    ) {
        let containers: Vec<String> = match &self.pod.state {
            ReadState::Done(QueryResult::Value(snapshot)) => snapshot
                .value
                .containers
                .iter()
                .map(|c| c.name.clone())
                .collect(),
            ReadState::Pending
            | ReadState::Lost
            | ReadState::Done(QueryResult::Unsupported { .. } | QueryResult::Error(_)) => {
                Vec::new()
            }
        };
        if self.logs.is_none() {
            if matches!(self.pod.state, ReadState::Pending) {
                body(ui, self.page, |ui| {
                    let from = view.context.map_or("this context", |c| c.name.as_str());
                    let region = crate::skeleton::Region {
                        what: "the pod's containers",
                        from,
                        since: Some(self.pod_asked),
                    };
                    crate::skeleton::block(ui, &view.theme, &region, (6, false));
                });
                return;
            }
            let container = self
                .logs_container
                .take()
                .or_else(|| containers.first().cloned());
            self.logs = Some(LogsView::new(api, &self.target, container));
        }
        if let Some(logs) = &mut self.logs {
            logs.show(
                ui,
                &LogsCtx {
                    theme: view.theme,
                    context,
                    containers: &containers,
                    api,
                },
            );
        }
    }
}
