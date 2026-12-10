//! A Helm release's hooks (Wave 39, feature 10): which hook runs on which event, its weight and
//! delete policy, and how its last run ended, as Helm stored them in the release document's
//! `hooks` array. Provenance (observed 2026-12-10): Helm `pkg/release/hook.go` v3.19.0 and
//! `pkg/release/v1/hook.go` v4.0.0 (the fields `name`, `kind`, `path`, `events`, `last_run`,
//! `weight`, `delete_policies`; the phases Unknown, Running, Succeeded, Failed) and
//! `pkg/release/release.go` v3.19.0 (`Hooks []*Hook` json `hooks`).

use crate::ReleaseRef;
use std::time::SystemTime;

/// How a hook's last run ended, as Helm recorded it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookPhase {
    /// Helm recorded no run: the hook has not run for this revision.
    NotRun,
    /// Helm's `Unknown`.
    Unknown,
    /// Helm's `Running`.
    Running,
    /// Helm's `Succeeded`.
    Succeeded,
    /// Helm's `Failed`.
    Failed,
    /// A phase this version does not know, as written.
    Unrecognized(String),
}

impl HookPhase {
    /// Reads Helm's phase text.
    pub fn from_helm(text: &str) -> Self {
        match text {
            "" => Self::NotRun,
            "Unknown" => Self::Unknown,
            "Running" => Self::Running,
            "Succeeded" => Self::Succeeded,
            "Failed" => Self::Failed,
            other => Self::Unrecognized(other.to_owned()),
        }
    }

    /// The word the screen shows.
    pub fn label(&self) -> &str {
        match self {
            Self::NotRun => "Not run",
            Self::Unknown => "Unknown",
            Self::Running => "Running",
            Self::Succeeded => "Succeeded",
            Self::Failed => "Failed",
            Self::Unrecognized(text) => text,
        }
    }
}

/// One hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseHook {
    /// The object's name.
    pub name: String,
    /// The object's kind (Job, Pod, ...).
    pub kind: String,
    /// The chart template it came from.
    pub path: String,
    /// The events it runs on (`pre-upgrade`, `post-upgrade`, ...), as written.
    pub events: Vec<String>,
    /// Helm's weight (0 when unset).
    pub weight: i32,
    /// `helm.sh/hook-delete-policy` values, as written. Empty means Helm's default.
    pub delete_policies: Vec<String>,
    /// How the last run ended.
    pub phase: HookPhase,
    /// When the last run started, when Helm recorded it.
    pub started_at: Option<SystemTime>,
    /// When it completed, when Helm recorded it.
    pub completed_at: Option<SystemTime>,
}

/// The hooks of one revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseHooks {
    /// The release.
    pub release: ReleaseRef,
    /// The revision they belong to.
    pub revision: i64,
    /// The hooks, by weight and then name.
    pub hooks: Vec<ReleaseHook>,
}

impl ReleaseHooks {
    /// Hooks whose last run failed, in table order.
    pub fn failed(&self) -> Vec<&ReleaseHook> {
        self.hooks
            .iter()
            .filter(|h| h.phase == HookPhase::Failed)
            .collect()
    }

    /// How many hooks are running.
    pub fn running(&self) -> usize {
        self.hooks
            .iter()
            .filter(|h| h.phase == HookPhase::Running)
            .count()
    }
}

#[cfg(test)]
mod tests {
    //! Provenance: `observed` 2026-12-10 from Helm `pkg/release/hook.go` (phase names).
    use super::HookPhase;

    #[test]
    fn helms_phase_words_map_and_an_empty_phase_is_not_run() {
        assert_eq!(HookPhase::from_helm(""), HookPhase::NotRun);
        assert_eq!(HookPhase::from_helm("Unknown"), HookPhase::Unknown);
        assert_eq!(HookPhase::from_helm("Running"), HookPhase::Running);
        assert_eq!(HookPhase::from_helm("Succeeded"), HookPhase::Succeeded);
        assert_eq!(HookPhase::from_helm("Failed"), HookPhase::Failed);
        assert_eq!(
            HookPhase::from_helm("Paused"),
            HookPhase::Unrecognized("Paused".to_owned())
        );
        assert_eq!(HookPhase::from_helm("Paused").label(), "Paused");
    }
}
