//! What every Metrics tab shares (Wave 16 pod tab, Wave 17 node, workload and claim tabs): the
//! words, the source states, the unanswered card, and the events a tab sends to the app.

pub(crate) mod card;
pub(crate) mod loading;
pub(crate) mod object_charts;
pub(crate) mod object_tab;
pub(crate) mod reread;
pub(crate) mod source;
pub(crate) mod traffic;
pub(crate) mod words;

use kubecortex_core::{ContextId, PrometheusCandidate};

/// What a Metrics tab asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum MetricsEvent {
    /// Open Settings > This context on this context: its Metrics source, and its Cost source
    /// (the Cost screen's "Cost source settings" asks the same).
    Settings(ContextId),
    /// Use this detected candidate.
    UseCandidate {
        /// The context.
        context: ContextId,
        /// The candidate.
        candidate: PrometheusCandidate,
    },
    /// Switch the source to port-forward.
    UsePortForward(ContextId),
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_claim;
#[cfg(test)]
mod tests_extra;
#[cfg(test)]
mod tests_node;
#[cfg(test)]
mod tests_pod;
#[cfg(test)]
mod tests_reread;
#[cfg(test)]
mod tests_traffic;
#[cfg(test)]
mod tests_w18;
#[cfg(test)]
mod tests_w19;
#[cfg(test)]
mod tests_workload;
