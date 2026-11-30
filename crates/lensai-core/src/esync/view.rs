//! The Secret sync list: stores, ExternalSecrets and the attention list, judged at one instant.

use super::inputs::{EsyncInputs, EsyncRead, Listed, SecretMeta};
use super::kinds::{EsoKind, EsoVersion};
use super::pods::PodSecretUses;
use super::rows::{ClusterEsRow, EsRow, StoreRef, StoreRow};
use super::status::{Ready, RefreshState};
use crate::{CustomObject, OperatorPresence};
use serde::{Deserialize, Serialize};
use std::time::{Duration, SystemTime};

/// The whole answer for one context: the operator is unusable, or the view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EsyncState {
    /// No `externalsecrets.external-secrets.io` CRD.
    NotInstalled {
        /// The CRD that was looked for.
        crd: String,
    },
    /// The CRD exists (or could not be looked up) but instances cannot be read.
    NotReadable {
        /// Why.
        reason: String,
    },
    /// The CRD serves no version the app parses.
    UnsupportedVersion {
        /// What it serves.
        served: Vec<String>,
        /// What the app parses.
        known: Vec<String>,
    },
    /// Installed and read.
    Installed(Box<EsyncView>),
}

/// PushSecret is not read: the version it is served at was not verified (pending), so the view
/// says so instead of an empty list.
pub const PUSH_SECRET_NOT_READ: &str =
    "PushSecret is not read in this version: the API version it is served at has not been verified";

/// Who needs a look, and how badly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Severity {
    /// `Ready` is `False`.
    Failing,
    /// `Ready` is not known to be `True`: Unknown, absent or an unknown status.
    Unverified,
    /// Ready, but refreshed longer ago than its interval.
    Stale,
}

/// What attention is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Why {
    /// The object is not known to be Ready.
    NotReady {
        /// The `Ready` condition as read.
        ready: Ready,
        /// For a store: how many ExternalSecrets name it; 0 for an ExternalSecret.
        users: usize,
    },
    /// Refreshed longer ago than its interval.
    Stale {
        /// Time since `status.refreshTime`.
        age: Duration,
        /// `spec.refreshInterval`.
        interval: Duration,
    },
}

/// One entry of the attention list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attention {
    /// The kind.
    pub kind: EsoKind,
    /// The namespace; `None` for a cluster-scoped kind.
    pub namespace: Option<String>,
    /// The name.
    pub name: String,
    /// How bad.
    pub severity: Severity,
    /// Why.
    pub why: Why,
}

/// The Secret sync list for one context at one instant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EsyncView {
    /// The version read, shown to the user.
    pub version: EsoVersion,
    /// Every served version.
    pub served_versions: Vec<String>,
    /// SecretStores, sorted by namespace and name.
    pub stores: Listed<Vec<StoreRow>>,
    /// ClusterSecretStores, sorted by name.
    pub cluster_stores: Listed<Vec<StoreRow>>,
    /// ExternalSecrets, sorted by namespace and name.
    pub external_secrets: Listed<Vec<EsRow>>,
    /// ClusterExternalSecrets, sorted by name.
    pub cluster_external_secrets: Listed<Vec<ClusterEsRow>>,
    /// Always the not-read reason (see [`PUSH_SECRET_NOT_READ`]).
    pub push_secrets: String,
    /// The attention list, worst first.
    pub attention: Vec<Attention>,
    pub(super) secrets: Listed<Vec<SecretMeta>>,
    pub(super) pods: Listed<Vec<PodSecretUses>>,
}

impl EsyncState {
    /// Judges what a backend read at `now`.
    pub fn build(read: EsyncRead, now: SystemTime) -> Self {
        match read {
            EsyncRead::Presence(presence) => match presence {
                OperatorPresence::NotInstalled { crd } => Self::NotInstalled { crd },
                OperatorPresence::NotReadable { reason } => Self::NotReadable { reason },
                OperatorPresence::UnsupportedVersion { served, known } => {
                    Self::UnsupportedVersion { served, known }
                }
                // A backend sends inputs for an installed operator; if it sends this, nothing
                // was read, which is not an empty view (rule A1).
                OperatorPresence::Installed { .. } => Self::NotReadable {
                    reason:
                        "the backend reported External Secrets as installed but sent no objects"
                            .to_owned(),
                },
            },
            EsyncRead::Inputs(inputs) => Self::Installed(Box::new(EsyncView::build(*inputs, now))),
        }
    }
}

fn map_list<T, U>(list: Listed<Vec<T>>, f: impl Fn(&T) -> Option<U>) -> Listed<Vec<U>> {
    match list {
        Listed::Items(items) => Listed::Items(items.iter().filter_map(f).collect()),
        Listed::Unavailable { reason } => Listed::Unavailable { reason },
    }
}

fn sorted_stores(list: Listed<Vec<CustomObject>>, kind: EsoKind) -> Listed<Vec<StoreRow>> {
    match map_list(list, |o| Some(StoreRow::from_object(kind, o))) {
        Listed::Items(mut rows) => {
            rows.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
            Listed::Items(rows)
        }
        unavailable @ Listed::Unavailable { .. } => unavailable,
    }
}

