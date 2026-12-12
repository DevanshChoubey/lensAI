//! Wave 36: the update check of Settings (rule F7). The network is the API's, on its runtime
//! (rule D1); this asks, polls and puts each answer into the screen. Nothing is asked unless the
//! user chose Weekly (it then asks when it is due; rule D6, F6).

use super::Running;
use kubecortex_api::{Ticket, TicketPoll, UpdateOutcome, update_due};
use kubecortex_core::UpdateCheck;

/// The version this build is, for the update check.
const THIS_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The open ticket.
#[derive(Default)]
pub(super) struct WebTickets {
    update: Option<Ticket<UpdateOutcome>>,
    /// The due check was asked once in this run (a failed one waits for the next start).
    due_asked: bool,
}

impl WebTickets {
    /// Whether anything is out (the app keeps repainting until it is not).
    pub(super) fn busy(&self) -> bool {
        self.update.is_some()
    }
}

impl Running {
    /// Off or Weekly was chosen.
    pub(super) fn update_choose(&mut self, choice: UpdateCheck) {
        self.write(|s| s.update_check = choice);
        if choice == UpdateCheck::Weekly {
            self.update_ask();
        }
    }

    fn update_ask(&mut self) {
        if self.w7.web.update.is_some() {
            return;
        }
        self.w7.web.update = Some(self.api.update_check(THIS_VERSION));
        if let Some(screen) = self.w7.settings.as_mut() {
            screen.web().update_asked();
        }
    }

    /// Once a frame: the weekly check when it is due, and the answers that have come.
    pub(super) fn poll_web(&mut self, ctx: &egui::Context) {
        if !self.w7.web.due_asked {
            let s = self.api.settings_store().settings();
            let now = self
                .api
                .now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
            self.w7.web.due_asked = true;
            if update_due(s.update_check, s.update_last_checked, now) {
                self.update_ask();
            }
        }
        if let Some(ticket) = &mut self.w7.web.update {
            match ticket.poll() {
                TicketPoll::Pending => {}
                TicketPoll::Ready(outcome) => {
                    self.w7.web.update = None;
                    if let Some(screen) = self.w7.settings.as_mut() {
                        screen.web().update_answered(outcome);
                    }
                }
                TicketPoll::Lost => self.w7.web.update = None,
            }
        }
        if self.w7.web.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
}
