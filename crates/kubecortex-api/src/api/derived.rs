//! Figures worked out from the latest watch results: problems, event reasons, pods per node
//! (rule C5: the UI never derives them). Each carries the freshness and scope of what it was
//! worked out from (rules A1, A2); none contacts a cluster.

use super::{Api, Watch};
use kubecortex_core::{
    ContextId, DeploymentRow, EventReasonCount, EventRow, Evidence, Freshness, NamespaceScope,
    NodeRow, PENDING_GRACE, PodRow, Problem, ProblemInputs, QueryResult, ResultScope, Snapshot,
    find_problems, pods_per_node, reason_counts,
};
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::SystemTime;

/// The watches [`Api::problems`] reads. `None` means the screen did not open that watch.
#[derive(Clone, Copy, Default)]
pub struct ProblemSources<'a> {
    /// Pods, with the scope the watch was opened with. A single-namespace list makes the result
    /// [`ResultScope::Partial`], never complete (rule A1).
    pub pods: Option<(&'a Watch<PodRow>, &'a NamespaceScope)>,
    /// Deployments, with the scope the watch was opened with (same rule as pods).
    pub deployments: Option<(&'a Watch<DeploymentRow>, &'a NamespaceScope)>,
    /// Nodes.
    pub nodes: Option<&'a Watch<NodeRow>>,
    /// Events: only used to say why a pod is unscheduled.
    pub events: Option<&'a Watch<EventRow>>,
}

impl ProblemSources<'_> {
    /// Goes up whenever any of the watches' results change, so a screen can skip frames in which
    /// nothing did.
    pub fn generation(&self) -> u64 {
        [
            self.pods.map(|(w, _)| w.generation()),
            self.deployments.map(|(w, _)| w.generation()),
            self.nodes.map(Watch::generation),
            self.events.map(Watch::generation),
        ]
        .into_iter()
        .flatten()
        .fold(0, u64::saturating_add)
    }
}

impl Api {
    /// The problems in `context`: pods in a crash loop or failing to pull an image, unscheduled
    /// pods, deployments that missed their deadline or cannot create pods, nodes not ready or
    /// under pressure. Worst first.
    ///
    /// `None` while the first lists are still arriving. Otherwise the result is
    /// [`ResultScope::Partial`] when some input was missing, forbidden or partial (the entries
    /// say which, rule A1), with the freshness of the least fresh input (rule A2); each
    /// [`Problem`] also carries its own.
    pub fn problems(
        &self,
        context: &ContextId,
        sources: &ProblemSources<'_>,
    ) -> Option<QueryResult<Vec<Problem>>> {
        let latest = Latest {
            pods: sources.pods.map(|(w, _)| w.latest()),
            deployments: sources.deployments.map(|(w, _)| w.latest()),
            nodes: sources.nodes.map(Watch::latest),
            events: sources.events.map(Watch::latest),
        };
        let mut inputs = latest.as_inputs();
        for (name, source) in [
            ("pods", sources.pods.map(|(_, scope)| scope)),
            ("deployments", sources.deployments.map(|(_, scope)| scope)),
        ] {
            if let Some(only) = source.and_then(only_listed) {
                inputs.narrowed.push(format!("{name}: {only}"));
            }
        }
        assemble_problems(context, self.clock.now(), &inputs)
    }

    /// Per-reason event counts for the Events screen's "Reasons" panel, with the freshness and
    /// scope of the events watch. `None` while the first list is arriving.
    pub fn event_reasons(
        &self,
        events: &Watch<EventRow>,
        warnings_only: bool,
    ) -> Option<QueryResult<Vec<EventReasonCount>>> {
        derive(events.latest(), |rows| reason_counts(rows, warnings_only))
    }

