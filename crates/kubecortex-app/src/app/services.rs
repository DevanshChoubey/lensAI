//! The Wave 7 services an app is built with.

use std::sync::Arc;

/// The Wave 7 services an app is built with. Each is optional: what is left out is the API's
/// default (no settings file, no system sign-in, no provider).
///
/// The default never reaches the machine's system keychain: tests, examples and any code that
/// writes `Services::default()` get an in-memory vault that reports no keychain. Only the real
/// app binary asks for the system keychain, by name, with [`Services::with_system_keychain`].
pub struct Services {
    /// Where `settings.toml` is read and written.
    pub settings: Option<Arc<kubecortex_api::SettingsStore>>,
    /// The system sign-in the lock asks for. Without one the lock is disabled.
    pub authenticator: Option<Arc<dyn kubecortex_api::Authenticator>>,
    /// The assistant's provider and what it reads.
    pub assistant: Option<kubecortex_api::AssistantParts>,
    /// The key vault. The default is an in-memory one with no keychain; see
    /// [`Services::with_system_keychain`].
    pub vault: Option<kubecortex_api::KeyVault>,
}

impl Default for Services {
    fn default() -> Self {
        Self {
            settings: None,
            authenticator: None,
            assistant: None,
            // An in-memory vault with no keychain, where this build can name one (tests, the
            // fixtures and the demo build). A build with neither leaves the choice to the caller.
            #[cfg(any(test, feature = "demo"))]
            vault: Some(kubecortex_api::KeyVault::memory_unavailable()),
            #[cfg(not(any(test, feature = "demo")))]
            vault: None,
        }
    }
}

impl Services {
    /// Uses the operating system's keychain for the API key. Only the real app's start-up calls
    /// this.
    #[must_use]
    pub fn with_system_keychain(mut self) -> Self {
        self.vault = Some(kubecortex_api::KeyVault::Os);
        self
    }

    pub(super) fn apply(self, mut api: kubecortex_api::Api) -> kubecortex_api::Api {
        if let Some(settings) = self.settings {
            api = api.with_settings(settings);
        }
        if let Some(authenticator) = self.authenticator {
            api = api.with_authenticator(authenticator);
        }
        if let Some(parts) = self.assistant {
            api = api.with_assistant(parts);
        }
        if let Some(vault) = self.vault {
            api = api.with_key_vault(vault);
        }
        api
    }
}
