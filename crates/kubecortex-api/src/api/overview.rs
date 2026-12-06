//! `Api::overview`: the Overview screen's figures, worked out from the latest results of the
//! watches the screen opened (rule C5). Pure over those results; contacts no cluster.
//!
//! Rules it keeps: a kind whose watch has not answered is `Loading`, never 0 (A1); a forbidden or
//! failed list has no number (A1); the result is `Partial` and names what could not be read, with
//! the freshness of the least fresh watch (A1, A2). Capacity is in `overview_capacity`.

use super::derived::{Held, Input, assemble_problems, input};
use super::overview_capacity::capacity;
use super::overview_counts::{
    deployments_available, deployments_entry, list_entry, nodes_ready, pods_entry, pods_running,
    secrets_entry, state_of,
};
use super::{Api, Watch};
use kubecortex_core::{
    ContextId, CountState, DeploymentRow, EventRow, EventType, Freshness, KindCount, KindList,
    KindRow, NamespaceScope, NodeRow, NodeUsage, Overview, PodRow, Problem, QueryResult,
    ResourceKind, ResultScope, SecretRow, Snapshot,
};
use std::time::SystemTime;

/// How many problems and warnings the Overview shows.
const SHOWN: usize = 5;

/// One generic list the Overview counts, with the scope its watch was opened with.
#[derive(Clone, Copy)]
pub struct KindSource<'a> {
    /// Which list.
    pub list: KindList,
    /// Its watch.
    pub watch: &'a Watch<KindRow>,
    /// The scope the watch was opened with; a single namespace makes the count `Partial`.
    pub scope: &'a NamespaceScope,
}

/// The watches [`Api::overview`] reads. `None` means the screen did not open that watch, which
/// reads as `Loading` in the counts (rule A1), never as zero.
#[derive(Clone, Copy, Default)]
pub struct OverviewSources<'a> {
    /// Pods, with the scope the watch was opened with.
    pub pods: Option<(&'a Watch<PodRow>, &'a NamespaceScope)>,
    /// Deployments, with the scope the watch was opened with.
    pub deployments: Option<(&'a Watch<DeploymentRow>, &'a NamespaceScope)>,
    /// Nodes.
    pub nodes: Option<&'a Watch<NodeRow>>,
    /// Events.
    pub events: Option<&'a Watch<EventRow>>,
    /// The extra lists the objects-by-kind table needs: stateful sets, daemon sets, jobs,
    /// services, ingresses and config maps.
    pub kinds: &'a [KindSource<'a>],
    /// Secrets, with the scope the watch was opened with.
    pub secrets: Option<(&'a Watch<SecretRow>, &'a NamespaceScope)>,
    /// The latest answer of `Api::node_metrics`, `None` until the first one arrives.
    pub metrics: Option<&'a QueryResult<Vec<NodeUsage>>>,
    /// The latest answer of `Api::server_version`, `None` until it arrives.
    pub version: Option<&'a QueryResult<String>>,
}

impl OverviewSources<'_> {
    /// Goes up whenever any watch's result changes, so a screen can skip unchanged frames.
    /// Metrics and version are the caller's own values and are not counted.
    pub fn generation(&self) -> u64 {
        let watches = [
            self.pods.map(|(w, _)| w.generation()),
            self.deployments.map(|(w, _)| w.generation()),
            self.nodes.map(Watch::generation),
            self.events.map(Watch::generation),
            self.secrets.map(|(w, _)| w.generation()),
        ];
        let kinds = self.kinds.iter().map(|k| Some(k.watch.generation()));
        watches
            .into_iter()
            .chain(kinds)
            .flatten()
            .fold(0, u64::saturating_add)
    }
}

/// The latest result of each source, owned so the borrows for [`Input`] outlive the call.
struct Latest {
    pods: Held<PodRow>,
    deployments: Held<DeploymentRow>,
    nodes: Held<NodeRow>,
    events: Held<EventRow>,
    kinds: Vec<(KindList, Held<KindRow>, bool)>,
    secrets: Held<SecretRow>,
}

