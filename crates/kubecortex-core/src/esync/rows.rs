//! Typed rows read from `CustomObject`s by allow-list (rule D7): only the fields named here are
//! taken, so a literal inside `spec.provider` or a stray `data` never reaches a row.

use super::kinds::EsoKind;
use super::status::{Ready, RefreshState};
use super::time::parse_rfc3339;
use crate::CustomObject;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::SystemTime;

fn str_at<'a>(value: Option<&'a Value>, key: &str) -> Option<&'a str> {
    value.and_then(|v| v.get(key)).and_then(Value::as_str)
}

fn shown(text: &str) -> String {
    text.chars().take(253).collect()
}

/// The provider a store talks to: the single key under `spec.provider` (for example `vault`).
/// Only the name is kept; the provider's own settings are not carried (rule D7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProviderName {
    /// Exactly one provider is configured.
    Named(String),
    /// None, or more than one, is configured.
    Unsupported {
        /// Why no single provider could be named.
        reason: String,
    },
}

/// One SecretStore or ClusterSecretStore.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoreRow {
    /// `SecretStore` or `ClusterSecretStore`.
    pub kind: EsoKind,
    /// The namespace; `None` for a ClusterSecretStore.
    pub namespace: Option<String>,
    /// The name.
    pub name: String,
    /// The provider's name.
    pub provider: ProviderName,
    /// The `Ready` condition.
    pub ready: Ready,
    /// `metadata.resourceVersion`.
    pub resource_version: String,
    /// `metadata.creationTimestamp`.
    pub created: Option<SystemTime>,
}

impl StoreRow {
    /// Reads a store object of `kind`.
    pub fn from_object(kind: EsoKind, object: &CustomObject) -> Self {
        let provider = match object
            .fields
            .get("spec")
            .and_then(|s| s.get("provider"))
            .and_then(Value::as_object)
        {
            Some(map) if map.len() == 1 => map.keys().next().map_or_else(
                || unsupported_provider("none"),
                |k| ProviderName::Named(shown(k)),
            ),
            Some(map) if map.is_empty() => unsupported_provider("none"),
            Some(_) => unsupported_provider("more than one"),
            None => ProviderName::Unsupported {
                reason: "spec.provider is not set".to_owned(),
            },
        };
        Self {
            kind,
            namespace: object.namespace.clone(),
            name: object.name.clone(),
            provider,
            ready: Ready::from_status(object.fields.get("status")),
            resource_version: object.resource_version.clone(),
            created: object.created,
        }
    }
}

fn unsupported_provider(which: &str) -> ProviderName {
    ProviderName::Unsupported {
        reason: format!("spec.provider configures {which} provider"),
    }
}

/// Which store an ExternalSecret names in `spec.secretStoreRef`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum StoreRef {
    /// A store of a known kind.
    Store {
        /// `SecretStore` or `ClusterSecretStore`.
        kind: EsoKind,
        /// `spec.secretStoreRef.name`.
        name: String,
    },
    /// The reference is missing a field or names a kind the app does not know.
    Unsupported {
        /// Why.
        reason: String,
    },
}

/// The Secret an ExternalSecret writes, and which field named it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TargetSecret {
    /// The Secret's name.
    pub name: String,
    /// The field it came from.
    pub source: TargetSource,
}

/// Where a target Secret's name came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TargetSource {
    /// `spec.target.name`.
    SpecTargetName,
    /// `metadata.name`, because `spec.target.name` is not set ("Defaults to .metadata.name of
    /// the ExternalSecret", ExternalSecret API page, read 2026-11-30).
    MetadataName,
}

impl TargetSource {
    /// The field path, for a trace link to show.
    pub fn field(self) -> &'static str {
        match self {
            Self::SpecTargetName => "spec.target.name",
            Self::MetadataName => "metadata.name (spec.target.name is not set)",
        }
    }
}

/// `spec.target.creationPolicy`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CreationPolicy {
    /// `Owner` (the default): the controller sets `ownerReferences` on the Secret.
    Owner,
    /// `Merge`: the Secret is not created or owned by the ExternalSecret.
    Merge,
    /// `Orphan`: no `ownerReferences`.
    Orphan,
    /// `None`.
    None,
    /// A value the app does not know, as written.
    Unsupported(String),
}

/// The key names an ExternalSecret declares for its Secret (never values).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeyNames {
    /// Exactly these keys, sorted, from `spec.data[].secretKey`.
    Known(Vec<String>),
    /// The names cannot be told without reading the Secret's data, which the app never does.
    Unsupported {
        /// Why.
        reason: String,
    },
}

