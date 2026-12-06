//! How the lists of several namespaces become one list, per kind of list (Wave 23). Pure.

use kubecortex_core::esync::{EsyncInputs, EsyncRead, Listed};
use kubecortex_core::{
    CustomList, CustomObject, DeploymentRow, EventRow, GatewayRow, KindRow, MissingKind, PartState,
    PodRow, QueryErrorKind, ReleaseList, SecretRow, TopologyInputs,
};
use std::cmp::Reverse;
use std::collections::BTreeSet;

/// A value that is read once per namespace.
pub(super) trait JoinNamespaces: Clone + Send + Sync + 'static {
    /// One value of the values of several namespaces, in the order the list has for a whole
    /// cluster (rule A7), so it does not depend on the order the namespaces were chosen in.
    fn join(parts: Vec<Self>) -> Self;

    /// What the namespace is when this answer is not a list at all (nothing in it could be read);
    /// `None` for an answer to join.
    fn not_read(&self) -> Option<PartState> {
        None
    }
}

/// Every row of `parts`, sorted by `key`. The sort is stable.
fn sorted<T, K: Ord>(parts: Vec<Vec<T>>, key: impl FnMut(&T) -> K) -> Vec<T> {
    let mut rows: Vec<T> = parts.into_iter().flatten().collect();
    rows.sort_by_key(key);
    rows
}

macro_rules! by_namespace_and_name {
    ($($row:ty),* $(,)?) => {$(
        impl JoinNamespaces for Vec<$row> {
            fn join(parts: Vec<Self>) -> Self {
                let mut rows: Self = parts.into_iter().flatten().collect();
                rows.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
                rows
            }
        }
    )*};
}

by_namespace_and_name!(
    PodRow,
    DeploymentRow,
    KindRow,
    SecretRow,
    CustomObject,
    GatewayRow,
);

impl JoinNamespaces for Vec<EventRow> {
    /// Newest first, as each namespace's own list.
    fn join(parts: Vec<Self>) -> Self {
        sorted(parts, |e| (Reverse(e.last_seen), e.namespace.clone()))
    }
}

impl JoinNamespaces for ReleaseList {
    fn join(parts: Vec<Self>) -> Self {
        let (rows, unreadable): (Vec<_>, Vec<_>) =
            parts.into_iter().map(|p| (p.rows, p.unreadable)).unzip();
        Self {
            rows: sorted(rows, |r| (r.namespace.clone(), r.name.clone())),
            unreadable: sorted(unreadable, |r| (r.namespace.clone(), r.name.clone())),
        }
    }
}

impl JoinNamespaces for Vec<CustomList> {
    /// One list, as a watch of a custom kind reports. The columns are the ones every namespace's
    /// list has: they differ only when the kind's definition changed between two answers.
    fn join(parts: Vec<Self>) -> Self {
        let lists: Vec<CustomList> = parts.into_iter().flatten().collect();
        let Some(first) = lists.first() else {
            return Vec::new();
        };
        let columns: Vec<String> = first
            .columns
            .iter()
            .filter(|c| lists.iter().all(|l| l.columns.contains(c)))
            .cloned()
            .collect();
        let rows = lists
            .into_iter()
            .map(|list| {
                let at: Vec<Option<usize>> = columns
                    .iter()
                    .map(|c| list.columns.iter().position(|own| own == c))
                    .collect();
                let same = list.columns == columns;
                list.rows
                    .into_iter()
                    .map(|mut row| {
                        if !same {
                            row.cells = at
                                .iter()
                                .filter_map(|i| i.and_then(|i| row.cells.get(i)).cloned())
                                .collect();
                        }
                        row
                    })
                    .collect()
            })
            .collect();
        vec![CustomList {
            columns,
            rows: <Vec<KindRow>>::join(rows),
        }]
    }
}

impl JoinNamespaces for Vec<TopologyInputs> {
    /// One set of inputs, as the topology watch reports. A kind one namespace could not read is
    /// missing from the whole, so no Service shows a readiness that was never checked.
    fn join(parts: Vec<Self>) -> Self {
        let mut all = TopologyInputs::default();
        let mut missing: Vec<MissingKind> = Vec::new();
        for inputs in parts.into_iter().flatten() {
            all.ingresses.extend(inputs.ingresses);
            all.services.extend(inputs.services);
            all.workloads.extend(inputs.workloads);
            all.endpoints.extend(inputs.endpoints);
            missing.extend(inputs.missing);
        }
        missing.sort_by(|a, b| a.kind.cmp(&b.kind));
        missing.dedup_by(|a, b| a.kind == b.kind);
        all.missing = missing;
        vec![all]
    }

