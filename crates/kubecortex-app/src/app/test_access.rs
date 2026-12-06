//! What the tests read of, and hand to, a running app.

use super::{App, Mode};

impl App {
    /// Asks for the instances of `crd` as the Custom resources screen will (tests only: that
    /// screen is a placeholder until its task lands).
    pub(crate) fn watch_custom_for_test(&mut self, crd: kubecortex_core::CrdKind) {
        if let Mode::Running(running) = &mut self.mode {
            running.w4.want_custom(Some(crd));
        }
    }

    /// The open operator confirmation's verb (tests only).
    pub(crate) fn ops_dialog(&self) -> Option<String> {
        match &self.mode {
            Mode::Unavailable(_) => None,
            Mode::Running(r) => r.confirm.ops_open().map(str::to_owned),
        }
    }

    /// The names the open bulk sync confirmation lists, in order (tests only).
    pub(crate) fn ops_bulk(&self) -> Option<Vec<String>> {
        match &self.mode {
            Mode::Unavailable(_) => None,
            Mode::Running(r) => r.confirm.ops_bulk(),
        }
    }

    /// Hands `request` over as an operator screen would (tests only: the backstops behind controls
    /// a screen no longer draws).
    pub(crate) fn request_ops(&mut self, request: crate::screens::ops::OpsRequest) {
        match &mut self.mode {
            Mode::Unavailable(_) => {}
            Mode::Running(r) => {
                r.ops_request(request);
            }
        }
    }

    /// The screen on show (tests only).
    pub(crate) fn current_nav(&self) -> Option<crate::shell::NavItem> {
        match &self.mode {
            Mode::Unavailable(_) => None,
            Mode::Running(r) => Some(r.shell.current()),
        }
    }

    /// What the screens and the confirmations remember, as `Debug` prints it (tests only: it
    /// must never hold a secret value, rule D7).
    pub(crate) fn state_debug(&self) -> String {
        match &self.mode {
            Mode::Unavailable(message) => message.clone(),
            Mode::Running(r) => format!("{:?} {:?}", r.screens, r.confirm),
        }
    }
}
