//! The app's side of the UX recheck (`docs/plans/ux-recheck.md`): Refresh and Reconnect.
//!
//! `lens-api` has no reconnect call, attempt count or retry time for a watch, so Refresh and
//! Reconnect restart the open context's list watches (replacing a watch drops it, which cancels
//! it, rule D4). Nothing else of the context is reset: the scope, the selection and the open
//! screen stay.

use super::Running;

impl Running {
    /// Restarts the open context's namespace, pod, deployment, node and event watches.
    pub(super) fn reconnect(&mut self) {
        let Some(id) = self.current.clone() else {
            return;
        };
        self.namespaces = Some(self.api.watch_namespaces(&id));
        self.namespaces_started = Some(self.clock.now());
        self.start_pods();
        self.start_deployments();
        self.start_nodes();
        self.start_events();
    }
}
