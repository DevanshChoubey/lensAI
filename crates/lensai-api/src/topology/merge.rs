//! Merging the six topology watches into one [`TopologyInputs`] (rules A1, A2, A7). Pure: it
//! reads the latest result of each watch and decides what the merged value is.

use lensai_core::{
    EndpointsInput, Freshness, IngressInput, MissingKind, QueryError, QueryErrorKind, QueryResult,
    ResultScope, ServiceInput, TopologyInputs, WorkloadInput,
};
use std::collections::BTreeMap;
use std::sync::Arc;

/// The latest result of one watch, `None` while its first report has not arrived.
pub(crate) type Held<T> = Option<Arc<QueryResult<Vec<T>>>>;

/// What one `EndpointSlice` says about its Service. A slice that names no Service (the
/// `kubernetes.io/service-name` label is absent) is carried with `service: None` and counted for
/// nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SliceRow {
    /// The slice's namespace.
    pub(crate) namespace: String,
    /// The Service it belongs to.
    pub(crate) service: Option<String>,
    /// Endpoints that are ready.
    pub(crate) ready: u32,
    /// All its endpoints.
    pub(crate) total: u32,
}

/// The latest result of each of the six watches.
pub(crate) struct Parts {
    pub(crate) ingresses: Held<IngressInput>,
    pub(crate) services: Held<ServiceInput>,
    pub(crate) deployments: Held<WorkloadInput>,
    pub(crate) stateful_sets: Held<WorkloadInput>,
    pub(crate) daemon_sets: Held<WorkloadInput>,
    pub(crate) slices: Held<SliceRow>,
}

/// What the merge decided.
#[derive(Debug, PartialEq)]
pub(crate) enum Merged {
    /// A watch has not answered yet. No graph is made: a kind still connecting would read as
    /// "no workloads" or as a missing kind, and it is neither (rule A1). `waiting` names the
    /// kinds that have not answered, in watch order.
    Pending {
        /// `Ingress`, `Service`, `Deployment`, `StatefulSet`, `DaemonSet` and `EndpointSlice`,
        /// whichever have not answered.
        waiting: Vec<&'static str>,
    },
    /// The merged inputs, with `missing` worded for the result's `Partial` scope, and whether
    /// any readable watch is stale (rule A2).
    Inputs {
        /// The merged inputs, their `missing` naming each unreadable kind.
        inputs: Box<TopologyInputs>,
        /// `Kind: why` for each unreadable kind, sorted.
        missing: Vec<String>,
        /// A readable watch has dropped its connection.
        stale: bool,
    },
    /// Nothing was readable and not every refusal was an RBAC one: the failure to show, naming
    /// every kind. (When everything is forbidden the inputs say so, and the engine answers "no
    /// access".)
    Failed(QueryError),
}

/// What reading the parts one by one collects.
#[derive(Default)]
struct Reading<'a> {
    missing: Vec<MissingKind>,
    failures: Vec<(&'static str, &'a QueryError)>,
    notes: Vec<String>,
    stale: bool,
    readable: usize,
    waiting: Vec<&'static str>,
}

impl<'a> Reading<'a> {
    /// The rows of one part, or nothing and a note of why.
    fn take<T: Clone>(
        &mut self,
        kind: &'static str,
        held: Option<&'a Arc<QueryResult<Vec<T>>>>,
    ) -> Vec<T> {
        let Some(result) = held else {
            self.waiting.push(kind);
            return Vec::new();
        };
        match result.as_ref() {
            QueryResult::Value(snapshot) => {
                self.readable += 1;
                match snapshot.freshness {
                    Freshness::Stale { .. } => self.stale = true,
                    Freshness::Live | Freshness::Snapshot { .. } => {}
                }
                if let ResultScope::Partial { missing } = &snapshot.scope {
                    self.notes
                        .extend(missing.iter().map(|what| format!("{kind}: {what}")));
                }
                snapshot.value.clone()
            }
            QueryResult::Unsupported { .. } => {
                self.missing.push(MissingKind {
                    kind: kind.to_owned(),
                    why: QueryErrorKind::Unsupported,
                });
                Vec::new()
            }
            QueryResult::Error(error) => {
                self.missing.push(MissingKind {
                    kind: kind.to_owned(),
                    why: error.kind,
                });
                self.failures.push((kind, error));
                Vec::new()
            }
        }
    }
}

