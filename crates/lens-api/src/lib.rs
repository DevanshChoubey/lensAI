//! The one facade the app, the CLI and the MCP server use to reach clusters (rules C2, C5).
//!
//! It is the only crate that imports `srelens_*`. It exposes the backend's capability catalog
//! with each capability's risk, and [`Api`]: requests that return a [`Ticket`] and watches that
//! return a [`Watch`], both polled each frame (rules D1 to D4), over a [`ClusterBackend`].

use lens_core::ActionRisk;

mod actions;
mod api;
mod backend;
#[doc(hidden)]
mod delegate;
#[cfg(feature = "fixtures")]
mod fixture_backend;
mod kubeconfig;
mod logs;
mod reveal;
mod srelens_backend;

pub use actions::{ActionPlan, Confirmation};
pub use api::{
    Api, ApiError, KindSource, OverviewSources, ProblemSources, Ticket, TicketPoll, Watch,
};
pub use backend::{BackendError, BoxFuture, ClusterBackend, Repaint, WatchSink};
#[cfg(feature = "fixtures")]
pub use fixture_backend::{
    ActionBehavior, FIXTURE_RESOURCE_VERSION, FixtureBackend, LogStep, RevealBehavior, Scenario,
    Step, fixture_epoch,
};
pub use kubeconfig::kubeconfig_paths;
pub use logs::{DEFAULT_LOG_CAPACITY, LogRequest, LogSink, LogStream};
pub use reveal::{REVEAL_LIFETIME, RevealCheck, RevealPermission, RevealPlan, Revealed};
pub use srelens_backend::SrelensBackend;

/// One backend capability, as the app may list it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct CapabilityInfo {
    /// The capability id, for example `k8s.listResource`.
    pub id: String,
    /// What the capability can do to a cluster (rule A4).
    pub risk: ActionRisk,
    /// Whether srelens itself stops this capability at a consent step. srelens also gates some
    /// writes and secret reads, so this can be true when `risk` alone would not require it.
    pub backend_requires_confirm: bool,
}

impl CapabilityInfo {
    /// Whether a call must pass the confirmation gate: when our rule (A4) or the backend says so.
    /// lens-oss never confirms less than srelens does.
    pub fn needs_confirmation(&self) -> bool {
        self.backend_requires_confirm || self.risk.needs_confirmation()
    }
}

/// Every capability the pinned srelens backend registers, sorted by id (rule A7).
pub fn capabilities() -> Vec<CapabilityInfo> {
    let mut out: Vec<CapabilityInfo> = srelens_registry::capability_catalog()
        .into_iter()
        .map(|entry| CapabilityInfo {
            risk: risk_of(entry.read_only, entry.destructive),
            backend_requires_confirm: entry.requires_confirm,
            id: entry.id,
        })
        .collect();
    out.sort();
    out
}

/// Maps srelens's annotation flags to an [`ActionRisk`]. Destructive wins over read-only, so a
/// contradictory pair of flags never makes an action look safer than the backend marked it.
fn risk_of(read_only: bool, destructive: bool) -> ActionRisk {
    match (read_only, destructive) {
        (_, true) => ActionRisk::Destructive,
        (false, false) => ActionRisk::Write,
        (true, false) => ActionRisk::Read,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_has_the_core_resource_capabilities() {
        // provenance: observed in the srelens desktop log at the pinned rev e46211d0
        // (2026-11-28), which named k8s.listResource and k8s.listNamespaces.
        let ids: Vec<String> = capabilities().into_iter().map(|c| c.id).collect();
        assert!(ids.iter().any(|id| id == "k8s.listResource"));
        assert!(ids.iter().any(|id| id == "k8s.listNamespaces"));
    }

    #[test]
    fn catalog_is_sorted() {
        // provenance: derived from rule A7 (deterministic output).
        let caps = capabilities();
        let mut sorted = caps.clone();
        sorted.sort();
        assert_eq!(caps, sorted);
    }

    #[test]
    fn every_destructive_capability_needs_confirmation() {
        // provenance: derived from rule A4: destructive actions are always confirmed.
        for cap in capabilities() {
            if cap.risk == ActionRisk::Destructive {
                assert!(cap.needs_confirmation(), "{} is not confirmed", cap.id);
            }
        }
    }

    #[test]
    fn backend_confirmation_is_never_dropped() {
        // provenance: derived from srelens CatalogEntry::requires_confirm docs (rev e46211d0):
        // mutating and sensitive-read capabilities are gated even when not destructive.
        for cap in capabilities() {
            if cap.backend_requires_confirm {
                assert!(cap.needs_confirmation(), "{} lost its confirmation", cap.id);
            }
        }
    }

    #[test]
    fn destructive_wins_over_read_only() {
        // provenance: derived from rule A4: a contradictory flag pair takes the higher risk.
        assert_eq!(risk_of(true, true), ActionRisk::Destructive);
        assert_eq!(risk_of(false, true), ActionRisk::Destructive);
        assert_eq!(risk_of(false, false), ActionRisk::Write);
        assert_eq!(risk_of(true, false), ActionRisk::Read);
    }
}
