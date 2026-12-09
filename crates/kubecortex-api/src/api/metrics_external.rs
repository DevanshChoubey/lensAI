//! Wave 36 on `Api`: saving, testing and forgetting an External URL. The secret part of the
//! credentials goes to the OS keychain on the background runtime (rule D1: the keychain blocks)
//! and nowhere else (rule D7); the setting holds the address and who signs in.

use super::{Api, Ticket};
use crate::external::secrets::{self, SecretKind};
use crate::external::{ExternalSecret, validate_url};
use crate::settings::SettingsError;
use kubecortex_core::{
    ContextId, ExternalAuth, ExternalPrometheus, ExternalTest, MetricsSource, QueryResult,
};
use std::sync::Arc;

/// Why an External URL was not saved.
#[derive(Debug, thiserror::Error)]
pub enum ExternalSaveError {
    /// The address or a field cannot be used; nothing changed.
    #[error("{0}")]
    Invalid(String),
    /// The settings file could not be written; nothing changed.
    #[error(transparent)]
    Settings(#[from] SettingsError),
}

/// What is wrong with `external`, if anything: the address, and the fields its auth needs.
fn invalid(external: &ExternalPrometheus) -> Option<String> {
    if let Err(reason) = validate_url(&external.url) {
        return Some(reason);
    }
    match &external.auth {
        ExternalAuth::None | ExternalAuth::Bearer => None,
        ExternalAuth::Basic { user } => user.is_empty().then(|| "enter the user name".to_owned()),
        ExternalAuth::SigV4 {
            region,
            credentials,
        } => {
            if region.is_empty() {
                return Some("enter the AWS region".to_owned());
            }
            match credentials {
                kubecortex_core::AwsCredentials::Profile { name } => {
                    name.is_empty().then(|| "enter the profile name".to_owned())
                }
                kubecortex_core::AwsCredentials::Keys { access_key_id } => access_key_id
                    .is_empty()
                    .then(|| "enter the access key ID".to_owned()),
            }
        }
    }
}

impl Api {
    /// Deletes, off the calling thread, the keychain items of `context` other than `keep`'s.
    pub(super) fn forget_external_secrets_except(
        &self,
        context: &ContextId,
        keep: Option<SecretKind>,
    ) {
        let (items, context) = (Arc::clone(&self.secret_items), context.0.clone());
        if let Some(handle) = self.handle() {
            let _detached = handle.spawn_blocking(move || {
                if let Err(error) = secrets::forget_except(items.as_ref(), &context, keep) {
                    tracing::warn!(%error, "an External URL secret could not be deleted");
                }
            });
        }
    }

    /// The Test button: `external` asked as typed, with `typed` as its secret (the keychain's
    /// item when `None`). Writes nothing; while Offline is on nothing is sent.
    pub fn metrics_test_external(
        &self,
        context: &ContextId,
        external: ExternalPrometheus,
        typed: Option<ExternalSecret>,
    ) -> Ticket<QueryResult<ExternalTest>> {
        if let Some(reason) = invalid(&external) {
            return self.spawn_ticket(
                tracing::info_span!("metrics_test_external", context = %context),
                async move { QueryResult::Unsupported { reason } },
            );
        }
        let fut = self
            .backend
            .prometheus_test_external(context, external, typed);
        self.spawn_ticket(
            tracing::info_span!("metrics_test_external", context = %context),
            fut,
        )
    }

    /// Keeps `secret` in the keychain for `context` under the kind `auth` needs. Run before
    /// [`Api::metrics_use_external`]. An auth with no secret keeps nothing and `Ok` follows. The
    /// address and sign-in are checked first, so a refused form leaves nothing in the keychain.
    pub fn metrics_store_external_secret(
        &self,
        context: &ContextId,
        external: &ExternalPrometheus,
        secret: ExternalSecret,
    ) -> Ticket<Result<(), String>> {
        let auth = &external.auth;
        let refused = invalid(external);
        let items = Arc::clone(&self.secret_items);
        let context = context.0.clone();
        let kind = SecretKind::of(auth);
        self.spawn_ticket(
            tracing::info_span!("metrics_store_external_secret"),
            async move {
                if let Some(reason) = refused {
                    return Err(reason);
                }
                let Some(kind) = kind else {
                    return Ok(());
                };
                tokio::task::spawn_blocking(move || {
                    secrets::save(items.as_ref(), &context, kind, &secret)
                        .map_err(|error| error.to_string())
                })
                .await
                .unwrap_or_else(|_| Err("saving to the keychain was cancelled".to_owned()))
            },
        )
    }

    /// Whether the keychain holds the secret `auth` needs for `context` (the pane says "saved in
    /// the keychain" and never shows it again). An auth with no secret is `Ok(true)`.
    pub fn metrics_external_secret_saved(
        &self,
        context: &ContextId,
        auth: &ExternalAuth,
    ) -> Ticket<Result<bool, String>> {
        let items = Arc::clone(&self.secret_items);
        let context = context.0.clone();
        let kind = SecretKind::of(auth);
        self.spawn_ticket(
            tracing::info_span!("metrics_external_secret_saved"),
            async move {
                let Some(kind) = kind else {
                    return Ok(true);
                };
                tokio::task::spawn_blocking(move || {
                    secrets::load(items.as_ref(), &context, kind)
                        .map(|found| found.is_some())
                        .map_err(|error| error.to_string())
                })
                .await
                .unwrap_or_else(|_| Err("reading the keychain was cancelled".to_owned()))
            },
        )
    }

    /// Deletes every keychain item External URL kept for `context` (the user went back to Auto,
    /// a Service or Off).
    pub fn metrics_forget_external_secrets(
        &self,
        context: &ContextId,
    ) -> Ticket<Result<(), String>> {
        let items = Arc::clone(&self.secret_items);
        let context = context.0.clone();
        self.spawn_ticket(
            tracing::info_span!("metrics_forget_external_secrets"),
            async move {
                tokio::task::spawn_blocking(move || {
                    secrets::forget(items.as_ref(), &context).map_err(|error| error.to_string())
                })
                .await
                .unwrap_or_else(|_| Err("the keychain delete was cancelled".to_owned()))
            },
        )
    }

    /// Saves `external` as the source of `context` and checks it. The address is validated first;
    /// a password in it is refused (rule D7).
    ///
    /// # Errors
    ///
    /// [`ExternalSaveError`]: `Invalid` for an address or field that cannot be used, `Settings`
    /// when the file cannot be written. Nothing changes then.
    pub fn metrics_use_external(
        &self,
        context: &ContextId,
        external: ExternalPrometheus,
    ) -> Result<(), ExternalSaveError> {
        if let Some(reason) = invalid(&external) {
            return Err(ExternalSaveError::Invalid(reason));
        }
        self.set_metrics_source(context, MetricsSource::External(external))?;
        Ok(())
    }
}