    /// How many non-terminated pods run on each node, for the Nodes list. `scope` is the scope
    /// `pods` was opened with: only an all-namespaces list can count a node's pods, so a
    /// single-namespace list is [`QueryResult::Unsupported`] rather than a wrong number.
    pub fn pods_per_node(
        &self,
        pods: &Watch<PodRow>,
        scope: &NamespaceScope,
    ) -> Option<QueryResult<BTreeMap<String, u32>>> {
        match scope {
            NamespaceScope::All => derive(pods.latest(), pods_per_node),
            NamespaceScope::One(_) | NamespaceScope::Several(_) => Some(QueryResult::Unsupported {
                reason: format!(
                    "pods per node need pods from every namespace; this list covers only {}",
                    scope.names().join(", ")
                ),
            }),
        }
    }
}

/// What a list narrowed to some namespaces leaves out, in words; `None` for the whole cluster.
fn only_listed(scope: &NamespaceScope) -> Option<String> {
    match scope {
        NamespaceScope::All => None,
        NamespaceScope::One(ns) => Some(format!("only namespace {ns} was listed")),
        NamespaceScope::Several(set) => Some(format!(
            "only namespaces {} were listed",
            set.names().join(", ")
        )),
    }
}

/// Applies `f` to a list result, keeping its freshness and scope. Errors and unsupported
/// results pass through unchanged.
fn derive<T, U>(
    latest: Option<Arc<QueryResult<Vec<T>>>>,
    f: impl FnOnce(&[T]) -> U,
) -> Option<QueryResult<U>> {
    let latest = latest?;
    Some(match latest.as_ref() {
        QueryResult::Value(snapshot) => QueryResult::Value(Snapshot {
            value: f(&snapshot.value),
            freshness: snapshot.freshness,
            scope: snapshot.scope.clone(),
        }),
        QueryResult::Unsupported { reason } => QueryResult::Unsupported {
            reason: reason.clone(),
        },
        QueryResult::Error(error) => QueryResult::Error(error.clone()),
    })
}

pub(super) type Held<T> = Option<Option<Arc<QueryResult<Vec<T>>>>>;

/// The latest result of each source, owned so the borrow for [`Input`] outlives the call.
struct Latest {
    pods: Held<PodRow>,
    deployments: Held<DeploymentRow>,
    nodes: Held<NodeRow>,
    events: Held<EventRow>,
}

impl Latest {
    fn as_inputs(&self) -> Inputs<'_> {
        Inputs {
            pods: input(self.pods.as_ref()),
            deployments: input(self.deployments.as_ref()),
            nodes: input(self.nodes.as_ref()),
            events: input(self.events.as_ref()),
            narrowed: Vec::new(),
        }
    }
}

pub(super) fn input<T>(held: Option<&Option<Arc<QueryResult<Vec<T>>>>>) -> Input<'_, T> {
    match held {
        None => Input::NotWatched,
        Some(None) => Input::Connecting,
        Some(Some(result)) => Input::Result(result.as_ref()),
    }
}

/// What one source offered.
pub(super) enum Input<'a, T> {
    /// The screen did not open this watch.
    NotWatched,
    /// The watch is open and its first result has not arrived.
    Connecting,
    /// The watch's latest result.
    Result(&'a QueryResult<Vec<T>>),
}

/// The four sources.
pub(super) struct Inputs<'a> {
    pub(super) pods: Input<'a, PodRow>,
    pub(super) deployments: Input<'a, DeploymentRow>,
    pub(super) nodes: Input<'a, NodeRow>,
    pub(super) events: Input<'a, EventRow>,
    /// Gaps in scope the caller already knows of, such as a single-namespace pod list.
    pub(super) narrowed: Vec<String>,
}

/// What reading the sources found out about what is missing.
#[derive(Default)]
pub(super) struct Gaps {
    pub(super) missing: Vec<String>,
    pub(super) connecting: bool,
}

