//! The trace: store -> ExternalSecret -> target Secret (key names only) -> the pods that use it,
//! each link naming the field it was established from, and the "Synced by" mark of a Secret.
//! A link that cannot be established says why; nothing is matched by name guess (rule A1).

use super::inputs::{Listed, SecretMeta};
use super::kinds::{EsoKind, GROUP};
use super::pods::SecretUse;
use super::rows::{CreationPolicy, EsRow, KeyNames, StoreRef, StoreRow};
use super::view::{EsyncView, items};
use serde::{Deserialize, Serialize};

/// A link that was established from a field, or the reason it was not.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Link<T> {
    /// Established.
    Established {
        /// The node.
        node: T,
        /// The field (or fields) the link came from.
        source: String,
    },
    /// Not established.
    NotEstablished {
        /// Why.
        reason: String,
    },
}

/// Whether the target Secret exists, from the metadata-only read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SecretExists {
    /// It was listed.
    Yes,
    /// The read succeeded and it is not there.
    No,
    /// The Secrets could not be listed.
    Unknown {
        /// Why.
        reason: String,
    },
}

/// Who owns the target Secret, from its `ownerReferences`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ownership {
    /// An `ownerReference` names this ExternalSecret.
    ThisExternalSecret,
    /// It has owners and none is this ExternalSecret.
    Other {
        /// `kind/name` of each owner.
        owners: Vec<String>,
    },
    /// It has no owner references.
    Unowned,
    /// The Secret is missing or the Secrets could not be listed.
    Unknown,
}

/// The Secret node of the trace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretNode {
    /// The Secret's namespace.
    pub namespace: String,
    /// The Secret's name.
    pub name: String,
    /// Declared key names, never values.
    pub keys: KeyNames,
    /// Whether it exists.
    pub exists: SecretExists,
    /// Who owns it.
    pub ownership: Ownership,
}

/// One pod that uses the Secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PodUse {
    /// The pod.
    pub pod: String,
    /// How it uses the Secret, each with its pod spec path.
    pub uses: Vec<SecretUse>,
}

/// Users that are not pods.
pub const OTHER_USERS_PENDING: &str = "Other users of the Secret (a KEDA TriggerAuthentication, for example) are read by the scaling view, not here; this trace covers pods only";

/// The trace of one ExternalSecret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Trace {
    /// The ExternalSecret the trace starts from.
    pub external_secret: EsRow,
    /// Its store, from `spec.secretStoreRef`.
    pub store: Link<StoreRow>,
    /// Its Secret, from `spec.target.name`.
    pub secret: Link<SecretNode>,
    /// The pods that use the Secret, from their specs, in the pods that exist now.
    pub pods: Link<Vec<PodUse>>,
    /// Always [`OTHER_USERS_PENDING`].
    pub other_users: String,
}

/// The source text of the pod link.
pub const PODS_SOURCE: &str = "pod spec: env.valueFrom.secretKeyRef, envFrom.secretRef, volumes[].secret.secretName, volumes[].projected.sources[].secret, imagePullSecrets";

/// What a Secret's "Synced by" mark says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncedBy {
    /// An `ownerReference` of the Secret names this ExternalSecret.
    Owner {
        /// The ExternalSecret's name.
        external_secret: String,
    },
    /// An ExternalSecret in the namespace names this Secret in `spec.target.name` (or by its own
    /// name), but the Secret has no owner reference to it (`creationPolicy` is not `Owner`, or
    /// the owner list was not readable).
    Targeted {
        /// The ExternalSecret's name.
        external_secret: String,
    },
    /// No ExternalSecret writes it.
    NotSynced,
    /// It cannot be told.
    Unknown {
        /// Why.
        reason: String,
    },
}

impl EsyncView {
    /// The trace of the ExternalSecret `namespace/name`, or `None` when it is not in the view.
    pub fn trace(&self, namespace: &str, name: &str) -> Option<Trace> {
        let es = items(&self.external_secrets)
            .iter()
            .find(|e| e.namespace == namespace && e.name == name)?
            .clone();
        let store = self.store_link(&es);
        let secret = Link::Established {
            node: self.secret_node(&es),
            source: es.target.source.field().to_owned(),
        };
        let pods = self.pod_link(&es);
        Some(Trace {
            external_secret: es,
            store,
            secret,
            pods,
            other_users: OTHER_USERS_PENDING.to_owned(),
        })
    }

