//! Wave 36: the update check and the Git host token of Settings (rule F7). The network and the
//! keychain are the API's, on its runtime (rule D1); this asks, polls and puts each answer into
//! the screen. Nothing is asked unless the user chose Weekly (it then asks when it is due) or
//! pressed Connect (rule D6, F6).

use super::Running;
use kubecortex_api::{GitHostError, Ticket, TicketPoll, UpdateOutcome, update_due};
use kubecortex_core::{GitHostLink, UpdateCheck};

/// The version this build is, for the update check.
const THIS_VERSION: &str = env!("CARGO_PKG_VERSION");

/// The open tickets.
#[derive(Default)]
pub(super) struct WebTickets {
    update: Option<Ticket<UpdateOutcome>>,
    connect: Option<Ticket<Result<GitHostLink, GitHostError>>>,
    remove: Option<Ticket<Result<(), GitHostError>>>,
    /// The due check was asked once in this run (a failed one waits for the next start).
    due_asked: bool,
}

impl WebTickets {
    /// Whether anything is out (the app keeps repainting until it is not).
    pub(super) fn busy(&self) -> bool {
        self.update.is_some() || self.connect.is_some() || self.remove.is_some()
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

    /// Connect: the token goes to GitHub for a check, then to the keychain.
    pub(super) fn git_host_connect(&mut self, token: kubecortex_api::ExternalSecret) {
        self.w7.web.connect = Some(self.api.git_host_connect(token));
    }

    /// Remove: the token leaves the keychain, then the link.
    pub(super) fn git_host_remove(&mut self) {
        self.w7.web.remove = Some(self.api.git_host_remove());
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
        if let Some(ticket) = &mut self.w7.web.connect {
            let answer = match ticket.poll() {
                TicketPoll::Pending => None,
                TicketPoll::Ready(answer) => Some(answer.err()),
                TicketPoll::Lost => Some(Some(GitHostError::Settings(
                    "connecting stopped before it answered".to_owned(),
                ))),
            };
            if let Some(error) = answer {
                self.w7.web.connect = None;
                if let Some(screen) = self.w7.settings.as_mut() {
                    screen.web().connect_answered(error.as_ref());
                }
            }
        }
        if let Some(ticket) = &mut self.w7.web.remove {
            let answer = match ticket.poll() {
                TicketPoll::Pending => None,
                TicketPoll::Ready(answer) => Some(answer.err()),
                TicketPoll::Lost => Some(Some(GitHostError::Settings(
                    "removing stopped before it answered".to_owned(),
                ))),
            };
            if let Some(error) = answer {
                self.w7.web.remove = None;
                if let Some(screen) = self.w7.settings.as_mut() {
                    screen.web().remove_answered(error.as_ref());
                }
            }
        }
        if self.w7.web.busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(100));
        }
    }
}
