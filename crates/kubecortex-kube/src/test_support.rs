//! A fake Kubernetes API server, so a capability can be driven end to end without a
//! cluster: this crate's own tests, and, through the `test-support` feature, the
//! registry's (#728). Test support, not an API.

/// The client [`fake_api`] returns, named for crates that do not depend on kube.
pub use kube::Client;
use serde_json::Value;
use std::sync::{Arc, Mutex};

/// One request the fake API server answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    /// The URI path, e.g. `/api/v1/namespaces/team/secrets`.
    pub path: String,
    /// The query string, empty when there is none.
    pub query: String,
    /// The `Accept` header, which says whether a list asked for metadata only.
    pub accept: String,
    /// The HTTP method, e.g. `PATCH`.
    pub method: String,
    /// The `Content-Type` header, which says what kind of patch a PATCH is.
    pub content_type: String,
    /// The request body as text; empty when there is none.
    pub body: String,
}

/// A client whose API server answers requests with custom status codes and bodies.
pub fn fake_api_raw<F>(respond: F) -> (Client, Arc<Mutex<Vec<Seen>>>)
where
    F: Fn(&Seen) -> (u16, Value) + Send + Sync + 'static,
{
    fake_api_stalling(move |seen| Some(respond(seen)))
}

/// A client whose API server answers every request with `respond(request)` as a 200,
/// and records each request it answered.
pub fn fake_api<F>(respond: F) -> (Client, Arc<Mutex<Vec<Seen>>>)
where
    F: Fn(&Seen) -> Value + Send + Sync + 'static,
{
    fake_api_raw(move |seen| (200, respond(seen)))
}

/// A client whose API server answers `respond(request)`, or, when that is `None`, never answers
/// (a control plane that cannot reach the pod: the request just hangs). Pair it with a paused
/// tokio clock to run out a timeout without waiting for it.
pub fn fake_api_stalling<F>(respond: F) -> (Client, Arc<Mutex<Vec<Seen>>>)
where
    F: Fn(&Seen) -> Option<(u16, Value)> + Send + Sync + 'static,
{
    let respond = Arc::new(respond);
    let requests = Arc::new(Mutex::new(Vec::new()));
    let recorded = requests.clone();
    let service = tower::service_fn(move |request: http::Request<kube::client::Body>| {
        let (respond, recorded) = (respond.clone(), recorded.clone());
        async move {
            let (parts, body) = request.into_parts();
            let header = |name| {
                parts
                    .headers
                    .get(name)
                    .and_then(|value| value.to_str().ok())
                    .unwrap_or("")
                    .to_owned()
            };
            let mut seen = Seen {
                path: parts.uri.path().to_owned(),
                query: parts.uri.query().unwrap_or("").to_owned(),
                accept: header(http::header::ACCEPT),
                method: parts.method.to_string(),
                content_type: header(http::header::CONTENT_TYPE),
                body: String::new(),
            };
            let bytes = http_body_util::BodyExt::collect(body)
                .await
                .map(http_body_util::Collected::to_bytes)
                .unwrap_or_default();
            seen.body = String::from_utf8_lossy(&bytes).into_owned();
            let answer = respond(&seen);
            recorded.lock().unwrap().push(seen);
            let Some((status, body)) = answer else {
                return std::future::pending().await;
            };
            Ok::<_, std::convert::Infallible>(
                http::Response::builder()
                    .status(status)
                    .header("content-type", "application/json")
                    .body(kube::client::Body::from(body.to_string().into_bytes()))
                    .unwrap(),
            )
        }
    });
    (Client::new(service, "default"), requests)
}
