//! Force sync: the one patch that asks the controller to refresh an ExternalSecret now.

use super::kinds::{EsoKind, EsoVersion, FORCE_SYNC_ANNOTATION};
use super::trace::Link;
use super::view::{EsyncView, items};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A force sync, ready to be dry-run and confirmed. Every sentence the confirmation shows is
/// here (rule C5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ForceSync {
    /// The version the object is addressed at.
    pub version: EsoVersion,
    /// The ExternalSecret's namespace.
    pub namespace: String,
    /// The ExternalSecret's name.
    pub name: String,
    /// The version the user was shown; the patch is bound to it.
    pub resource_version: String,
    /// The merge patch: only the `force-sync` annotation.
    pub patch: Value,
    /// One sentence naming what the patch does.
    pub effect: String,
    /// Things the user should read before confirming, from the engine.
    pub warnings: Vec<String>,
}

/// Why no force sync was made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ForceSyncRefused {
    /// The ExternalSecret is not in the view.
    NotFound,
}

impl EsyncView {
    /// Builds the force sync of the ExternalSecret `namespace/name`. `unix_seconds` is the
    /// value written, as in the documented `force-sync=$(date +%s)`.
    ///
    /// # Errors
    /// [`ForceSyncRefused::NotFound`] when the ExternalSecret is not in the view.
    pub fn force_sync(
        &self,
        namespace: &str,
        name: &str,
        unix_seconds: u64,
    ) -> Result<ForceSync, ForceSyncRefused> {
        let trace = self
            .trace(namespace, name)
            .ok_or(ForceSyncRefused::NotFound)?;
        let es = &trace.external_secret;
        let mut warnings = Vec::new();
        let store_name = match &trace.store {
            Link::Established { node, .. } => {
                if !node.ready.is_ready() {
                    warnings.push(format!(
                        "The store is not Ready: {} {} reports {}. The refresh will likely fail the same way until the store is fixed; the Secret keeps the data it has.",
                        node.kind.kind_name(),
                        node.name,
                        node.ready.describe(),
                    ));
                }
                format!("{} {}", node.kind.kind_name(), node.name)
            }
            Link::NotEstablished { reason } => {
                warnings.push(format!(
                    "The store was not found, so its state is unknown: {reason}."
                ));
                "its store".to_owned()
            }
        };
        if let super::status::RefreshState::NotPeriodic(why) = &es.refresh {
            warnings.push(format!(
                "This ExternalSecret is not refreshed on a schedule ({why:?}); whether it honours force-sync is the controller's decision."
            ));
        }
        let wait = es.refresh_interval.as_ref().map_or_else(String::new, |i| {
            format!(" instead of waiting for its {i} interval")
        });
        Ok(ForceSync {
            version: self.version,
            namespace: es.namespace.clone(),
            name: es.name.clone(),
            resource_version: es.resource_version.clone(),
            patch: json!({"metadata": {"annotations": {FORCE_SYNC_ANNOTATION: unix_seconds.to_string()}}}),
            effect: format!(
                "Sets the annotation {FORCE_SYNC_ANNOTATION} to {unix_seconds} on {} {}/{}, which asks the controller to fetch from {store_name} now{wait}. The values are never read.",
                EsoKind::ExternalSecret.kind_name(),
                es.namespace,
                es.name,
            ),
            warnings,
        })
    }

    /// Whether the view lists an ExternalSecret `namespace/name`.
    pub fn has_external_secret(&self, namespace: &str, name: &str) -> bool {
        items(&self.external_secrets)
            .iter()
            .any(|e| e.namespace == namespace && e.name == name)
    }
}
