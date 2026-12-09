//! Wave 36 on `Api`: the update check and the Git host token (rule F7). Both are explicit user
//! actions (rule D6): the check runs when the user turns Weekly on and then at most once a week
//! while it is on; the token is checked when the user presses Connect. Nothing else here sends.

use super::{Api, Ticket};
use crate::external::secret::Secret;
use crate::web::WebClient;
use crate::web::git_host::{self, GitHostError, TokenStore};
use crate::web::updates::{self, UpdateOutcome};
use kubecortex_core::{GitHostLink, UpdateCheck};
use std::sync::Arc;

/// Seven days, in seconds: how often Weekly asks.
pub const UPDATE_INTERVAL_SECS: i64 = 7 * 24 * 60 * 60;

/// The clients and addresses the update check and the Git host use.
pub(super) struct WebState {
    pub(super) client: Arc<dyn WebClient>,
    pub(super) tokens: Arc<dyn TokenStore>,
    pub(super) feed: String,
    pub(super) github_api: String,
}

impl WebState {
    pub(super) fn real() -> Self {
        Self {
            client: Arc::new(crate::web::HttpClient::new(crate::OfflineGate::new(), true)),
            tokens: Arc::new(git_host::OsTokenStore),
            feed: updates::RELEASE_FEED_URL.to_owned(),
            github_api: git_host::GITHUB_API.to_owned(),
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
    pub fn set_web(
        &mut self,
        client: Arc<dyn WebClient>,
        tokens: Arc<dyn TokenStore>,
        feed: String,
        github_api: String,
    ) {
        self.web = WebState {
            client,
            tokens,
            feed,
            github_api,
        };
    }

    /// The injection point of tests and headless renders: replaces the update feed, the GitHub API, the HTTP client and the token store (tests and
    /// headless renders point them at a loopback server and a map).
    #[must_use]
    pub fn with_web(
        mut self,
        client: Arc<dyn WebClient>,
        tokens: Arc<dyn TokenStore>,
        feed: String,
        github_api: String,
    ) -> Self {
        self.web = WebState {
            client,
            tokens,
            feed,
            github_api,
        };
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

    /// Checks `token` with GitHub, and only when it names a login keeps it in the OS keychain and
    /// the login in the settings. Nothing is kept when any step fails.
    pub fn git_host_connect(&self, token: Secret) -> Ticket<Result<GitHostLink, GitHostError>> {
        let (client, api) = (Arc::clone(&self.web.client), self.web.github_api.clone());
        let (tokens, store) = (Arc::clone(&self.web.tokens), self.settings_store());
        let now = seconds(self.now());
        self.spawn_ticket(tracing::info_span!("git_host_connect"), async move {
            if token.is_blank() {
                return Err(GitHostError::Empty);
            }
            let login = git_host::whose(client.as_ref(), &api, &token).await?;
            let kept = tokio::task::spawn_blocking(move || tokens.set(&token))
                .await
                .map_err(|_| GitHostError::Settings("saving was cancelled".to_owned()))?;
            kept?;
            let link = git_host::link(login, now);
            let saved = link.clone();
            store
                .update(move |s| s.git_host = Some(saved))
                .map_err(|e| GitHostError::Settings(e.to_string()))?;
            Ok(link)
        })
    }

    /// Remove: deletes the token from the keychain, then forgets the link. When the keychain
    /// cannot delete, the link stays, so the pane never says "not connected" over a kept token.
    pub fn git_host_remove(&self) -> Ticket<Result<(), GitHostError>> {
        let (tokens, store) = (Arc::clone(&self.web.tokens), self.settings_store());
        self.spawn_ticket(tracing::info_span!("git_host_remove"), async move {
            let deleted = tokio::task::spawn_blocking(move || tokens.delete())
                .await
                .map_err(|_| GitHostError::Settings("removing was cancelled".to_owned()))?;
            deleted?;
            store
                .update(|s| s.git_host = None)
                .map(|_| ())
                .map_err(|e| GitHostError::Settings(e.to_string()))
        })
    }
}

#[cfg(test)]
mod tests;