/// Merges the six watches.
///
/// - Any watch that has not answered: [`Merged::Pending`], naming each.
/// - Rows of every readable watch; each unreadable kind is in `missing` with why, sorted by kind.
/// - Endpoint slices are summed per Service.
/// - Nothing readable and some refusal that is not RBAC (the cluster is unreachable, say):
///   [`Merged::Failed`], not an empty graph. Nothing readable and every refusal RBAC: the inputs,
///   with every kind missing.
pub(crate) fn merge_parts(parts: &Parts) -> Merged {
    let mut reading = Reading::default();
    let ingresses = reading.take("Ingress", parts.ingresses.as_ref());
    let services = reading.take("Service", parts.services.as_ref());
    let mut workloads = reading.take("Deployment", parts.deployments.as_ref());
    workloads.extend(reading.take("StatefulSet", parts.stateful_sets.as_ref()));
    workloads.extend(reading.take("DaemonSet", parts.daemon_sets.as_ref()));
    let slices = reading.take("EndpointSlice", parts.slices.as_ref());
    if !reading.waiting.is_empty() {
        return Merged::Pending {
            waiting: reading.waiting,
        };
    }
    let not_rbac = reading
        .failures
        .iter()
        .any(|(_, e)| e.kind != QueryErrorKind::Forbidden);
    if reading.readable == 0 && not_rbac {
        return Merged::Failed(failure(&reading.failures));
    }
    let mut missing = reading.missing;
    missing.sort_by(|a, b| a.kind.cmp(&b.kind));
    let mut words: Vec<String> = missing
        .iter()
        .map(|m| format!("{}: {}", m.kind, m.why))
        .collect();
    words.extend(reading.notes);
    words.sort();
    words.dedup();
    Merged::Inputs {
        inputs: Box::new(TopologyInputs {
            ingresses,
            services,
            workloads,
            endpoints: endpoint_counts(&slices),
            missing,
            pending: Vec::new(),
        }),
        missing: words,
        stale: reading.stale,
    }
}

