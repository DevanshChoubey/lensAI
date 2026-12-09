//! One GET of `/` through the API server's service proxy (Wave 38, the Path tab's live check). The
//! proxy path is `/api/v1/namespaces/{ns}/services/{name}:{port}/proxy/`, which the API server
//! forwards from inside the cluster, so no pod is created. The reply is told apart by who spoke:
//! a Kubernetes `Status` object is the API server (a refusal or a routing error); anything else is
//! what the Service answered, whatever its status.

use crate::prometheus::QUERY_TIMEOUT;
use http::Request;
use http_body_util::{BodyExt, Limited};

/// The most of a body that is read: enough for a `Status` object, never the page itself.
const PEEK_LIMIT: usize = 64 * 1024;

/// Who answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProxyReply {
    /// The Service (or its pod) answered with this HTTP status.
    Answer {
        /// The status code.
        status: u16,
    },
    /// The API server answered with a `Status` object.
    ApiStatus {
        /// The `Status`'s code.
        code: u16,
        /// Its message, as the server wrote it.
        message: String,
    },
}

/// Why no reply came.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProxyError {
    /// A name or port that cannot be put in the proxy path.
    #[error("{0} cannot be put in a proxy path")]
    BadName(String),
    /// The request could not be sent or the answer not read.
    #[error("{0}")]
    Transport(String),
    /// No answer within the query limit.
    #[error("no answer within {seconds} s")]
    Timeout {
        /// The limit.
        seconds: u64,
    },
}

fn path_safe(text: &str) -> bool {
    !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
}

/// The proxy path for `namespace`, `service` and `port` (a number or a port name).
///
/// # Errors
///
/// [`ProxyError::BadName`] when a part has a character a path segment cannot hold.
pub fn proxy_path(namespace: &str, service: &str, port: &str) -> Result<String, ProxyError> {
    for part in [namespace, service, port] {
        if !path_safe(part) {
            return Err(ProxyError::BadName(part.to_owned()));
        }
    }
    Ok(format!(
        "/api/v1/namespaces/{namespace}/services/{service}:{port}/proxy/"
    ))
}

/// Reads who spoke from a status and the first bytes of a body.
#[must_use]
pub fn classify(status: u16, body: &[u8]) -> ProxyReply {
    let parsed: Option<serde_json::Value> = serde_json::from_slice(body).ok();
    let text = |value: &serde_json::Value, key: &str| {
        value
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned)
    };
    if let Some(value) = parsed {
        let is_status = text(&value, "kind").as_deref() == Some("Status")
            && text(&value, "apiVersion").as_deref() == Some("v1");
        if is_status {
            let code = value
                .get("code")
                .and_then(serde_json::Value::as_u64)
                .and_then(|c| u16::try_from(c).ok())
                .unwrap_or(status);
            let message = text(&value, "message")
                .unwrap_or_else(|| "the API server gave no message".to_owned())
                .chars()
                .take(400)
                .collect();
            return ProxyReply::ApiStatus { code, message };
        }
    }
    ProxyReply::Answer { status }
}

/// GET `/` of `service:port` in `namespace` through the API server's proxy, with the user's own
/// credentials and the query time limit.
///
/// # Errors
///
/// [`ProxyError`] when the request cannot be built, sent or answered in time.
pub async fn get_root(
    client: &kube::Client,
    namespace: &str,
    service: &str,
    port: &str,
) -> Result<ProxyReply, ProxyError> {
    let path = proxy_path(namespace, service, port)?;
    let request = Request::get(path)
        .body(kube::client::Body::empty())
        .map_err(|e| ProxyError::Transport(e.to_string()))?;
    let exchange = async {
        let response = client
            .send(request)
            .await
            .map_err(|e| ProxyError::Transport(e.to_string()))?;
        let status = response.status().as_u16();
        let body = Limited::new(response.into_body(), PEEK_LIMIT)
            .collect()
            .await;
        // A body over the limit is not a `Status` object (those are small): the status stands.
        Ok(match body {
            Ok(b) => classify(status, &b.to_bytes()),
            Err(_) => ProxyReply::Answer { status },
        })
    };
    tokio::time::timeout(QUERY_TIMEOUT, exchange)
        .await
        .map_err(|_| ProxyError::Timeout {
            seconds: QUERY_TIMEOUT.as_secs(),
        })?
}

#[cfg(test)]
mod tests {
    use super::*;

    // derived K3 (docs/plans/wave-38.md): the API server's refusal is a `Status` object with
    // `kind: Status`, `apiVersion: v1`, `code: 403`; the proxy path format is documented in the
    // Kubernetes API access docs ("Accessing services: .../services/[https:]name[:port]/proxy").
    #[test]
    fn a_status_object_is_the_api_server_speaking() {
        let body = br#"{"kind":"Status","apiVersion":"v1","status":"Failure","message":"services \"x:80\" is forbidden: User \"u\" cannot get resource","reason":"Forbidden","code":403}"#;
        assert_eq!(
            classify(403, body),
            ProxyReply::ApiStatus {
                code: 403,
                message: "services \"x:80\" is forbidden: User \"u\" cannot get resource"
                    .to_owned()
            }
        );
    }

    #[test]
    fn a_403_that_is_not_a_status_object_is_the_services_own_answer() {
        assert_eq!(
            classify(403, b"<html>forbidden</html>"),
            ProxyReply::Answer { status: 403 }
        );
        // A backend's own JSON that merely has kind "Status" but another apiVersion is not the API
        // server's.
        assert_eq!(
            classify(403, br#"{"kind":"Status","apiVersion":"x/v1"}"#),
            ProxyReply::Answer { status: 403 }
        );
        assert_eq!(classify(200, b""), ProxyReply::Answer { status: 200 });
    }

    #[test]
    fn the_path_is_built_and_refuses_odd_names() {
        assert_eq!(
            proxy_path("payments", "gateway", "http").as_deref(),
            Ok("/api/v1/namespaces/payments/services/gateway:http/proxy/")
        );
        assert_eq!(
            proxy_path("payments", "gate/way", "80"),
            Err(ProxyError::BadName("gate/way".to_owned()))
        );
    }
}
