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
            .field(
                "has_crt",
                &self.data.as_ref().is_some_and(|d| d.0.is_some()),
            )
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
    let crt = item.data.as_ref().and_then(|d| d.0.as_deref()).map(|text| {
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

#[cfg(test)]
mod tests {
    //! Provenance: `derived`. Field selectors: the Kubernetes page "Field selectors" (read
    //! 2026-12-10) lists `type` as a supported field of Secret. `data` values are base64 strings
    //! (Secret v1 reference, `data` map of bytes). The Secret lists are hand-written JSON whose
    //! `tls.key` and Opaque values are sentinels that must not appear anywhere in the answer.
    use super::*;
    use kubecortex_kube::k8s_openapi::serde_json::json;
    use kubecortex_kube::test_support::{fake_api, fake_api_raw};

    const KEY_SENTINEL: &str = "SENTINEL-TLS-KEY-VALUE";
    const OPAQUE_SENTINEL: &str = "SENTINEL-OPAQUE-VALUE";

    fn target() -> Target {
        Target {
            context: ContextId("staging-eu".to_owned()),
            namespace: None,
            kind: "Secret".to_owned(),
            name: None,
        }
    }

    fn b64(text: &str) -> String {
        base64::engine::general_purpose::STANDARD.encode(text)
    }

    fn list() -> serde_json::Value {
        json!({"apiVersion": "v1", "kind": "SecretList", "metadata": {}, "items": [
            {"metadata": {"namespace": "shop", "name": "b-tls"}, "type": "kubernetes.io/tls",
             "data": {"tls.key": b64(KEY_SENTINEL), "tls.crt": b64("CERT-B")}},
            {"metadata": {"namespace": "shop", "name": "a-tls"}, "type": "kubernetes.io/tls",
             "data": {"tls.crt": b64("CERT-A"), "tls.key": b64(KEY_SENTINEL), "ca.crt": b64("CA")}},
            {"metadata": {"namespace": "shop", "name": "no-crt-tls"}, "type": "kubernetes.io/tls",
             "data": {"tls.key": b64(KEY_SENTINEL)}},
            {"metadata": {"namespace": "shop", "name": "db"}, "type": "Opaque",
             "data": {"password": b64(OPAQUE_SENTINEL)}}
        ]})
    }

    #[tokio::test]
    async fn only_tls_crt_is_kept_and_tls_key_never_reaches_the_value() {
        let (client, seen) = fake_api(|_| list());
        let result = list_tls(client, &target(), &ReadScope::One("shop".to_owned())).await;
        let QueryResult::Value(snap) = &result else {
            panic!("{result:?}");
        };
        let got: Vec<(&str, Option<&[u8]>)> = snap
            .value
            .secrets
            .iter()
            .map(|s| (s.name.as_str(), s.crt.as_deref()))
            .collect();
        // Sorted by name; the Opaque Secret is dropped; a TLS Secret without tls.crt has None.
        assert_eq!(
            got,
            [
                ("a-tls", Some(&b"CERT-A"[..])),
                ("b-tls", Some(&b"CERT-B"[..])),
                ("no-crt-tls", None)
            ]
        );
        let shown = format!("{result:?}");
        assert!(!shown.contains(KEY_SENTINEL) && !shown.contains(&b64(KEY_SENTINEL)));
        assert!(!shown.contains(OPAQUE_SENTINEL) && !shown.contains(&b64(OPAQUE_SENTINEL)));
        let requests = seen.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].path, "/api/v1/namespaces/shop/secrets");
        assert!(
            requests[0]
                .query
                .contains("fieldSelector=type%3Dkubernetes.io%2Ftls"),
            "{}",
            requests[0].query
        );
    }

    #[tokio::test]
    async fn the_decoded_item_has_no_place_for_a_key_and_its_debug_shows_no_value() {
        let items: SecretItems = serde_json::from_value(list()).unwrap();
        assert_eq!(items.items.len(), 4);
        let text = format!("{items:?}");
        assert!(
            !text.contains(KEY_SENTINEL) && !text.contains(&b64(KEY_SENTINEL)),
            "{text}"
        );
    }

    #[derive(serde::Deserialize, Debug)]
    struct SecretItems {
        items: Vec<TlsSecretItem>,
    }

    #[tokio::test]
    async fn a_refused_list_is_a_forbidden_error_not_an_empty_list() {
        let (client, _seen) = fake_api_raw(|_| {
            (
                403,
                json!({"kind": "Status", "apiVersion": "v1", "status": "Failure", "reason": "Forbidden",
                       "code": 403, "message": "secrets is forbidden: User \"u\" cannot list resource \"secrets\""}),
            )
        });
        let result = list_tls(client, &target(), &ReadScope::All).await;
        let QueryResult::Error(e) = result else {
            panic!("{result:?}");
        };
        assert_eq!(e.kind, QueryErrorKind::Forbidden);
    }

    #[tokio::test]
    async fn a_body_that_does_not_decode_is_reported_without_its_text() {
        let (client, _seen) = fake_api(|_| {
            json!({"apiVersion": "v1", "kind": "SecretList", "metadata": {},
                   "items": [{"metadata": {"name": SENTINEL_IN_ERROR}, "data": 7}]})
        });
        let result = list_tls(client, &target(), &ReadScope::All).await;
        let QueryResult::Error(e) = result else {
            panic!("{result:?}");
        };
        assert!(!e.message.contains(SENTINEL_IN_ERROR), "{}", e.message);
        assert!(e.message.contains("withheld"));
    }

    const SENTINEL_IN_ERROR: &str = "SENTINEL-IN-BODY";
}
