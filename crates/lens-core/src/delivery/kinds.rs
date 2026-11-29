//! Which delivery kinds a context serves: the per-kind answer behind a tool's presence, so one
//! missing CRD (for example Rollouts) is shown as exactly that and not as the tool being absent.

use crate::operators::{CrdSeen, KindProbe, OperatorPresence};
use serde::{Deserialize, Serialize};

/// What the app can read of one delivery kind.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KindPresence {
    /// The kind's name.
    pub kind: String,
    /// Whether the CRD is installed, in a version the app knows, or why not (rule A1).
    pub presence: OperatorPresence,
}

impl KindPresence {
    /// Judges one kind from what discovery returned for its CRD.
    pub fn judge(probe: &KindProbe, seen: CrdSeen) -> Self {
        Self {
            kind: probe.label.clone(),
            presence: OperatorPresence::judge_kind(probe, seen),
        }
    }
}
