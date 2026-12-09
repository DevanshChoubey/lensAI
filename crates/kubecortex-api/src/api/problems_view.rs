//! The Problems screen's data (Wave 37): the one-shot reads the watches do not give, and the view
//! over both. The reads are IR-3 and IR-5 to IR-8 and the server version; each is a value, an
//! `Unsupported { reason }` or an error, and what is not read is named on the coverage line,
//! never an empty list (rule A1).

use super::reads::stamp_snapshot;
use super::{Api, ProblemSources, Ticket, Watch};
use crate::sre::{ProblemsView, Thresholds, build_view, group::Links, inputs::Inputs};
use kubecortex_core::sre::{
    BudgetState, ChangeEvent, DeletingObject, Input, OperatorCondition, PodController,
    ReferenceCheck, ServiceLoadBalancer, VolumeState,
};
use kubecortex_core::{
    ContextId, ObjectRef, PodRow, Problem, QueryResult, ReadScope, ResourceKind, ResultScope,
    Snapshot,
};
use std::collections::BTreeMap;
use std::sync::Arc;

/// What the detectors read that no watch gives. Each field is read or says why not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProblemReads {
    /// The API server's version.
    pub server_version: Input<String>,
    /// Each pod's controlling workload (IR-3).
    pub controllers: Input<PodController>,
    /// References and whether their targets exist (IR-5).
    pub references: Input<ReferenceCheck>,
    /// Objects being deleted (IR-6).
    pub deleting: Input<DeletingObject>,
    /// Load balancer Services (IR-7).
    pub load_balancers: Input<ServiceLoadBalancer>,
    /// Volumes and claims (IR-7).
    pub volumes: Input<VolumeState>,
    /// Disruption budgets (IR-8).
    pub budgets: Input<BudgetState>,
    /// False operator conditions (IR-8).
    pub operator_conditions: Input<OperatorCondition>,
    /// Aggregated APIs that are not available (Wave 37).
    pub api_services: Input<kubecortex_core::sre::ApiServiceState>,
    /// Recorded changes, for "What changed before".
    pub changes: Input<ChangeEvent>,
    /// What a partial read left out, one line each (a refused namespace, a kind that cannot be
    /// listed).
    pub partial: Vec<String>,
}

impl ProblemReads {
    /// Nothing read yet: every input says so.
    pub fn unread() -> Self {
        fn none<T>() -> Input<T> {
            Input::unsupported("not read yet")
        }
        Self {
            server_version: none(),
            controllers: none(),
            references: none(),
            deleting: none(),
            load_balancers: none(),
            volumes: none(),
            budgets: none(),
            operator_conditions: none(),
            api_services: none(),
            changes: Input::unsupported("not recorded: nothing records changes yet"),
            partial: Vec::new(),
        }
    }
}

fn as_input<T>(what: &str, result: QueryResult<Vec<T>>, partial: &mut Vec<String>) -> Input<T> {
    match result {
        QueryResult::Value(Snapshot {
            value,
            freshness,
            scope,
        }) => {
            if let ResultScope::Partial { missing } = scope {
                partial.extend(missing.into_iter().map(|m| format!("{what}: {m}")));
            }
            Input::read(value, freshness)
        }
        QueryResult::Unsupported { reason } => Input::unsupported(reason),
        QueryResult::Error(error) => {
            Input::unsupported(format!("{}: {}", error.kind, error.message))
        }
    }
}

impl Api {
    /// Reads what the problem detectors need beyond the watches. The answer is a snapshot taken
    /// when the reads finished.
    #[expect(clippy::too_many_lines, reason = "one read per input, then the join")]
    pub fn problem_reads(&self, context: &ContextId, scope: &ReadScope) -> Ticket<ProblemReads> {
        let span = tracing::info_span!("problem_reads", context = %context);
        let b = &self.backend;
        let version = b.server_version(context);
        let controllers = b.pod_controllers(context, scope.clone());
        let references = b.references(context, scope.clone());
        let deleting = b.deleting(context, scope.clone());
        let lbs = b.load_balancers(context, scope.clone());
        let volumes = b.volumes(context, scope.clone());
        let budgets = b.budgets(context, scope.clone());
        let operators = b.operator_conditions(context, scope.clone());
        let aggregated = b.api_services(context);
        let clock = Arc::clone(&self.clock);
        self.spawn_ticket(span, async move {
            let (
                version,
                controllers,
                references,
                deleting,
                lbs,
                volumes,
                budgets,
                operators,
                aggregated,
            ) = futures::join!(
                version,
                controllers,
                references,
                deleting,
                lbs,
                volumes,
                budgets,
                operators,
                aggregated
            );
            let mut partial = Vec::new();
            let now = clock.as_ref();
            let server_version = match stamp_snapshot(version, now) {
                QueryResult::Value(s) => Input::read(vec![s.value], s.freshness),
                QueryResult::Unsupported { reason } => Input::unsupported(reason),
                QueryResult::Error(e) => Input::unsupported(format!("{}: {}", e.kind, e.message)),
            };
            let controllers =
                as_input("pod owners", stamp_snapshot(controllers, now), &mut partial);
            let references = as_input("references", stamp_snapshot(references, now), &mut partial);
            let deleting = as_input(
                "objects being deleted",
                stamp_snapshot(deleting, now),
                &mut partial,
            );
            let load_balancers = as_input("load balancers", stamp_snapshot(lbs, now), &mut partial);
            let volumes = as_input("volumes", stamp_snapshot(volumes, now), &mut partial);
            let budgets = as_input(
                "disruption budgets",
                stamp_snapshot(budgets, now),
                &mut partial,
            );
            let operator_conditions = as_input(
                "operator conditions",
                stamp_snapshot(operators, now),
                &mut partial,
            );
            let api_services = as_input(
                "aggregated APIs",
                stamp_snapshot(aggregated, now),
                &mut partial,
            );
            ProblemReads {
                api_services,
                server_version: match server_version {
                    Input::Read {
                        mut rows,
                        freshness,
                    } => match rows.pop() {
                        Some(v) => Input::read(vec![v], freshness),
                        None => Input::unsupported("the server did not say its version"),
                    },
                    Input::Unsupported { reason } => Input::Unsupported { reason },
                },
                controllers,
                references,
                deleting,
                load_balancers,
                volumes,
                budgets,
                operator_conditions,
                changes: Input::unsupported("not recorded: nothing records changes yet"),
                partial,
            }
        })
    }

