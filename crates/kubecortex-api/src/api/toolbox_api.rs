//! Wave 36 on `Api`: the Toolbox screen (rule F7). Reading is free of network and of clusters; an
//! install is the one thing here that downloads, and only when the user pressed Install (rule D6).

use super::{Api, Ticket};
use crate::toolbox::{self, Installed, Tool, ToolboxError, ToolboxHost, ToolboxReport};
use std::sync::Arc;

impl Api {
    /// The injection point of tests and headless renders: the machine the Toolbox reads and
    /// installs on (production uses [`crate::SystemToolbox`], which `Api::new` sets).
    #[must_use]
    pub fn with_toolbox(mut self, host: Arc<dyn ToolboxHost>) -> Self {
        self.toolbox = host;
        self
    }

    /// [`Api::with_toolbox`] on an `Api` that is already built (an app under test).
    pub fn set_toolbox(&mut self, host: Arc<dyn ToolboxHost>) {
        self.toolbox = host;
    }

    /// [`Api::with_app_log`] on an `Api` that is already built (an app under test).
    pub fn set_app_log(&mut self, log: Arc<crate::applog::AppLog>) {
        self.app_log = log;
    }

    /// The injection point of tests and headless renders: the log the App log screen shows
    /// (production shows [`crate::applog::global`], which the app's `tracing` layer feeds).
    #[must_use]
    pub fn with_app_log(mut self, log: Arc<crate::applog::AppLog>) -> Self {
        self.app_log = log;
        self
    }

    /// The App log's lines, newest first. Nothing is read from disk or the network.
    #[must_use]
    pub fn app_log(&self) -> Vec<crate::applog::LogLine> {
        self.app_log.newest_first()
    }

    /// Reads the Toolbox's two panels: which tools are found, and the auth plugins the kubeconfigs
    /// use. Runs no plugin and touches no network.
    pub fn toolbox_report(&self) -> Ticket<ToolboxReport> {
        let host = Arc::clone(&self.toolbox);
        self.spawn_ticket(tracing::info_span!("toolbox_report"), async move {
            tokio::task::spawn_blocking(move || toolbox::read(host.as_ref()))
                .await
                .unwrap_or_default()
        })
    }

    /// Installs `tool` from its vendor after the user pressed Install: downloads it, checks the
    /// vendor's SHA-256 and only then places it. Nothing is placed when any step fails.
    pub fn toolbox_install(&self, tool: Tool) -> Ticket<Result<Installed, ToolboxError>> {
        let host = Arc::clone(&self.toolbox);
        self.spawn_ticket(tracing::info_span!("toolbox_install"), async move {
            tokio::task::spawn_blocking(move || toolbox::install(host.as_ref(), tool))
                .await
                .map_err(|_| ToolboxError("the install stopped before it finished".to_owned()))?
        })
    }
}