impl Gaps {
    /// The usable rows of one source, recording what is missing from it.
    pub(super) fn take<'a, T>(
        &mut self,
        name: &str,
        input: &Input<'a, T>,
    ) -> Option<Evidence<'a, T>> {
        match input {
            Input::NotWatched => {
                self.missing.push(format!("{name} (not watched)"));
                None
            }
            Input::Connecting => {
                self.connecting = true;
                self.missing.push(format!("{name} (still connecting)"));
                None
            }
            Input::Result(QueryResult::Value(snapshot)) => {
                let missing = snapshot.scope.missing().unwrap_or_default();
                self.missing
                    .extend(missing.iter().map(|m| format!("{name}: {m}")));
                Some(Evidence {
                    rows: &snapshot.value,
                    freshness: snapshot.freshness,
                })
            }
            Input::Result(QueryResult::Unsupported { reason }) => {
                self.missing
                    .push(format!("{name}: not supported: {reason}"));
                None
            }
            Input::Result(QueryResult::Error(error)) => {
                self.missing.push(format!("{name}: {}", error.kind));
                None
            }
        }
    }
}

/// The pure part of [`Api::problems`].
pub(super) fn assemble_problems(
    context: &ContextId,
    now: SystemTime,
    inputs: &Inputs<'_>,
) -> Option<QueryResult<Vec<Problem>>> {
    let mut gaps = Gaps::default();
    let pods = gaps.take("pods", &inputs.pods);
    let deployments = gaps.take("deployments", &inputs.deployments);
    let nodes = gaps.take("nodes", &inputs.nodes);
    let events = gaps.take("events", &inputs.events);
    gaps.missing.extend(inputs.narrowed.iter().cloned());
    if pods.is_none() && deployments.is_none() && nodes.is_none() {
        if gaps.connecting {
            return None;
        }
        gaps.missing.sort();
        return Some(QueryResult::Unsupported {
            reason: format!(
                "problems need at least one readable list; missing: {}",
                gaps.missing.join("; ")
            ),
        });
    }
    let freshness = [
        pods.as_ref().map(|e| e.freshness),
        deployments.as_ref().map(|e| e.freshness),
        nodes.as_ref().map(|e| e.freshness),
        events.as_ref().map(|e| e.freshness),
    ]
    .into_iter()
    .flatten()
    .reduce(Freshness::least_fresh)?;
    let problems = find_problems(&ProblemInputs {
        context,
        pods,
        deployments,
        nodes,
        events,
        now,
        pending_grace: PENDING_GRACE,
    });
    gaps.missing.sort();
    gaps.missing.dedup();
    let scope = if gaps.missing.is_empty() {
        ResultScope::Complete
    } else {
        ResultScope::Partial {
            missing: gaps.missing,
        }
    };
    Some(QueryResult::Value(Snapshot {
        value: problems,
        freshness,
        scope,
    }))
}

/// First lists read one at a time (the assistant's `problems` read), not held watches.
#[derive(Default)]
pub(crate) struct ProblemResults {
    /// Pods, read across every namespace.
    pub pods: Option<QueryResult<Vec<PodRow>>>,
    /// Deployments, read across every namespace.
    pub deployments: Option<QueryResult<Vec<DeploymentRow>>>,
    /// Nodes.
    pub nodes: Option<QueryResult<Vec<NodeRow>>>,
    /// Events: only used to say why a pod is unscheduled.
    pub events: Option<QueryResult<Vec<EventRow>>>,
}

/// [`Api::problems`] over lists that were read once: a missing list is "not watched".
pub(crate) fn problems_of(
    context: &ContextId,
    now: SystemTime,
    results: &ProblemResults,
) -> Option<QueryResult<Vec<Problem>>> {
    fn held<T>(r: Option<&QueryResult<Vec<T>>>) -> Input<'_, T> {
        r.map_or(Input::NotWatched, Input::Result)
    }
    assemble_problems(
        context,
        now,
        &Inputs {
            pods: held(results.pods.as_ref()),
            deployments: held(results.deployments.as_ref()),
            nodes: held(results.nodes.as_ref()),
            events: held(results.events.as_ref()),
            narrowed: Vec::new(),
        },
    )
}

#[cfg(test)]
mod tests;