    /// The Problems screen's content: the legacy rows of [`Api::problems`] and the findings of
    /// the nine new detectors, grouped by cause. `None` while the first lists are arriving.
    /// The result's scope and freshness are the legacy list's, with what `reads` left out added
    /// to what is missing.
    pub fn problems_view(
        &self,
        context: &ContextId,
        sources: &ProblemSources<'_>,
        reads: &ProblemReads,
    ) -> Option<QueryResult<ProblemsView>> {
        let legacy = self.problems(context, sources)?;
        let QueryResult::Value(snapshot) = legacy else {
            return Some(match legacy {
                QueryResult::Unsupported { reason } => QueryResult::Unsupported { reason },
                QueryResult::Error(e) => QueryResult::Error(e),
                QueryResult::Value(_) => return None,
            });
        };
        let now = self.clock.now();
        let latest = (
            sources.pods.map(|(w, _)| w.latest()),
            sources.deployments.map(|(w, _)| w.latest()),
            sources.nodes.map(Watch::latest),
            sources.events.map(Watch::latest),
        );
        let mut inputs = Inputs::unread(context.clone(), now);
        inputs.pods = rows_of(latest.0.as_ref());
        inputs.deployments = rows_of(latest.1.as_ref());
        inputs.nodes = rows_of(latest.2.as_ref());
        inputs.events = rows_of(latest.3.as_ref());
        inputs.server_version = one_of(&reads.server_version);
        inputs.references = reads.references.clone();
        inputs.deleting = reads.deleting.clone();
        inputs.load_balancers = reads.load_balancers.clone();
        inputs.volumes = reads.volumes.clone();
        inputs.budgets = reads.budgets.clone();
        inputs.operator_conditions = reads.operator_conditions.clone();
        inputs.api_services = reads.api_services.clone();
        // What the app saw change while it was open; before the recorder has started there is
        // nothing recorded, and the reads say why.
        inputs.changes = match self.recorded_changes(context) {
            Some(changes) => Input::read(changes, kubecortex_core::Freshness::Live),
            None => reads.changes.clone(),
        };
        let links = links_of(context, &inputs.pods, &reads.controllers);
        let problems: Vec<Problem> = snapshot.value;
        let view = build_view(&inputs, problems, &links, &Thresholds::default());
        let mut missing = snapshot.scope.missing().unwrap_or_default();
        missing.extend(reads.partial.iter().cloned());
        missing.sort();
        missing.dedup();
        let scope = if missing.is_empty() {
            ResultScope::Complete
        } else {
            ResultScope::Partial { missing }
        };
        Some(QueryResult::Value(Snapshot {
            value: view,
            freshness: snapshot.freshness,
            scope,
        }))
    }
}

/// A watch's latest rows as a detector input; a watch not open or not answered is "not read".
fn rows_of<T: Clone>(held: Option<&Option<Arc<QueryResult<Vec<T>>>>>) -> Input<T> {
    match held {
        None => Input::unsupported("not watched"),
        Some(None) => Input::unsupported("still connecting"),
        Some(Some(result)) => match result.as_ref() {
            QueryResult::Value(s) => Input::read(s.value.clone(), s.freshness),
            QueryResult::Unsupported { reason } => Input::unsupported(reason.clone()),
            QueryResult::Error(e) => Input::unsupported(format!("{}: {}", e.kind, e.message)),
        },
    }
}

fn one_of(version: &Input<String>) -> Input<String> {
    version.clone()
}

/// Which node and which owner each pod has, as far as the reads say. Never guessed.
fn links_of(
    context: &ContextId,
    pods: &Input<PodRow>,
    controllers: &Input<PodController>,
) -> Links {
    let mut links = Links::default();
    if let Input::Read { rows, .. } = pods {
        for p in rows {
            if let Some(node) = &p.node {
                links.node_of.insert(
                    ObjectRef {
                        context: context.clone(),
                        namespace: Some(p.namespace.clone()),
                        kind: ResourceKind::Pod,
                        name: p.name.clone(),
                    },
                    node.clone(),
                );
            }
        }
    }
    if let Input::Read { rows, .. } = controllers {
        let owners: BTreeMap<&ObjectRef, &ObjectRef> = rows
            .iter()
            .filter_map(|c| Some((&c.pod, c.workload.as_ref()?)))
            .collect();
        for (pod, workload) in owners {
            links.owner_of.insert(pod.clone(), workload.clone());
        }
    }
    links
}