impl EsyncView {
    /// Builds the view from `inputs`, judging refresh at `now`.
    pub fn build(inputs: EsyncInputs, now: SystemTime) -> Self {
        let stores = sorted_stores(inputs.stores, EsoKind::SecretStore);
        let cluster_stores = sorted_stores(inputs.cluster_stores, EsoKind::ClusterSecretStore);
        let external_secrets =
            match map_list(inputs.external_secrets, |o| EsRow::from_object(o, now)) {
                Listed::Items(mut rows) => {
                    rows.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
                    Listed::Items(rows)
                }
                unavailable @ Listed::Unavailable { .. } => unavailable,
            };
        let cluster_external_secrets = match map_list(inputs.cluster_external_secrets, |o| {
            Some(ClusterEsRow::from_object(o))
        }) {
            Listed::Items(mut rows) => {
                rows.sort_by(|a, b| a.name.cmp(&b.name));
                Listed::Items(rows)
            }
            unavailable @ Listed::Unavailable { .. } => unavailable,
        };
        let mut view = Self {
            version: inputs.version,
            served_versions: inputs.served_versions,
            stores,
            cluster_stores,
            external_secrets,
            cluster_external_secrets,
            push_secrets: PUSH_SECRET_NOT_READ.to_owned(),
            attention: Vec::new(),
            secrets: inputs.secrets,
            pods: inputs.pods,
        };
        view.attention = view.attention_list();
        view
    }

    /// The ExternalSecrets that name `store` (a SecretStore only counts those in its own
    /// namespace).
    pub fn users_of_store(&self, store: &StoreRow) -> usize {
        let Listed::Items(rows) = &self.external_secrets else {
            return 0;
        };
        rows.iter()
            .filter(|es| match &es.store {
                StoreRef::Store { kind, name } => {
                    *kind == store.kind
                        && *name == store.name
                        && (store.namespace.is_none()
                            || store.namespace.as_ref() == Some(&es.namespace))
                }
                StoreRef::Unsupported { .. } => false,
            })
            .count()
    }

    /// Derived from wave-11.md "attention list (not Ready, or older than its refresh interval)":
    /// every store and ExternalSecret whose `Ready` is not `True`, then every Ready
    /// ExternalSecret that is stale. An object appears once. Worst first, then by kind,
    /// namespace and name.
    fn attention_list(&self) -> Vec<Attention> {
        let mut out = Vec::new();
        for list in [&self.stores, &self.cluster_stores] {
            for store in items(list) {
                if let Some(severity) = not_ready_severity(&store.ready) {
                    out.push(Attention {
                        kind: store.kind,
                        namespace: store.namespace.clone(),
                        name: store.name.clone(),
                        severity,
                        why: Why::NotReady {
                            ready: store.ready.clone(),
                            users: self.users_of_store(store),
                        },
                    });
                }
            }
        }
        for es in items(&self.external_secrets) {
            let (severity, why) = match (not_ready_severity(&es.ready), &es.refresh) {
                (Some(severity), _) => (
                    severity,
                    Why::NotReady {
                        ready: es.ready.clone(),
                        users: 0,
                    },
                ),
                (None, RefreshState::Stale { age, interval }) => (
                    Severity::Stale,
                    Why::Stale {
                        age: *age,
                        interval: *interval,
                    },
                ),
                (
                    None,
                    RefreshState::Fresh { .. }
                    | RefreshState::NotPeriodic(_)
                    | RefreshState::Unknown { .. },
                ) => continue,
            };
            out.push(Attention {
                kind: EsoKind::ExternalSecret,
                namespace: Some(es.namespace.clone()),
                name: es.name.clone(),
                severity,
                why,
            });
        }
        for cluster in items(&self.cluster_external_secrets) {
            if let Some(severity) = not_ready_severity(&cluster.ready) {
                out.push(Attention {
                    kind: EsoKind::ClusterExternalSecret,
                    namespace: None,
                    name: cluster.name.clone(),
                    severity,
                    why: Why::NotReady {
                        ready: cluster.ready.clone(),
                        users: 0,
                    },
                });
            }
        }
        out.sort_by(|a, b| {
            (a.severity, a.kind, &a.namespace, &a.name).cmp(&(
                b.severity,
                b.kind,
                &b.namespace,
                &b.name,
            ))
        });
        out
    }
}

pub(super) fn items<T>(list: &Listed<Vec<T>>) -> &[T] {
    match list {
        Listed::Items(items) => items,
        Listed::Unavailable { .. } => &[],
    }
}

fn not_ready_severity(ready: &Ready) -> Option<Severity> {
    match ready {
        Ready::Ready { .. } => None,
        Ready::NotReady { .. } => Some(Severity::Failing),
        Ready::Unknown { .. } | Ready::NoCondition | Ready::Unsupported { .. } => {
            Some(Severity::Unverified)
        }
    }
}
