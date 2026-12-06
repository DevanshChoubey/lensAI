//! Wave 30 (Delivery gaps) demo variants. Each starts from the demo with an hour's pause and
//! changes one context, so the demo itself (and every count derived from it) stays as it is.
//! Every name is fictional (rule E7).

use super::{FixtureBackend, Scenario, demo};
use kubecortex_core::{CrdSeen, OperatorFamily};
use std::time::Duration;

/// The `(group, plural)` keys of the Argo CD kinds the delivery screens read.
const ARGO_KINDS: [(&str, &str); 3] = [
    ("argoproj.io", "applications"),
    ("argoproj.io", "applicationsets"),
    ("argoproj.io", "appprojects"),
];

/// The demo contexts with an hour's pause, `staging-eu` changed by `change`.
fn staging_with(change: impl FnOnce(&mut Scenario)) -> FixtureBackend {
    let mut contexts = demo::contexts(Duration::from_secs(3600));
    if let Some((_, scenario)) = contexts.iter_mut().find(|(i, _)| i.id.0 == "staging-eu") {
        change(scenario);
    }
    FixtureBackend::new(contexts)
}

impl FixtureBackend {
    /// Like [`FixtureBackend::demo_dropping_after`] with an hour's pause, with `staging-eu` as a
    /// cluster without a readable Argo CD: its Application CRD is seen as `argo` says (absent, or
    /// served but forbidden) and no Argo CD object is scripted. Flux and Argo Rollouts are as in
    /// the demo. Wave 30: the `GitOps` list must not need Argo CD.
    pub fn demo_without_argo(argo: CrdSeen) -> Self {
        staging_with(|scenario| {
            let delivery = &mut scenario.delivery;
            for (group, plural) in ARGO_KINDS {
                delivery
                    .objects
                    .remove(&(group.to_owned(), plural.to_owned()));
            }
            if let Some(statuses) = &mut delivery.presence {
                for status in statuses
                    .iter_mut()
                    .filter(|s| s.family == OperatorFamily::ArgoCd)
                {
                    *status = super::delivery::judged(OperatorFamily::ArgoCd, argo.clone());
                }
            }
        })
    }
}