    fn not_read(&self) -> Option<PartState> {
        let inputs = self.first()?;
        if !inputs.pending.is_empty() {
            return Some(PartState::Connecting);
        }
        let why = |kind: &str| {
            inputs
                .missing
                .iter()
                .find(|m| m.kind == kind)
                .map(|m| m.why)
        };
        let workloads = crate::topology::WORKLOAD_KINDS
            .iter()
            .map(|kind| why(kind))
            .collect::<Option<Vec<QueryErrorKind>>>()?;
        let kind = workloads
            .iter()
            .copied()
            .find(|k| *k != QueryErrorKind::Forbidden)
            .unwrap_or(QueryErrorKind::Forbidden);
        Some(PartState::Failed {
            kind,
            message: "no workload kind could be listed".to_owned(),
        })
    }
}

/// One list of what several namespaces gave. One that could not be read makes the whole
/// unavailable: a Secret or store "not found" must never mean "not read".
fn listed<T>(parts: Vec<Listed<Vec<T>>>) -> Listed<Vec<T>> {
    let mut items = Vec::new();
    let mut reasons = BTreeSet::new();
    for part in parts {
        match part {
            Listed::Items(rows) => items.extend(rows),
            Listed::Unavailable { reason } => {
                reasons.insert(reason);
            }
        }
    }
    if reasons.is_empty() {
        Listed::Items(items)
    } else {
        Listed::Unavailable {
            reason: reasons.into_iter().collect::<Vec<_>>().join("; "),
        }
    }
}

/// The list of a cluster-scoped kind, which every namespace's read holds in full: the first one
/// that was read.
fn same<T>(parts: Vec<Listed<Vec<T>>>) -> Listed<Vec<T>> {
    let mut refused = None;
    for part in parts {
        match part {
            read @ Listed::Items(_) => return read,
            unavailable @ Listed::Unavailable { .. } => {
                refused.get_or_insert(unavailable);
            }
        }
    }
    refused.unwrap_or(Listed::Items(Vec::new()))
}

fn join_inputs(first: EsyncInputs, rest: Vec<EsyncInputs>) -> EsyncInputs {
    let (version, served) = (first.version, first.served_versions.clone());
    let (mut stores, mut cluster_stores) = (Vec::new(), Vec::new());
    let (mut own, mut cluster) = (Vec::new(), Vec::new());
    let (mut secrets, mut pods) = (Vec::new(), Vec::new());
    for inputs in std::iter::once(first).chain(rest) {
        stores.push(inputs.stores);
        cluster_stores.push(inputs.cluster_stores);
        own.push(inputs.external_secrets);
        cluster.push(inputs.cluster_external_secrets);
        secrets.push(inputs.secrets);
        pods.push(inputs.pods);
    }
    EsyncInputs {
        version,
        served_versions: served,
        stores: listed(stores),
        cluster_stores: same(cluster_stores),
        external_secrets: listed(own),
        cluster_external_secrets: same(cluster),
        secrets: listed(secrets),
        pods: listed(pods),
    }
}

impl JoinNamespaces for EsyncRead {
    /// The operator is installed for the whole cluster, so an answer that says it is not stands
    /// for all when no namespace gave more.
    fn join(parts: Vec<Self>) -> Self {
        let mut inputs = Vec::new();
        let mut presence = None;
        for part in parts {
            match part {
                Self::Inputs(read) => inputs.push(*read),
                Self::Presence(p) => {
                    presence.get_or_insert(p);
                }
            }
        }
        let mut inputs = inputs.into_iter();
        match (inputs.next(), presence) {
            (Some(first), _) => Self::Inputs(Box::new(join_inputs(first, inputs.collect()))),
            (None, Some(presence)) => Self::Presence(presence),
            (None, None) => Self::Presence(kubecortex_core::OperatorPresence::NotReadable {
                reason: "no namespace was read".to_owned(),
            }),
        }
    }

    fn not_read(&self) -> Option<PartState> {
        match self {
            Self::Presence(_) => None,
            Self::Inputs(inputs) => match &inputs.external_secrets {
                Listed::Items(_) => None,
                Listed::Unavailable { reason } => Some(PartState::Failed {
                    kind: QueryErrorKind::Other,
                    message: reason.clone(),
                }),
            },
        }
    }
}
