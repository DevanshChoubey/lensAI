//! Reads for the saved history and for Compare (Wave 40): every Secret's key names and sizes in a
//! scope, and two Secrets compared key by key. Neither answer holds a value (rule D7).
//!
//! The comparison needs to know whether two values are equal, so [`Seal`] keeps a SHA-256 digest
//! of the value's base64 text next to its size while the two secrets are read. The digests are
//! compared inside [`compare_secrets`] and dropped there; only names, sizes and a verdict leave.

use super::meta::{SecretMeta, base64_decoded_len, secret_row};
use super::not_namespaced;
use crate::actions::target_of;
use crate::backend::BoxFuture;
use crate::kube_backend::classify::query_error;
use crate::kube_backend::kube_error::call;
use crate::kube_backend::reads::read_value;
use kubecortex_core::compare::{SecretComparison, compare_secret_keys};
use kubecortex_core::{
    ContextId, ObjectRef, QueryError, QueryErrorKind, QueryResult, ReadScope, SecretRow, Target,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use kubecortex_kube::k8s_openapi::{Metadata, NamespaceResourceScope, Resource};
use kubecortex_kube::kube::Api;
use kubecortex_kube::kube::api::ListParams;
use serde::de::{self, Deserialize, Deserializer, Visitor};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

/// The size of a value and a digest of its text; the text itself is dropped as it is read.
#[derive(Clone, PartialEq, Eq)]
pub(super) struct Seal {
    size: Option<u64>,
    digest: [u8; 32],
}

struct SealVisitor;

impl Visitor<'_> for SealVisitor {
    type Value = Seal;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a base64 string")
    }

    // Nothing here puts the text into an error: only its length and digest are kept.
    fn visit_str<E: de::Error>(self, text: &str) -> Result<Seal, E> {
        Ok(Seal {
            size: base64_decoded_len(text),
            digest: Sha256::digest(text.as_bytes()).into(),
        })
    }
}

impl<'de> Deserialize<'de> for Seal {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(SealVisitor)
    }
}

/// A secret with each value reduced to its [`Seal`].
#[derive(Clone, serde::Deserialize)]
pub(super) struct SealedSecret {
    metadata: ObjectMeta,
    #[serde(default)]
    data: Option<BTreeMap<String, Seal>>,
}

// Hand-written: only names and sizes can be formatted.
impl fmt::Debug for SealedSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let keys: Vec<(&String, Option<u64>)> = self
            .data
            .iter()
            .flatten()
            .map(|(k, v)| (k, v.size))
            .collect();
        f.debug_struct("SealedSecret")
            .field("name", &self.metadata.name)
            .field("keys_and_sizes", &keys)
            .finish_non_exhaustive()
    }
}

impl Resource for SealedSecret {
    const API_VERSION: &'static str = "v1";
    const GROUP: &'static str = "";
    const KIND: &'static str = "Secret";
    const VERSION: &'static str = "v1";
    const URL_PATH_SEGMENT: &'static str = "secrets";
    type Scope = NamespaceResourceScope;
}

impl Metadata for SealedSecret {
    type Ty = ObjectMeta;

    fn metadata(&self) -> &ObjectMeta {
        &self.metadata
    }

    fn metadata_mut(&mut self) -> &mut ObjectMeta {
        &mut self.metadata
    }
}

fn keys_of(secret: &SealedSecret, name: &str) -> Result<BTreeMap<String, (u64, [u8; 32])>, String> {
    let mut out = BTreeMap::new();
    for (key, seal) in secret.data.iter().flatten() {
        let size = seal
            .size
            .ok_or_else(|| format!("the value of key {key:?} in {name} is not base64"))?;
        out.insert(key.clone(), (size, seal.digest));
    }
    Ok(out)
}

#[expect(
    clippy::result_large_err,
    reason = "QueryError is the backend trait's error type; this future is awaited once and the error is returned as is"
)]
async fn sealed(
    client: kubecortex_kube::kube::Client,
    target: &ObjectRef,
) -> Result<BTreeMap<String, (u64, [u8; 32])>, QueryError> {
    let shown = target_of(target);
    let Some(namespace) = target.namespace.as_deref() else {
        return Err(not_namespaced(target));
    };
    let api: Api<SealedSecret> = Api::namespaced(client, namespace);
    let secret = call(api.get(&target.name))
        .await
        .map_err(|e| e.to_query_error(&shown))?;
    keys_of(&secret, &target.name).map_err(|message| QueryError {
        kind: QueryErrorKind::Other,
        target: shown,
        message,
    })
}

/// Two secrets compared key by key: names, sizes and a verdict. No value leaves this function.
pub(in crate::kube_backend) fn compare_secrets(
    cache: Arc<ClientCache>,
    a: &ObjectRef,
    b: &ObjectRef,
) -> BoxFuture<QueryResult<SecretComparison>> {
    let (a, b) = (a.clone(), b.clone());
    Box::pin(async move {
        let client = match cache.get(&a.context.0).await {
            Ok(client) => client,
            Err(message) => return QueryResult::Error(query_error(&target_of(&a), &message)),
        };
        let left = match sealed(client.clone(), &a).await {
            Ok(k) => k,
            Err(e) => return QueryResult::Error(e),
        };
        let right = match sealed(client, &b).await {
            Ok(k) => k,
            Err(e) => return QueryResult::Error(e),
        };
        read_value(compare_secret_keys(&left, &right))
    })
}

/// Every secret's key names and sizes in `scope`, listed page by page.
pub(in crate::kube_backend) fn secret_rows(
    cache: Arc<ClientCache>,
    context: ContextId,
    scope: ReadScope,
) -> BoxFuture<QueryResult<Vec<SecretRow>>> {
    Box::pin(async move {
        let target = Target {
            context: context.clone(),
            namespace: match &scope {
                ReadScope::One(ns) => Some(ns.clone()),
                ReadScope::All => None,
            },
            kind: "Secret".to_owned(),
            name: None,
        };
        let client = match cache.get(&context.0).await {
            Ok(client) => client,
            Err(message) => return QueryResult::Error(query_error(&target, &message)),
        };
        let api: Api<SecretMeta> = match &scope {
            ReadScope::One(ns) => Api::namespaced(client, ns),
            ReadScope::All => Api::all(client),
        };
        let params = ListParams::default().limit(500);
        let mut page = params.clone();
        let mut rows = Vec::new();
        loop {
            let found = match call(api.list(&page)).await {
                Ok(found) => found,
                Err(e) => {
                    let shown = Target {
                        context: context.clone(),
                        namespace: target.namespace.clone(),
                        kind: "Secret".to_owned(),
                        name: None,
                    };
                    return QueryResult::Error(e.to_query_error(&shown));
                }
            };
            let next = found.metadata.continue_.clone().filter(|t| !t.is_empty());
            // A secret whose row cannot be made (a value that is not base64) is left out of the
            // record: its changes cannot be told, and no size is guessed.
            rows.extend(found.items.iter().filter_map(|s| secret_row(s).ok()));
            match next {
                Some(t) => page = params.clone().continue_token(&t),
                None => break,
            }
        }
        rows.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
        read_value(rows)
    })
}