impl Api {
    /// The Overview's figures for `context`: node, pod and deployment counts, the control plane
    /// version, the first five problems, capacity, objects by kind and the latest five warnings.
    ///
    /// `None` while the first lists are still arriving. Otherwise the result is
    /// [`ResultScope::Partial`] when something could not be read (it says what, rule A1), with
    /// the freshness of the least fresh watch (rule A2). Capacity carries its own freshness:
    /// metrics are snapshots.
    pub fn overview(
        &self,
        context: &ContextId,
        sources: &OverviewSources<'_>,
    ) -> Option<QueryResult<Overview>> {
        let narrowed =
            |scope: Option<&NamespaceScope>| scope.is_some_and(NamespaceScope::is_narrowed);
        let latest = Latest {
            pods: sources.pods.map(|(w, _)| w.latest()),
            deployments: sources.deployments.map(|(w, _)| w.latest()),
            nodes: sources.nodes.map(Watch::latest),
            events: sources.events.map(Watch::latest),
            kinds: sources
                .kinds
                .iter()
                .map(|k| (k.list, Some(k.watch.latest()), narrowed(Some(k.scope))))
                .collect(),
            secrets: sources.secrets.map(|(w, _)| w.latest()),
        };
        let pods_narrowed = narrowed(sources.pods.map(|(_, s)| s));
        let deployments_narrowed = narrowed(sources.deployments.map(|(_, s)| s));
        let secrets_narrowed = narrowed(sources.secrets.map(|(_, s)| s));
        let problems_narrowed = [
            ("pods", sources.pods.map(|(_, s)| s)),
            ("deployments", sources.deployments.map(|(_, s)| s)),
        ]
        .into_iter()
        .filter_map(|(name, scope)| Some(format!("{name}: {}", only_some(scope?)?)))
        .collect();
        let inputs = Inputs {
            pods: input(latest.pods.as_ref()),
            deployments: input(latest.deployments.as_ref()),
            nodes: input(latest.nodes.as_ref()),
            events: input(latest.events.as_ref()),
            kinds: latest
                .kinds
                .iter()
                .map(|(list, held, narrow)| (*list, input(held.as_ref()), *narrow))
                .collect(),
            secrets: input(latest.secrets.as_ref()),
            pods_narrowed,
            deployments_narrowed,
            secrets_narrowed,
            problems_narrowed,
            metrics: sources.metrics,
            version: sources.version,
        };
        assemble_overview(context, self.clock.now(), &inputs)
    }
}

/// How many namespaces a narrowed list covers, in words; `None` for the whole cluster.
fn only_some(scope: &NamespaceScope) -> Option<String> {
    match scope {
        NamespaceScope::All => None,
        NamespaceScope::One(_) => Some("only one namespace was listed".to_owned()),
        NamespaceScope::Several(set) => {
            Some(format!("only {} namespaces were listed", set.names().len()))
        }
    }
}

/// The sources as results, for the pure part.
pub(super) struct Inputs<'a> {
    pub(super) pods: Input<'a, PodRow>,
    pub(super) deployments: Input<'a, DeploymentRow>,
    pub(super) nodes: Input<'a, NodeRow>,
    pub(super) events: Input<'a, EventRow>,
    pub(super) kinds: Vec<(KindList, Input<'a, KindRow>, bool)>,
    pub(super) secrets: Input<'a, SecretRow>,
    pub(super) pods_narrowed: bool,
    pub(super) deployments_narrowed: bool,
    pub(super) secrets_narrowed: bool,
    /// What the problems leave out because only some namespaces were listed, in words.
    pub(super) problems_narrowed: Vec<String>,
    pub(super) metrics: Option<&'a QueryResult<Vec<NodeUsage>>>,
    pub(super) version: Option<&'a QueryResult<String>>,
}

/// The pure part of [`Api::overview`].
pub(super) fn assemble_overview(
    context: &ContextId,
    now: SystemTime,
    inputs: &Inputs<'_>,
) -> Option<QueryResult<Overview>> {
    let problems = problems_of(context, now, inputs)?;
    let by_kind = by_kind(inputs);
    let mut missing = problems.missing;
    let mut freshness = problems.freshness;
    for (name, (state, snapshot)) in extra_states(inputs) {
        if let Some(s) = snapshot {
            freshness = freshness.least_fresh(s);
        }
        match state {
            CountState::Counted | CountState::Loading => {}
            CountState::Partial => missing.push(format!("{name}: only part of the list")),
            CountState::Forbidden => missing.push(format!("{name}: forbidden")),
            CountState::Failed => missing.push(format!("{name}: could not be listed")),
        }
    }
    missing.sort();
    missing.dedup();
    let overview = Overview {
        nodes_ready: nodes_ready(&inputs.nodes),
        pods_running: pods_running(&inputs.pods, inputs.pods_narrowed),
        deployments_available: deployments_available(
            &inputs.deployments,
            inputs.deployments_narrowed,
        ),
        control_plane: match inputs.version {
            Some(QueryResult::Value(v)) => Some(v.value.clone()),
            Some(QueryResult::Unsupported { .. } | QueryResult::Error(_)) | None => None,
        },
        attention: problems.attention,
        capacity: capacity(&inputs.nodes, inputs.metrics),
        by_kind,
        warnings: latest_warnings(&inputs.events),
    };
    let scope = if missing.is_empty() {
        ResultScope::Complete
    } else {
        ResultScope::Partial { missing }
    };
    Some(QueryResult::Value(Snapshot {
        value: overview,
        freshness,
        scope,
    }))
}

