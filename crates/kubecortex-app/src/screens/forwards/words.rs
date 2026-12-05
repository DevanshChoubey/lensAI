//! The words of the Port forwards list. Every state word, tone, address and URL is the engine's
//! (`ForwardState::label`, `ForwardSummary::url`, rule C5); this module only lays them out and
//! says which button a state offers.

use kubecortex_core::{ForwardState, ForwardSummary, age_since};
use std::time::SystemTime;

/// The Local address cell: the listening address (also while reconnecting, which keeps its
/// port), or "not listening" while the engine reports none (starting, failed, stopped). Never built from the port that was asked for:
/// the engine says where it listens (rule A1).
pub(super) fn local_text(forward: &ForwardSummary) -> String {
    forward
        .local()
        .map_or_else(|| "not listening".to_owned(), |addr| addr.to_string())
}

/// The Open for cell, as the other screens write an age.
pub(super) fn open_for(forward: &ForwardSummary, now: SystemTime) -> String {
    age_since(forward.opened_at, now)
}

/// The Namespace cell: the target's namespace, or "cluster" for an object that has none.
pub(super) fn namespace_text(forward: &ForwardSummary) -> &str {
    forward.target.namespace.as_deref().unwrap_or("cluster")
}

/// Whether the forward is over: it listens on nothing and will not try again. An ended forward
/// is removed from the list; a live one is stopped first.
pub(super) fn ended(state: &ForwardState) -> bool {
    match state {
        ForwardState::Failed(_) | ForwardState::Stopped => true,
        ForwardState::Starting
        | ForwardState::Active { .. }
        | ForwardState::Reconnecting { .. } => false,
    }
}

/// The server's or the client's message of a failed forward, for the row and its tooltip.
pub(super) fn failure(state: &ForwardState) -> Option<String> {
    match state {
        ForwardState::Failed(error) => Some(error.message.clone()),
        ForwardState::Starting
        | ForwardState::Active { .. }
        | ForwardState::Reconnecting { .. }
        | ForwardState::Stopped => None,
    }
}

/// The line under the title: "3 forwards across all clusters".
pub(super) fn subtitle(count: usize) -> String {
    match count {
        0 => "No forwards".to_owned(),
        1 => "1 forward across all clusters".to_owned(),
        n => format!("{n} forwards across all clusters"),
    }
}

/// Why Copy URL and Open are off: the forward listens on nothing right now.
pub(super) const NO_URL: &str = "The forward is not listening, so there is no address to use.";
