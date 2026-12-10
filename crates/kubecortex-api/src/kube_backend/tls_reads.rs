//! The Certificates read (Wave 39b, IR-15): the `tls.crt` of every Secret of type
//! `kubernetes.io/tls`, and nothing else of any Secret.
//!
//! The API server returns a Secret's whole `data` in one answer, so `tls.key` does cross the
//! wire in the same response as `tls.crt`; there is no way to ask for one key. What this module
//! guarantees is what happens next: the answer is decoded into [`TlsSecretItem`], whose `data`
//! visitor keeps the text of the key `tls.crt` and skips every other value without allocating
//! it (`IgnoredAny`). `tls.key` is never decoded, held, logged or passed on, and `Opaque`
//! Secrets are not transferred at all: the list asks the server for `type=kubernetes.io/tls`.
//! A decode failure is reported without the server's text, which may quote a value.

use super::kube_error::{CallError, call};
use super::references::api_of;
use crate::backend::BoxFuture;
use base64::Engine as _;
use kubecortex_core::{
    ContextId, QueryError, QueryErrorKind, QueryResult, ReadScope, ResultScope, Target,
    TlsSecretCrt, TlsSecrets,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta;
use kubecortex_kube::k8s_openapi::{Metadata, NamespaceResourceScope, Resource};
use kubecortex_kube::kube::api::ListParams;
use kubecortex_kube::kube::{self, Client};
use serde::de::{Deserialize, Deserializer, IgnoredAny, MapAccess, Visitor};
use std::fmt;
use std::sync::Arc;

/// The Secret type this read lists.
const TLS_TYPE: &str = "kubernetes.io/tls";
/// The one key read.
const CRT_KEY: &str = "tls.crt";
/// Secrets per page: each may hold up to 1 MiB.
const PAGE: u32 = 100;

/// `data` of a Secret reduced to the base64 text of `tls.crt`. Other keys are skipped as they
/// are read.
#[derive(Clone)]
struct CrtOnly(Option<String>);

struct CrtVisitor;

impl<'de> Visitor<'de> for CrtVisitor {
    type Value = CrtOnly;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a map of Secret keys")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<CrtOnly, A::Error> {
        let mut crt = None;
        while let Some(key) = map.next_key::<String>()? {
            if key == CRT_KEY {
                crt = Some(map.next_value::<String>()?);
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        Ok(CrtOnly(crt))
    }
}

impl<'de> Deserialize<'de> for CrtOnly {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(CrtVisitor)
    }
}

/// A Secret as this read decodes it: the metadata, the type and the text of `tls.crt`.
#[derive(Clone, serde::Deserialize)]
pub(super) struct TlsSecretItem {
    metadata: ObjectMeta,
    #[serde(default)]
    data: Option<CrtOnly>,
    #[serde(default, rename = "type")]
    type_: Option<String>,
}

// Hand-written: nothing that formats an item can show a value.
impl fmt::Debug for TlsSecretItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TlsSecretItem")
            .field("name", &self.metadata.name)
            .field("namespace", &self.metadata.namespace)
            .field("has_crt", &self.data.as_ref().is_some_and(|d| d.0.is_some()))
            .finish_non_exhaustive()
    }
}

impl Resource for TlsSecretItem {
    const API_VERSION: &'static str = "v1";
    const GROUP: &'static str = "";
    const KIND: &'static str = "Secret";
    const VERSION: &'static str = "v1";
    const URL_PATH_SEGMENT: &'static str = "secrets";
    type Scope = NamespaceResourceScope;
}

impl Metadata for TlsSecretItem {
    type Ty = ObjectMeta;

    fn metadata(&self) -> &ObjectMeta {
        &self.metadata
    }

    fn metadata_mut(&mut self) -> &mut ObjectMeta {
        &mut self.metadata
    }
}

/// The decoded `tls.crt` of an item, or `None` when it has no such key. A value that is not
/// base64 is passed on as its own text, so the parser says it is not a PEM certificate (the API
/// server always writes base64, so this is only a damaged answer).
fn secret_of(item: &TlsSecretItem) -> Option<TlsSecretCrt> {
    if item.type_.as_deref() != Some(TLS_TYPE) {
        return None;
    }
    let namespace = item.metadata.namespace.clone()?;
    let name = item.metadata.name.clone()?;
    let crt = item
        .data
        .as_ref()
        .and_then(|d| d.0.as_deref())
        .map(|text| {
            base64::engine::general_purpose::STANDARD
                .decode(text)
                .unwrap_or_else(|_| text.as_bytes().to_vec())
        });
    Some(TlsSecretCrt {
        namespace,
        name,
        crt,
    })
}

/// A failed list as an error that cannot carry Secret data: the server's own `Status` text and
/// transport errors are shown, a failure to decode the body is not.
fn list_error(failure: &CallError, target: &Target) -> QueryError {
    match failure {
        CallError::Kube(kube::Error::SerdeError(_)) => QueryError {
            kind: QueryErrorKind::Other,
            target: target.clone(),
            message: "the server's answer could not be decoded (details withheld: they may quote a Secret)"
                .to_owned(),
        },
        CallError::Kube(_) | CallError::TimedOut => failure.to_query_error(target),
    }
}

/// Lists the TLS Secrets of `scope` page by page and keeps `tls.crt` only.
pub(super) async fn list_tls(
    client: Client,
    target: &Target,
    scope: &ReadScope,
) -> QueryResult<TlsSecrets> {
    let api = api_of::<TlsSecretItem>(&client, scope);
    let params = || {
        ListParams::default()
            .fields(&format!("type={TLS_TYPE}"))
            .limit(PAGE)
    };
    let mut secrets = Vec::new();
    let mut page = params();
    loop {
        let found = match call(api.list(&page)).await {
            Ok(found) => found,
            Err(failure) => return QueryResult::Error(list_error(&failure, target)),
        };
        let next = found.metadata.continue_.clone().filter(|t| !t.is_empty());
        secrets.extend(found.items.iter().filter_map(secret_of));
        match next {
            Some(token) => page = params().continue_token(&token),
            None => break,
        }
    }
    secrets.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
    super::reads::read_scoped(TlsSecrets { secrets }, ResultScope::Complete)
}

/// IR-15 for the context.
pub(super) fn tls_certificates(
    cache: Arc<ClientCache>,
    context: ContextId,
    scope: ReadScope,
) -> BoxFuture<QueryResult<TlsSecrets>> {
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
        match cache.get(&context.0).await {
            Ok(client) => list_tls(client, &target, &scope).await,
            Err(message) => QueryResult::Error(QueryError {
                kind: QueryErrorKind::ConnectionFailed,
                target,
                message,
            }),
        }
    })
}
