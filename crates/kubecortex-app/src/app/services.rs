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
    /// Where the record of turning production off is kept (rule A11). Without one nothing is
    /// recorded.
    pub audit: Option<Arc<dyn kubecortex_api::AuditSink>>,
    /// The machine the Toolbox reads and installs on. Without one, the real machine (tests and
    /// headless renders pass a fake, rule E4).
    pub toolbox: Option<Arc<dyn kubecortex_api::ToolboxHost>>,
    /// The log the App log shows. Without one, the process-wide log the `tracing` layer feeds.
    pub app_log: Option<Arc<kubecortex_api::applog::AppLog>>,
    /// What runs the Path tab's checks from this computer. Without one, the real network checks
    /// (tests and headless renders pass a scripted one, rule E4: nothing is sent).
    pub live_probe: Option<Arc<dyn kubecortex_api::LiveProbe>>,
}

impl Services {
    pub(super) fn apply(self, mut api: kubecortex_api::Api) -> kubecortex_api::Api {
        if let Some(settings) = self.settings {
            api = api.with_settings(settings);
        }
        if let Some(audit) = self.audit {
            api = api.with_audit(audit);
        }
        if let Some(authenticator) = self.authenticator {
            api = api.with_authenticator(authenticator);
        }
        if let Some(toolbox) = self.toolbox {
            api = api.with_toolbox(toolbox);
        }
        if let Some(log) = self.app_log {
            api = api.with_app_log(log);
        }
        if let Some(probe) = self.live_probe {
            api.set_live_probe(probe);
        }
        api
    }
}
