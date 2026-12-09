//! The Wave 7 services an app is built with.

use std::sync::Arc;

/// The Wave 7 services an app is built with. Each is optional: what is left out is the API's
/// default (no settings file, no system sign-in).
#[derive(Default)]
pub struct Services {
    /// Where `settings.toml` is read and written.
    pub settings: Option<Arc<kubecortex_api::SettingsStore>>,
    /// The system sign-in the lock asks for. Without one the lock is disabled.
    pub authenticator: Option<Arc<dyn kubecortex_api::Authenticator>>,
}

impl Services {
    pub(super) fn apply(self, mut api: kubecortex_api::Api) -> kubecortex_api::Api {
        if let Some(settings) = self.settings {
            api = api.with_settings(settings);
        }
        if let Some(authenticator) = self.authenticator {
            api = api.with_authenticator(authenticator);
        }
        api
    }
}
