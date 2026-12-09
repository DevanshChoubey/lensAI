//! Wave 36: the External URL actions of Settings > Context and the tickets they leave open. The
//! keychain and the network are the API's, on its runtime (rule D1); this only asks, polls and
//! puts each answer into the screen's form.

use super::Running;
use crate::screens::settings::TestState;
use kubecortex_api::{ExternalSecret, Ticket, TicketPoll};
use kubecortex_core::{ContextId, ExternalAuth, ExternalPrometheus, ExternalTest, QueryResult};

/// A save that waits for its secret to reach the keychain.
pub(super) struct PendingSave {
    context: ContextId,
    external: ExternalPrometheus,
    ticket: Ticket<Result<(), String>>,
}

/// The tickets of the External URL form.
#[derive(Default)]
pub(super) struct ExternalTickets {
    tests: Vec<(ContextId, Ticket<QueryResult<ExternalTest>>)>,
    saves: Vec<PendingSave>,
    saved: Vec<(ContextId, Ticket<Result<bool, String>>)>,
}

impl ExternalTickets {
    /// Whether anything is still out (the app keeps repainting until it is not).
    pub(super) fn busy(&self) -> bool {
        !(self.tests.is_empty() && self.saves.is_empty() && self.saved.is_empty())
    }
}

/// An answer, when it has come; `Err(())` when the ticket was lost.
fn take<T>(ticket: &mut Ticket<T>) -> Option<Result<T, ()>> {
    match ticket.poll() {
        TicketPoll::Pending => None,
        TicketPoll::Ready(value) => Some(Ok(value)),
        TicketPoll::Lost => Some(Err(())),
    }
}

impl Running {
    /// The Test button: asked on the API's runtime; the form shows "Testing" until it answers.
    pub(super) fn external_test(
        &mut self,
        context: ContextId,
        external: ExternalPrometheus,
        secret: Option<ExternalSecret>,
    ) {
        let ticket = self.api.metrics_test_external(&context, external, secret);
        if let Some(screen) = self.w7.settings.as_mut() {
            screen.external().testing(context.as_str());
        }
        self.w7.external.tests.push((context, ticket));
    }

    /// The Save button: a typed secret goes to the keychain first, then the setting is written
    /// and the source checked.
    pub(super) fn external_save(
        &mut self,
        context: ContextId,
        external: ExternalPrometheus,
        secret: Option<ExternalSecret>,
    ) {
        match secret {
            Some(secret) => {
                let ticket = self
                    .api
                    .metrics_store_external_secret(&context, &external, secret);
                self.w7.external.saves.push(PendingSave {
                    context,
                    external,
                    ticket,
                });
            }
            None => self.external_use(&context, external),
        }
    }

    fn external_use(&mut self, context: &ContextId, external: ExternalPrometheus) {
        if let Err(error) = self.api.metrics_use_external(context, external) {
            self.w7.note = Some(format!("The External URL was not saved: {error}"));
        }
    }

    /// Asks the keychain whether the secret of `auth` is saved for `context`.
    pub(super) fn external_secret_saved(&mut self, context: ContextId, auth: &ExternalAuth) {
        let ticket = self.api.metrics_external_secret_saved(&context, auth);
        self.w7.external.saved.push((context, ticket));
    }

    /// Takes the answers that have come.
    pub(super) fn poll_external(&mut self) {
        let now = self.api.now();
        let mut tests = std::mem::take(&mut self.w7.external.tests);
        tests.retain_mut(|(context, ticket)| {
            let Some(answer) = take(ticket) else {
                return true;
            };
            let state = match answer {
                Ok(QueryResult::Value(found)) => TestState::Done(found.value, now),
                Ok(QueryResult::Unsupported { reason }) => TestState::Unavailable(reason),
                Ok(QueryResult::Error(error)) => TestState::Unavailable(error.message),
                Err(()) => {
                    TestState::Unavailable("The test stopped before it answered.".to_owned())
                }
            };
            if let Some(screen) = self.w7.settings.as_mut() {
                screen.external().tested(context.as_str(), state);
            }
            false
        });
        self.w7.external.tests = tests;

        let mut saves = std::mem::take(&mut self.w7.external.saves);
        let mut done = Vec::new();
        saves.retain_mut(|save| match take(&mut save.ticket) {
            None => true,
            Some(answer) => {
                done.push((save.context.clone(), save.external.clone(), answer));
                false
            }
        });
        self.w7.external.saves = saves;
        for (context, external, answer) in done {
            match answer {
                Ok(Ok(())) => self.external_use(&context, external),
                Ok(Err(error)) => {
                    self.w7.note =
                        Some(format!("The secret was not saved to the keychain: {error}"));
                }
                Err(()) => {
                    self.w7.note =
                        Some("Saving to the keychain stopped before it answered.".to_owned());
                }
            }
        }

        let mut asked = std::mem::take(&mut self.w7.external.saved);
        asked.retain_mut(|(context, ticket)| {
            let Some(answer) = take(ticket) else {
                return true;
            };
            if let (Ok(Ok(found)), Some(screen)) = (answer, self.w7.settings.as_mut()) {
                screen.external().secret_saved(context.as_str(), found);
            }
            false
        });
        self.w7.external.saved = asked;
    }
}
