//! The app's side of the UX recheck (`docs/plans/ux-recheck.md`): Refresh and Reconnect.
//!
//! `kubecortex-api` has no reconnect call, attempt count or retry time for a watch, so Refresh and
//! Reconnect restart the open context's list watches (replacing a watch drops it, which cancels
//! it, rule D4). Nothing else of the context is reset: the scope, the selection and the open
//! screen stay.

use super::Running;
use kubecortex_api::Watch;

impl Running {
    /// Restarts the open context's namespace, pod, deployment, node and event watches, and the
    /// watch of the generic list, Secrets or custom kind on screen.
    pub(super) fn reconnect(&mut self) {
        let Some(id) = self.current.clone() else {
            return;
        };
        let now = self.clock.now();
        let screen = self.shell.current().screen();
        let r = &mut self.rereading;
        r.namespaces
            .hold(self.namespaces.as_ref().and_then(Watch::latest), now);
        r.pods.hold(self.pods.as_ref().and_then(Watch::latest), now);
        r.deployments
            .hold(self.deployments.as_ref().and_then(Watch::latest), now);
        r.nodes
            .hold(self.nodes.as_ref().and_then(Watch::latest), now);
        r.events
            .hold(self.events.as_ref().and_then(Watch::latest), now);
        // The generic lists, Secrets and the open custom kind are read again too, keeping their
        // rows until the new watch answers.
        self.w4.refresh(&self.api, &id, screen, now);
        self.namespaces = Some(self.api.watch_namespaces(&id));
        self.namespaces_started = Some(self.clock.now());
        self.start_pods();
        self.start_deployments();
        self.start_nodes();
        self.start_events();
    }
}

impl Running {
    /// Does what a UX recheck key asks for (`C`, `F5`).
    pub(super) fn ux_key(&mut self, ctx: &egui::Context, action: crate::keymap::UxAction) {
        match action {
            crate::keymap::UxAction::ContextSwitcher => crate::shell::open_switcher(ctx),
            crate::keymap::UxAction::Refresh => {
                crate::screens::read_again(ctx);
                crate::screens::permissions_read_again(ctx);
                self.refresh();
            }
            // The Topology screen takes its zoom keys itself (`Scope::Topology`).
            crate::keymap::UxAction::ZoomIn
            | crate::keymap::UxAction::ZoomOut
            | crate::keymap::UxAction::ZoomFit => {}
        }
    }
}

impl Running {
    /// The start-of-frame step: a freshness line's Refresh or Reconnect button (UXR-F1).
    pub(super) fn ux_step(&mut self, ctx: &egui::Context) {
        if crate::shell::take_refresh_request(ctx) {
            crate::screens::read_again(ctx);
            crate::screens::permissions_read_again(ctx);
            self.refresh();
        }
    }

    /// Refresh or Reconnect, from a freshness line or `F5`: Helm reads its releases again (it has
    /// no watch); every other screen restarts the open context's watches.
    fn refresh(&mut self) {
        if self.shell.current().screen() == crate::shell::Screen::Helm {
            self.reread_helm();
        } else if let crate::shell::Screen::Ops(_) = self.shell.current().screen() {
            // The operator screens' watches and snapshots are opened again by `sync_wave11`.
            self.w11.refresh(self.clock.now());
        } else {
            self.reconnect();
        }
    }
}
