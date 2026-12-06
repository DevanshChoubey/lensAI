//! The SRE twin's engine (Wave 8), on the `Api` like the UI (rules C2, C5).
//!
//! The twin only detects, groups and remembers on its own. **The model is contacted in exactly
//! one place: [`investigate`], reached from `Api::twin_investigate`, which the UI calls when the
//! user presses a button (rule D6).** Nothing here that runs by itself ([`TwinTick`], the data,
//! the store, the views, memory, policy) holds a `Provider`; a test reads those files and fails
//! if the word appears, and a recording provider sees zero calls until a press.
//!
//! The twin is propose-only (rule A10): its proposals are Wave 7's closed `ProposalKind`s, reviewed
//! through the same checks a click makes and confirmed by a person in the normal dialog, with
//! `Origin::Twin`. Nothing in this module's public surface can confirm, or runs an action.
//!
//! Step 0 implements every flow against fixtures; the real halves (detectors A8, runner B8,
//! investigation loop C8, memory D8, policy E8) return `Unsupported { "not built yet" }` or work
//! on the fixture seed. See `docs/plans/wave-8.md`, "Step 0 as built".

mod data;
pub(crate) mod investigate;
mod landing;
mod memory;
mod policy;
mod review;
#[cfg(any(test, feature = "fixtures"))]
mod seed;
#[cfg(any(test, feature = "fixtures"))]
mod seed_data;
mod store;
#[cfg(all(test, feature = "fixtures"))]
pub(crate) mod tests;
mod tick;
mod view;

#[cfg(any(test, feature = "fixtures"))]
pub(crate) use data::Registered;
pub(crate) use data::{TwinData, locked};
pub use investigate::{InvestigationPoll, InvestigationTicket};
pub(crate) use investigate::{abort, finish_ok, preflight};
pub(crate) use landing::landing_refusal;
pub(crate) use landing::{GitMarks, landing_of};
pub(crate) use memory::{
    add_fact, edit_baseline, forget, import_runbook, remember_outcome, reset_baseline,
};
pub(crate) use policy::apply as apply_policy;
pub(crate) use review::{
    Checked, Ended, check as check_review, decline, out_of_date as mark_out_of_date, record_outcome,
};
pub use store::{Loaded, SCHEMA_VERSION, TwinStore};
pub use tick::TwinTick;
pub(crate) use view::{build as build_view, findings as list_findings, idle_reason};

#[cfg(any(test, feature = "fixtures"))]
pub use seed::TwinSeed;

use kubecortex_core::AssistantError;
use std::sync::{Arc, Mutex, Weak};

/// Whether the twin has an engine behind it yet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Engine {
    /// Detectors and the runner are not built: every flow that needs them is `Unsupported`.
    NotBuilt,
    /// The fixture seed stands in for the detectors.
    #[cfg(any(test, feature = "fixtures"))]
    Fixture,
}

/// The state `Api` holds for the twin: one field.
pub(crate) struct TwinState {
    pub(crate) data: Arc<Mutex<TwinData>>,
    pub(crate) marks: Arc<Mutex<GitMarks>>,
    pub(crate) engine: Engine,
    runs: Mutex<Vec<Weak<crate::assistant::TurnShared>>>,
    pub(crate) store: Option<Arc<Mutex<TwinStore>>>,
}

impl TwinState {
    pub(crate) fn new() -> Self {
        Self {
            data: Arc::default(),
            marks: Arc::default(),
            engine: Engine::NotBuilt,
            runs: Mutex::default(),
            store: None,
        }
    }

    pub(crate) fn track(&self, shared: &Arc<crate::assistant::TurnShared>) {
        let mut runs = locked(&self.runs);
        runs.retain(|w| w.strong_count() > 0);
        runs.push(Arc::downgrade(shared));
    }

    /// Cancels every running investigation (pause, lock): nothing is written for them.
    pub(crate) fn cancel_runs(&self, why: &AssistantError) {
        let runs = std::mem::take(&mut *locked(&self.runs));
        for shared in runs.iter().filter_map(Weak::upgrade) {
            shared.cancel(why.clone());
        }
    }

    /// Writes what the store holds, best effort: a failure is shown on Twin home as an issue and
    /// never loses the in-memory state.
    pub(crate) fn persist(&self) {
        let Some(store) = &self.store else { return };
        let mut data = locked(&self.data);
        let store = locked(store);
        let incidents: Vec<_> = data.incidents.values().cloned().collect();
        let findings: Vec<_> = data.findings.values().cloned().collect();
        let mut activity = data.activity.clone();
        activity.reverse();
        let results = [
            ("incidents.json", store.save_incidents(&incidents)),
            ("findings.json", store.save_findings(&findings)),
            ("memory.json", store.save_memory(&data.memory)),
            ("activity.jsonl", store.save_activity(&activity)),
        ];
        data.issues
            .retain(|i| !results.iter().any(|(f, _)| *f == i.file));
        for (file, result) in results {
            if let Err(e) = result {
                data.issues.push(kubecortex_core::TwinIssue {
                    file: file.to_owned(),
                    reason: e.to_string(),
                });
            }
        }
    }
}
