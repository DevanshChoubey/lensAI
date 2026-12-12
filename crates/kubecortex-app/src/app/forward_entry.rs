//! The detail panels' Forward buttons, and the pod detail's other events.
//!
//! Forward opens the same New forward dialog as the Port forwards screen's button, filled in for
//! the object: it goes to that screen and opens the dialog there. Nothing is started; the user
//! types the ports and presses Start forward (rule A4's spirit: a forward is the user's call).

use super::Running;
use crate::screens::{PodDetailEvent, Request};
use crate::shell::NavItem;
use kubecortex_api::{ChangeKind, ProductionVerdict};
use kubecortex_core::{Action as CoreAction, ObjectRef};

impl Running {
    /// Goes to Port forwards and opens the New forward dialog for `target`. `true` when the
    /// dialog opened; a kind that cannot be forwarded to leaves everything as it was.
    pub(super) fn open_forward(&mut self, target: &ObjectRef) -> bool {
        if !self.screens.open_forward_dialog(target) {
            return false;
        }
        self.go(NavItem::PortForwards);
        true
    }

    /// Once a frame: the Pods list's Delete selected asks for one confirmation per ticked pod,
    /// the next only after the one before closed. A cancel stops the rest.
    pub(super) fn bulk_delete_step(&mut self) {
        // Rule A11: the gate decides whether a pod delete is offered here; the list only shows it.
        let refusal = self.current.as_ref().and_then(|context| {
            match self.api.production_gate(context, ChangeKind::DeletePod) {
                ProductionVerdict::Allowed => None,
                ProductionVerdict::PullRequest => Some(format!(
                    "{context} is production: a pod delete goes through a pull request (A11)."
                )),
                ProductionVerdict::Unsupported { reason } => Some(reason),
            }
        });
        self.screens.set_pods_bulk_refusal(refusal);
        // A delete that was already on its way when the context changed ends here too; the ticks
        // are another context's by then.
        if let Some((pod, done)) = self.confirm.take_delete_end()
            && self.current.as_ref() == Some(&pod.context)
        {
            self.screens.pods_bulk_ended(&pod, done);
        }
        if let Some(context) = self.current.clone()
            && let Some(asked) = self.screens.pods_compare_take(&context)
        {
            let request = match asked {
                Ok((a, b)) => Request::Compare { a, b: Some(b) },
                Err(n) => Request::Notice(format!(
                    "Tick exactly two pods to compare them ({n} ticked)."
                )),
            };
            self.apply_request(request);
        }
        if self.confirm.is_open() {
            return;
        }
        let Some(context) = self.current.clone() else {
            return;
        };
        if let Some(pod) = self.screens.pods_bulk_next(&context) {
            self.confirm.request(&self.api, CoreAction::DeletePod, pod);
        }
    }

    /// Carries out what the pod detail screen asked for.
    pub(super) fn apply_detail(&mut self, event: &PodDetailEvent) {
        match event {
            PodDetailEvent::Close => {
                if self.screens.pods_step_back() {
                    self.detail = None;
                }
            }
            PodDetailEvent::Dismiss => self.detail = None,
            // The confirmation names context, namespace, kind, name and effect (rule A4).
            PodDetailEvent::Delete(target) => {
                self.confirm
                    .request(&self.api, CoreAction::DeletePod, target.clone());
            }
            PodDetailEvent::Evict(target) => {
                self.confirm
                    .request(&self.api, CoreAction::EvictPod, target.clone());
            }
            PodDetailEvent::Edit(target) => self.open_editor(target.clone()),
            PodDetailEvent::Shell(target) => self.open_pod_shell(target.clone()),
            PodDetailEvent::Forward(target) => {
                self.open_forward(target);
            }
            // wired after Task J merges: open the logs view for the container.
            PodDetailEvent::OpenLogs { .. } => {}
            PodDetailEvent::MetricsSettings(context) => self.open_metrics_settings(context),
            PodDetailEvent::MetricsUseCandidate { context, candidate } => {
                let saved = self.api.metrics_use_candidate(context, candidate);
                self.metrics_saved(saved);
            }
            PodDetailEvent::MetricsUsePortForward(context) => self.metrics_port_forward(context),
            PodDetailEvent::AskAiCli(target) => self.open_handoff(Some(target), false),
        }
    }

    /// What a node, workload or claim Metrics tab asked for: the same three as the pod tab's.
    pub(super) fn metrics_event(&mut self, event: crate::screens::metrics::MetricsEvent) {
        use crate::screens::metrics::MetricsEvent;
        match event {
            MetricsEvent::Settings(context) => self.open_metrics_settings(&context),
            MetricsEvent::UseCandidate { context, candidate } => {
                let saved = self.api.metrics_use_candidate(&context, &candidate);
                self.metrics_saved(saved);
            }
            MetricsEvent::UsePortForward(context) => self.metrics_port_forward(&context),
        }
    }
}