    fn store_link(&self, es: &EsRow) -> Link<StoreRow> {
        let StoreRef::Store { kind, name } = &es.store else {
            let StoreRef::Unsupported { reason } = &es.store else {
                return Link::NotEstablished {
                    reason: "no store".to_owned(),
                };
            };
            return Link::NotEstablished {
                reason: reason.clone(),
            };
        };
        let list = match kind {
            EsoKind::SecretStore => &self.stores,
            EsoKind::ClusterSecretStore => &self.cluster_stores,
            EsoKind::ExternalSecret | EsoKind::ClusterExternalSecret => {
                return Link::NotEstablished {
                    reason: format!("{} is not a store kind", kind.kind_name()),
                };
            }
        };
        match list {
            Listed::Unavailable { reason } => Link::NotEstablished {
                reason: format!("the {} list could not be read: {reason}", kind.kind_name()),
            },
            Listed::Items(rows) => match rows.iter().find(|s| {
                s.name == *name
                    && (s.namespace.is_none() || s.namespace.as_deref() == Some(&es.namespace))
            }) {
                Some(store) => Link::Established {
                    node: store.clone(),
                    source: "spec.secretStoreRef (kind and name)".to_owned(),
                },
                None => Link::NotEstablished {
                    reason: format!(
                        "spec.secretStoreRef names {} {name}, which is not in the list read",
                        kind.kind_name()
                    ),
                },
            },
        }
    }

    fn secret_node(&self, es: &EsRow) -> SecretNode {
        let (exists, owners) = match &self.secrets {
            Listed::Unavailable { reason } => (
                SecretExists::Unknown {
                    reason: reason.clone(),
                },
                None,
            ),
            Listed::Items(secrets) => {
                match secrets
                    .iter()
                    .find(|s| s.namespace == es.namespace && s.name == es.target.name)
                {
                    Some(secret) => (SecretExists::Yes, Some(secret)),
                    None => (SecretExists::No, None),
                }
            }
        };
        SecretNode {
            namespace: es.namespace.clone(),
            name: es.target.name.clone(),
            keys: es.keys.clone(),
            exists,
            ownership: ownership(es, owners),
        }
    }

    fn pod_link(&self, es: &EsRow) -> Link<Vec<PodUse>> {
        match &self.pods {
            Listed::Unavailable { reason } => Link::NotEstablished {
                reason: format!("pods could not be read: {reason}"),
            },
            Listed::Items(pods) => {
                let users = pods
                    .iter()
                    .filter(|p| p.namespace == es.namespace)
                    .filter_map(|p| {
                        let uses: Vec<SecretUse> = p
                            .uses
                            .iter()
                            .filter(|u| u.secret == es.target.name)
                            .cloned()
                            .collect();
                        (!uses.is_empty()).then(|| PodUse {
                            pod: p.pod.clone(),
                            uses,
                        })
                    })
                    .collect();
                Link::Established {
                    node: users,
                    source: PODS_SOURCE.to_owned(),
                }
            }
        }
    }

    /// The "Synced by" mark for the Secret `namespace/name`. Derived: the ExternalSecret page
    /// (read 2026-11-30) says that with `creationPolicy: Owner` the controller sets
    /// `.metadata.ownerReferences` on the Secret, and `spec.target.name` defaults to the
    /// ExternalSecret's name.
    pub fn synced_by(&self, namespace: &str, secret: &str) -> SyncedBy {
        let Listed::Items(rows) = &self.external_secrets else {
            return SyncedBy::Unknown {
                reason: "the ExternalSecrets could not be listed".to_owned(),
            };
        };
        let meta: Option<&SecretMeta> = match &self.secrets {
            Listed::Items(all) => all
                .iter()
                .find(|s| s.namespace == namespace && s.name == secret),
            Listed::Unavailable { .. } => None,
        };
        let owner = meta.and_then(|m| {
            m.owners.iter().find_map(|o| {
                let in_group = o.api_version.split('/').next() == Some(GROUP);
                let named = rows
                    .iter()
                    .find(|e| e.namespace == namespace && e.name == o.name);
                (in_group && o.kind == EsoKind::ExternalSecret.kind_name())
                    .then_some(named)
                    .flatten()
            })
        });
        if let Some(es) = owner {
            return SyncedBy::Owner {
                external_secret: es.name.clone(),
            };
        }
        match rows
            .iter()
            .find(|e| e.namespace == namespace && e.target.name == secret)
        {
            Some(es) => SyncedBy::Targeted {
                external_secret: es.name.clone(),
            },
            None => SyncedBy::NotSynced,
        }
    }
}

fn ownership(es: &EsRow, meta: Option<&SecretMeta>) -> Ownership {
    let Some(meta) = meta else {
        return Ownership::Unknown;
    };
    if meta.owners.is_empty() {
        return Ownership::Unowned;
    }
    let this = meta.owners.iter().any(|o| {
        o.api_version.split('/').next() == Some(GROUP)
            && o.kind == EsoKind::ExternalSecret.kind_name()
            && o.name == es.name
    });
    if this {
        Ownership::ThisExternalSecret
    } else {
        Ownership::Other {
            owners: meta
                .owners
                .iter()
                .map(|o| format!("{}/{}", o.kind, o.name))
                .collect(),
        }
    }
}

/// Whether a creation policy means the controller sets an owner reference.
pub fn sets_owner(policy: &CreationPolicy) -> Option<bool> {
    match policy {
        CreationPolicy::Owner => Some(true),
        CreationPolicy::Merge | CreationPolicy::Orphan | CreationPolicy::None => Some(false),
        CreationPolicy::Unsupported(_) => None,
    }
}
