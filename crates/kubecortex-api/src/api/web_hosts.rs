//! Wave 36 on `Api`: the update check (rule F7). It is an explicit user action (rule D6): the
//! check runs when the user turns Weekly on and then at most once a week while it is on. Nothing
//! else here sends.

use super::{Api, Ticket};
use crate::web::WebClient;
use crate::web::updates::{self, UpdateOutcome};
use kubecortex_core::UpdateCheck;
use std::sync::Arc;

/// Seven days, in seconds: how often Weekly asks.
pub const UPDATE_INTERVAL_SECS: i64 = 7 * 24 * 60 * 60;

/// The client and address the update check uses.
pub(super) struct WebState {
    pub(super) client: Arc<dyn WebClient>,
    pub(super) feed: String,
}

impl WebState {
    pub(super) fn real() -> Self {
        Self {
            client: Arc::new(crate::web::HttpClient::new(crate::OfflineGate::new(), true)),
            feed: updates::RELEASE_FEED_URL.to_owned(),
        }
    }
}

/// Whether Weekly is due: on, and never checked or a week since the last one. `last` and `now`
/// are seconds since 1970; a `last` in the future (clock moved back) counts as due.
#[must_use]
pub fn update_due(choice: UpdateCheck, last: Option<i64>, now: i64) -> bool {
    match choice {
        UpdateCheck::Off => false,
        UpdateCheck::Weekly => match last {
            None => true,
            Some(at) => now < at || now - at >= UPDATE_INTERVAL_SECS,
        },
    }
}

fn seconds(time: std::time::SystemTime) -> i64 {
    time.duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

impl Api {
    /// [`Api::with_web`] on an `Api` that is already built (an app under test).
    pub fn set_web(&mut self, client: Arc<dyn WebClient>, feed: String) {
        self.web = WebState { client, feed };
    }

    /// The injection point of tests and headless renders: replaces the update feed and the HTTP
    /// client (tests and headless renders point them at a loopback server).
    #[must_use]
    pub fn with_web(mut self, client: Arc<dyn WebClient>, feed: String) -> Self {
        self.web = WebState { client, feed };
        self
    }

    /// Asks the release feed whether a version newer than `current` exists, and records the time
    /// of the check in the settings (so Weekly asks once a week). Called only for an explicit
    /// action: turning Weekly on, "Check now", or a due Weekly check.
    pub fn update_check(&self, current: &str) -> Ticket<UpdateOutcome> {
        let (client, feed) = (Arc::clone(&self.web.client), self.web.feed.clone());
        let (store, now) = (self.settings_store(), seconds(self.now()));
        let current = current.to_owned();
        self.spawn_ticket(tracing::info_span!("update_check"), async move {
            let outcome = updates::check(client.as_ref(), &feed, &current).await;
            if let Err(error) = store.update(|s| s.update_last_checked = Some(now)) {
                tracing::warn!(%error, "the time of the update check was not saved");
            }
            outcome
        })
    }
}

#[cfg(test)]
mod tests;
