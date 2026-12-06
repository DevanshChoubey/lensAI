//! What a backend hands to the engine: the External Secrets objects, reduced to the fields the
//! engine reads, plus metadata-only Secret and pod facts. No Secret data is ever in here (D7).

use super::kinds::EsoVersion;
use super::pods::PodSecretUses;
use crate::{CustomObject, OperatorPresence};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// A list that was read, or the reason it could not be (rule A1: never an empty list standing in
/// for "forbidden" or "not served").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Listed<T> {
    /// The items.
    Items(T),
    /// The read failed or was refused.
    Unavailable {
        /// Why, in words for the user.
        reason: String,
    },
}

/// One `metadata.ownerReferences` entry of a Secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerRef {
    /// `apiVersion` of the owner.
    pub api_version: String,
    /// `kind` of the owner.
    pub kind: String,
    /// `name` of the owner.
    pub name: String,
}

/// What a metadata-only read of a Secret returned: identity and owners, nothing else. Labels and
/// annotations are left out on purpose (an annotation such as `last-applied-configuration` can
/// hold the data).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretMeta {
    /// The namespace.
    pub namespace: String,
    /// The name.
    pub name: String,
    /// Its owners.
    pub owners: Vec<OwnerRef>,
}

/// Everything read for the Secret sync screens at one version.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EsyncInputs {
    /// The version the objects were read at.
    pub version: EsoVersion,
    /// Every version the CRD serves, sorted.
    pub served_versions: Vec<String>,
    /// SecretStores.
    pub stores: Listed<Vec<CustomObject>>,
    /// ClusterSecretStores.
    pub cluster_stores: Listed<Vec<CustomObject>>,
    /// ExternalSecrets.
    pub external_secrets: Listed<Vec<CustomObject>>,
    /// ClusterExternalSecrets.
    pub cluster_external_secrets: Listed<Vec<CustomObject>>,
    /// Secrets, metadata only.
    pub secrets: Listed<Vec<SecretMeta>>,
    /// Pods and the Secrets they use.
    pub pods: Listed<Vec<PodSecretUses>>,
}

/// What a backend returns: the family's presence when it is not usable, or the inputs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EsyncRead {
    /// The operator is not installed, not readable, or served at no version the app parses.
    /// Never `OperatorPresence::Installed`; the backend sends `Inputs` for that.
    Presence(OperatorPresence),
    /// Installed and read.
    Inputs(Box<EsyncInputs>),
}

fn pick(value: Option<&Value>, keys: &[&str]) -> Map<String, Value> {
    let mut out = Map::new();
    if let Some(map) = value.and_then(Value::as_object) {
        for key in keys {
            if let Some(v) = map.get(*key) {
                out.insert((*key).to_owned(), v.clone());
            }
        }
    }
    out
}

fn conditions(status: Option<&Value>) -> Value {
    let list: Vec<Value> = status
        .and_then(|s| s.get("conditions"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|c| Value::Object(pick(Some(c), &["type", "status", "reason", "message"])))
        .collect();
    json!({"conditions": list})
}

/// A store with `spec.provider` reduced to its key (the provider's own settings can hold
/// literals) and `status` reduced to its conditions.
fn reduced_store(object: &CustomObject) -> CustomObject {
    let provider: Map<String, Value> = object
        .fields
        .get("spec")
        .and_then(|s| s.get("provider"))
        .and_then(Value::as_object)
        .map_or_else(Map::new, |m| {
            m.keys().map(|k| (k.clone(), json!({}))).collect()
        });
    reduced(
        object,
        json!({"provider": provider}),
        conditions(object.fields.get("status")),
    )
}

/// An ExternalSecret reduced to the fields the engine reads. `data` entries keep only
/// `secretKey`; `dataFrom` and `target.template` keep only that they exist.
fn reduced_external_secret(object: &CustomObject) -> CustomObject {
    let spec = object.fields.get("spec");
    let mut out = pick(
        spec,
        &["refreshInterval", "refreshPolicy", "secretStoreRef"],
    );
    let mut target = pick(
        spec.and_then(|s| s.get("target")),
        &["name", "creationPolicy"],
    );
    if spec
        .and_then(|s| s.get("target"))
        .and_then(|t| t.get("template"))
        .is_some_and(|t| !t.is_null())
    {
        target.insert("template".to_owned(), json!({}));
    }
    out.insert("target".to_owned(), Value::Object(target));
    let data: Vec<Value> = spec
        .and_then(|s| s.get("data"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .map(|e| Value::Object(pick(Some(e), &["secretKey"])))
        .collect();
    out.insert("data".to_owned(), Value::Array(data));
    let from = spec
        .and_then(|s| s.get("dataFrom"))
        .and_then(Value::as_array);
    if let Some(from) = from {
        out.insert(
            "dataFrom".to_owned(),
            Value::Array(from.iter().map(|_| json!({})).collect()),
        );
    }
    let mut status = pick(object.fields.get("status"), &["refreshTime"]);
    if let Some(c) = conditions(object.fields.get("status")).get("conditions") {
        status.insert("conditions".to_owned(), c.clone());
    }
    reduced(object, Value::Object(out), Value::Object(status))
}

fn reduced(object: &CustomObject, spec: Value, status: Value) -> CustomObject {
    let mut copy = CustomObject {
        namespace: object.namespace.clone(),
        name: object.name.clone(),
        resource_version: object.resource_version.clone(),
        created: object.created,
        labels: std::collections::BTreeMap::default(),
        annotations: std::collections::BTreeMap::default(),
        fields: std::collections::BTreeMap::default(),
        lifecycle: crate::operators::ObjectLifecycle::default(),
    };
    copy.fields.insert("spec".to_owned(), spec);
    copy.fields.insert("status".to_owned(), status);
    copy
}

impl EsyncInputs {
    /// Builds inputs from raw objects, reducing each to the fields the engine reads. Backends
    /// call this, so what travels onward (and what `Debug` prints) holds no provider setting,
    /// no template and no stray `data`.
    #[expect(
        clippy::too_many_arguments,
        reason = "one argument per list read; a struct would only restate this one"
    )]
    pub fn new(
        version: EsoVersion,
        served_versions: Vec<String>,
        stores: Listed<Vec<CustomObject>>,
        cluster_stores: Listed<Vec<CustomObject>>,
        external_secrets: Listed<Vec<CustomObject>>,
        cluster_external_secrets: Listed<Vec<CustomObject>>,
        secrets: Listed<Vec<SecretMeta>>,
        pods: Listed<Vec<PodSecretUses>>,
    ) -> Self {
        let each = |l: Listed<Vec<CustomObject>>, f: fn(&CustomObject) -> CustomObject| match l {
            Listed::Items(items) => Listed::Items(items.iter().map(f).collect()),
            Listed::Unavailable { reason } => Listed::Unavailable { reason },
        };
        Self {
            version,
            served_versions,
            stores: each(stores, reduced_store),
            cluster_stores: each(cluster_stores, reduced_store),
            external_secrets: each(external_secrets, reduced_external_secret),
            cluster_external_secrets: each(cluster_external_secrets, |o| {
                reduced(o, json!({}), conditions(o.fields.get("status")))
            }),
            secrets,
            pods,
        }
    }
}