impl KeyNames {
    /// Derived (ExternalSecret API page, read 2026-11-30): `spec.data[].secretKey` names a key
    /// of the target; `spec.dataFrom` extracts "all values", so its keys are unknown; a
    /// `spec.target.template` builds the Secret's content and can add keys. Any of the last two,
    /// or a `data` entry without a `secretKey`, makes the names unknowable here.
    pub fn from_spec(spec: Option<&Value>) -> Self {
        let from = spec
            .and_then(|s| s.get("dataFrom"))
            .and_then(Value::as_array);
        if from.is_some_and(|a| !a.is_empty()) {
            return Self::unsupported(
                "spec.dataFrom extracts every key under its remote reference; their names are only in the Secret's data, which is never read",
            );
        }
        let template = spec
            .and_then(|s| s.get("target"))
            .and_then(|t| t.get("template"));
        if template.is_some_and(|t| !t.is_null()) {
            return Self::unsupported(
                "spec.target.template builds the Secret's content and can add or rename keys; they are only in the Secret's data, which is never read",
            );
        }
        let mut keys = Vec::new();
        for entry in spec
            .and_then(|s| s.get("data"))
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            match entry.get("secretKey").and_then(Value::as_str) {
                Some(key) if !key.is_empty() => keys.push(shown(key)),
                Some(_) | None => {
                    return Self::unsupported("a spec.data entry has no secretKey");
                }
            }
        }
        keys.sort();
        keys.dedup();
        Self::Known(keys)
    }

    fn unsupported(reason: &str) -> Self {
        Self::Unsupported {
            reason: reason.to_owned(),
        }
    }
}

/// One ExternalSecret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EsRow {
    /// The namespace.
    pub namespace: String,
    /// The name.
    pub name: String,
    /// The store it names (`spec.secretStoreRef`).
    pub store: StoreRef,
    /// The Secret it writes.
    pub target: TargetSecret,
    /// `spec.target.creationPolicy`.
    pub creation_policy: CreationPolicy,
    /// `spec.refreshInterval` as written, when set.
    pub refresh_interval: Option<String>,
    /// `status.refreshTime`, when set and a valid timestamp.
    pub last_refresh: Option<SystemTime>,
    /// Refresh against the interval.
    pub refresh: RefreshState,
    /// The `Ready` condition.
    pub ready: Ready,
    /// The key names of the Secret.
    pub keys: KeyNames,
    /// `metadata.resourceVersion`, the version a force sync binds to.
    pub resource_version: String,
    /// `metadata.creationTimestamp`.
    pub created: Option<SystemTime>,
}

impl EsRow {
    /// Reads an ExternalSecret at `now`. An object with no namespace is `None`: an
    /// ExternalSecret is namespaced.
    pub fn from_object(object: &CustomObject, now: SystemTime) -> Option<Self> {
        let namespace = object.namespace.clone()?;
        let spec = object.fields.get("spec");
        let status = object.fields.get("status");
        let target = spec.and_then(|s| s.get("target"));
        let target = match str_at(target, "name").filter(|n| !n.is_empty()) {
            Some(name) => TargetSecret {
                name: shown(name),
                source: TargetSource::SpecTargetName,
            },
            None => TargetSecret {
                name: object.name.clone(),
                source: TargetSource::MetadataName,
            },
        };
        let creation_policy = match str_at(spec.and_then(|s| s.get("target")), "creationPolicy") {
            None | Some("Owner") => CreationPolicy::Owner,
            Some("Merge") => CreationPolicy::Merge,
            Some("Orphan") => CreationPolicy::Orphan,
            Some("None") => CreationPolicy::None,
            Some(other) => CreationPolicy::Unsupported(shown(other)),
        };
        Some(Self {
            namespace,
            name: object.name.clone(),
            store: store_ref(spec.and_then(|s| s.get("secretStoreRef"))),
            target,
            creation_policy,
            refresh_interval: str_at(spec, "refreshInterval").map(shown),
            last_refresh: str_at(status, "refreshTime").and_then(parse_rfc3339),
            refresh: RefreshState::judge(spec, status, now),
            ready: Ready::from_status(status),
            keys: KeyNames::from_spec(spec),
            resource_version: object.resource_version.clone(),
            created: object.created,
        })
    }
}

fn store_ref(reference: Option<&Value>) -> StoreRef {
    let Some(name) = str_at(reference, "name").filter(|n| !n.is_empty()) else {
        return StoreRef::Unsupported {
            reason: "spec.secretStoreRef.name is not set (the store may come from spec.data[].sourceRef, which is not read)".to_owned(),
        };
    };
    // pending: the default kind when `kind` is omitted is not stated on the pages read, so an
    // omitted kind is unsupported rather than assumed to be SecretStore.
    match str_at(reference, "kind") {
        Some("SecretStore") => StoreRef::Store {
            kind: EsoKind::SecretStore,
            name: shown(name),
        },
        Some("ClusterSecretStore") => StoreRef::Store {
            kind: EsoKind::ClusterSecretStore,
            name: shown(name),
        },
        Some(other) => StoreRef::Unsupported {
            reason: format!("unknown spec.secretStoreRef.kind '{}'", shown(other)),
        },
        None => StoreRef::Unsupported {
            reason: "spec.secretStoreRef.kind is not set and its default is not verified"
                .to_owned(),
        },
    }
}

/// One ClusterExternalSecret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClusterEsRow {
    /// The name.
    pub name: String,
    /// The `Ready` condition.
    pub ready: Ready,
    /// `metadata.resourceVersion`.
    pub resource_version: String,
}

impl ClusterEsRow {
    /// Reads a ClusterExternalSecret.
    pub fn from_object(object: &CustomObject) -> Self {
        Self {
            name: object.name.clone(),
            ready: Ready::from_status(object.fields.get("status")),
            resource_version: object.resource_version.clone(),
        }
    }
}