/// What the problem engine contributed: the first five problems, and the freshness and gaps of
/// its inputs.
struct FromProblems {
    attention: Vec<Problem>,
    freshness: Freshness,
    missing: Vec<String>,
}

/// Runs the problem engine over the shared inputs. `None` while nothing has answered yet.
fn problems_of(context: &ContextId, now: SystemTime, inputs: &Inputs<'_>) -> Option<FromProblems> {
    let problem_inputs = super::derived::Inputs {
        pods: reborrow(&inputs.pods),
        deployments: reborrow(&inputs.deployments),
        nodes: reborrow(&inputs.nodes),
        events: reborrow(&inputs.events),
        narrowed: inputs.problems_narrowed.clone(),
    };
    Some(match assemble_problems(context, now, &problem_inputs)? {
        QueryResult::Value(snapshot) => FromProblems {
            attention: snapshot.value.into_iter().take(SHOWN).collect(),
            freshness: snapshot.freshness,
            missing: snapshot.scope.missing().unwrap_or_default(),
        },
        QueryResult::Unsupported { reason } => FromProblems {
            attention: Vec::new(),
            freshness: Freshness::Snapshot { at: now },
            missing: vec![reason],
        },
        QueryResult::Error(error) => FromProblems {
            attention: Vec::new(),
            freshness: Freshness::Snapshot { at: now },
            missing: vec![error.to_string()],
        },
    })
}

fn reborrow<'a, T>(input: &Input<'a, T>) -> Input<'a, T> {
    match input {
        Input::NotWatched => Input::NotWatched,
        Input::Connecting => Input::Connecting,
        Input::Result(result) => Input::Result(result),
    }
}

/// The state and freshness of the sources the problem engine does not read: the extra lists and
/// secrets, named for the result's scope.
fn extra_states(inputs: &Inputs<'_>) -> Vec<(String, (CountState, Option<Freshness>))> {
    let mut out = Vec::new();
    for (list, input, narrowed) in &inputs.kinds {
        let (state, snapshot) = state_of(input, *narrowed);
        out.push((
            list.title().to_lowercase(),
            (state, snapshot.map(|s| s.freshness)),
        ));
    }
    let (state, snapshot) = state_of(&inputs.secrets, inputs.secrets_narrowed);
    out.push(("secrets".to_owned(), (state, snapshot.map(|s| s.freshness))));
    out
}

/// The table rows, in the mock's order.
fn by_kind(inputs: &Inputs<'_>) -> Vec<KindCount> {
    let source = |list: KindList| {
        inputs
            .kinds
            .iter()
            .find(|(l, _, _)| *l == list)
            .map(|(_, input, narrowed)| (input, *narrowed))
    };
    let generic = |kind, list| list_entry(kind, list, source(list));
    vec![
        pods_entry(&inputs.pods, inputs.pods_narrowed),
        deployments_entry(&inputs.deployments, inputs.deployments_narrowed),
        generic(ResourceKind::StatefulSet, KindList::StatefulSets),
        generic(ResourceKind::DaemonSet, KindList::DaemonSets),
        generic(ResourceKind::Job, KindList::Jobs),
        generic(ResourceKind::Service, KindList::Services),
        generic(ResourceKind::Ingress, KindList::Ingresses),
        generic(ResourceKind::ConfigMap, KindList::ConfigMaps),
        secrets_entry(&inputs.secrets, inputs.secrets_narrowed),
    ]
}

/// The latest five `Warning` events: by last seen, newest first (events with no time last), then
/// by namespace, reason and involved object so the order never depends on input order.
fn latest_warnings(events: &Input<'_, EventRow>) -> Vec<EventRow> {
    let Input::Result(QueryResult::Value(snapshot)) = events else {
        return Vec::new();
    };
    let mut warnings: Vec<&EventRow> = snapshot
        .value
        .iter()
        .filter(|e| e.event_type == EventType::Warning)
        .collect();
    warnings.sort_by(|a, b| {
        b.last_seen
            .cmp(&a.last_seen)
            .then_with(|| a.namespace.cmp(&b.namespace))
            .then_with(|| a.reason.cmp(&b.reason))
            .then_with(|| a.involved.cmp(&b.involved))
    });
    warnings.into_iter().take(SHOWN).cloned().collect()
}