/// The failure of the first failing watch, with every failing kind named in its message.
fn failure(failures: &[(&'static str, &QueryError)]) -> QueryError {
    let named: Vec<String> = failures
        .iter()
        .map(|(kind, e)| format!("{kind}: {}", e.message))
        .collect();
    let first = failures
        .iter()
        .find(|(_, e)| e.kind != QueryErrorKind::Forbidden)
        .or_else(|| failures.first());
    match first {
        Some((_, first)) => QueryError {
            kind: first.kind,
            target: first.target.clone(),
            message: named.join("; "),
        },
        // Unreachable by the caller's check; an error that says so beats a panic.
        None => QueryError {
            kind: QueryErrorKind::Other,
            target: lensai_core::Target {
                context: lensai_core::ContextId(String::new()),
                namespace: None,
                kind: "Topology".to_owned(),
                name: None,
            },
            message: "the topology watches failed".to_owned(),
        },
    }
}

/// Ready and total endpoints per (namespace, Service), sorted.
fn endpoint_counts(slices: &[SliceRow]) -> Vec<EndpointsInput> {
    let mut per: BTreeMap<(&str, &str), (u32, u32)> = BTreeMap::new();
    for slice in slices {
        let Some(service) = slice.service.as_deref() else {
            continue;
        };
        let held = per
            .entry((slice.namespace.as_str(), service))
            .or_insert((0, 0));
        held.0 = held.0.saturating_add(slice.ready);
        held.1 = held.1.saturating_add(slice.total);
    }
    per.into_iter()
        .map(|((namespace, service), (ready, total))| EndpointsInput {
            namespace: namespace.to_owned(),
            service: service.to_owned(),
            ready,
            total,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensai_core::{ContextId, Snapshot, Target};
    use std::time::{Duration, UNIX_EPOCH};

    #[expect(
        clippy::unnecessary_wraps,
        reason = "builds the `Held` the merge reads"
    )]
    fn live<T>(rows: Vec<T>) -> Held<T> {
        Some(Arc::new(QueryResult::Value(Snapshot {
            value: rows,
            freshness: Freshness::Live,
            scope: ResultScope::Complete,
        })))
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "builds the `Held` the merge reads"
    )]
    fn failed<T>(kind: QueryErrorKind) -> Held<T> {
        Some(Arc::new(QueryResult::Error(QueryError {
            kind,
            target: Target {
                context: ContextId("ctx".to_owned()),
                namespace: None,
                kind: "X".to_owned(),
                name: None,
            },
            message: format!("{kind} for the test"),
        })))
    }

    fn slice(ns: &str, service: Option<&str>, ready: u32, total: u32) -> SliceRow {
        SliceRow {
            namespace: ns.to_owned(),
            service: service.map(str::to_owned),
            ready,
            total,
        }
    }

    fn all_live() -> Parts {
        Parts {
            ingresses: live(vec![]),
            services: live(vec![]),
            deployments: live(vec![]),
            stateful_sets: live(vec![]),
            daemon_sets: live(vec![]),
            slices: live(vec![]),
        }
    }

    #[test]
    fn no_graph_is_made_until_every_watch_has_answered_and_the_waiting_kinds_are_named() {
        // provenance: derived from rule A1: a kind still connecting has no `QueryErrorKind`, so
        // a merged value would show it as missing or as an empty list, both untrue. The pin
        // changed from a bare `Pending` (Wave 6 close-out) so the screen can name what it waits
        // for: the mock's connecting state waits for Ingresses and EndpointSlices.
        let mut parts = all_live();
        parts.daemon_sets = None;
        assert_eq!(
            merge_parts(&parts),
            Merged::Pending {
                waiting: vec!["DaemonSet"]
            }
        );
        let mut parts = all_live();
        parts.slices = None;
        parts.ingresses = None;
        assert_eq!(
            merge_parts(&parts),
            Merged::Pending {
                waiting: vec!["Ingress", "EndpointSlice"]
            }
        );
    }

    #[test]
    fn slices_are_summed_per_service_and_unlabelled_slices_count_for_nothing() {
        // provenance: derived by hand: shop/web has slices 2 of 3 and 1 of 1 = 3 of 4; shop/db
        // has 0 of 1; the slice with no service-name label is ignored.
        let mut parts = all_live();
        parts.slices = live(vec![
            slice("shop", Some("web"), 2, 3),
            slice("shop", Some("db"), 0, 1),
            slice("shop", Some("web"), 1, 1),
            slice("shop", None, 9, 9),
        ]);
        let Merged::Inputs {
            inputs,
            missing,
            stale,
        } = merge_parts(&parts)
        else {
            panic!("expected inputs");
        };
        assert!(missing.is_empty() && !stale);
        let counts: Vec<_> = inputs
            .endpoints
            .iter()
            .map(|e| (e.service.as_str(), e.ready, e.total))
            .collect();
        assert_eq!(counts, [("db", 0, 1), ("web", 3, 4)]);
    }

    #[test]
    fn a_forbidden_kind_is_missing_and_the_rest_is_kept() {
        // provenance: derived from rule A1 and the plan: "scope Partial { missing } names each
        // kind that is forbidden, failing or still connecting"; the inputs carry the kind. The
        // words are `Kind: why` with the error kind's lower-case Display (`forbidden`).
        let mut parts = all_live();
        parts.ingresses = failed(QueryErrorKind::Forbidden);
        let Merged::Inputs {
            inputs, missing, ..
        } = merge_parts(&parts)
        else {
            panic!("expected inputs");
        };
        assert_eq!(missing, ["Ingress: forbidden"].map(str::to_owned));
        assert_eq!(inputs.missing.len(), 1);
        assert_eq!(
            inputs.missing.first().map(|m| m.kind.as_str()),
            Some("Ingress")
        );
    }

    #[test]
    fn a_stale_watch_makes_the_merge_stale() {
        // provenance: derived from rule A2: the merged freshness is the least fresh.
        let mut parts = all_live();
        parts.services = Some(Arc::new(QueryResult::Value(Snapshot {
            value: vec![],
            freshness: Freshness::Stale {
                since: UNIX_EPOCH + Duration::from_secs(5),
            },
            scope: ResultScope::Complete,
        })));
        let Merged::Inputs { stale, .. } = merge_parts(&parts) else {
            panic!("expected inputs");
        };
        assert!(stale);
    }

    #[test]
    fn nothing_readable_is_a_failure_unless_every_refusal_is_rbac() {
        // provenance: derived from rule A1: an unreachable cluster is not "no access" and not an
        // empty graph; an RBAC refusal of everything is "no access" (the inputs say so).
        let unreachable = Parts {
            ingresses: failed(QueryErrorKind::ConnectionFailed),
            services: failed(QueryErrorKind::Forbidden),
            deployments: failed(QueryErrorKind::Forbidden),
            stateful_sets: failed(QueryErrorKind::Forbidden),
            daemon_sets: failed(QueryErrorKind::Forbidden),
            slices: failed(QueryErrorKind::Forbidden),
        };
        let Merged::Failed(error) = merge_parts(&unreachable) else {
            panic!("expected a failure");
        };
        assert_eq!(error.kind, QueryErrorKind::ConnectionFailed);
        assert!(error.message.contains("Service:") && error.message.contains("Ingress:"));
        let forbidden = Parts {
            ingresses: failed(QueryErrorKind::Forbidden),
            services: failed(QueryErrorKind::Forbidden),
            deployments: failed(QueryErrorKind::Forbidden),
            stateful_sets: failed(QueryErrorKind::Forbidden),
            daemon_sets: failed(QueryErrorKind::Forbidden),
            slices: failed(QueryErrorKind::Forbidden),
        };
        let Merged::Inputs { inputs, .. } = merge_parts(&forbidden) else {
            panic!("expected inputs");
        };
        assert_eq!(inputs.missing.len(), 6);
    }
}
