//! Asking Prometheus through the API server's service proxy, and telling its failures apart
//! (Wave 16, rule A1).
//!
//! The proxy is two hops: lensAI to the API server, then the API server to the pod. A response is
//! read by **shape first**: a Prometheus envelope (`{"status": ...}`) is Prometheus's own answer
//! whatever the HTTP code (it answers a query timeout with a 503); a Kubernetes `Status` object is
//! the API server speaking (RBAC, a missing Service, or a dial to the pod that failed); anything
//! else came from whatever sits behind the Service (an auth proxy's plain-text 401 or 403).

use std::time::Duration;

use http::Request;
use http_body_util::{BodyExt, LengthLimitError, Limited};
use serde_json::Value;
use thiserror::Error;

/// The largest response body read: 4 MiB. A larger answer is an error, never a cut-off value.
pub const BODY_LIMIT: usize = 4 * 1024 * 1024;
/// How long one query may take, from sending to the last byte.
pub const QUERY_TIMEOUT: Duration = Duration::from_secs(10);
/// The shortest and longest range a range query asks for, in seconds (5 min, 7 d).
pub const MIN_RANGE_SECONDS: u64 = 5 * 60;
/// The longest range, in seconds.
pub const MAX_RANGE_SECONDS: u64 = 7 * 24 * 3600;
/// The finest step, in seconds.
pub const MIN_STEP_SECONDS: u64 = 15;
/// The most steps a range query asks for.
pub const MAX_POINTS: u64 = 250;
/// The longest piece of a response body quoted in an error, in characters.
const MAX_QUOTED: usize = 300;

/// Why the API server's service proxy did not hand back Prometheus's answer.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ProxyFailure {
    /// RBAC: the caller may not use `services/proxy` (a 403 `Status` from the API server).
    #[error("not allowed to use the service proxy: {message}")]
    Forbidden {
        /// The API server's message.
        message: String,
    },
    /// The API server refused the credentials (a 401 `Status`).
    #[error("the API server refused the credentials: {message}")]
    ApiServerUnauthorized {
        /// The API server's message.
        message: String,
    },
    /// An auth proxy in front of Prometheus refused the caller: a 401 or 403 that is not a
    /// Kubernetes `Status` object.
    #[error("the service's auth proxy refused the request (HTTP {status})")]
    BackendAuthRefused {
        /// 401 or 403.
        status: u16,
    },
    /// The API server could not reach the Prometheus pod (its dial failed): the control plane is
    /// not on the pod network, or a firewall or security group blocks it.
    #[error("the API server could not reach the Prometheus pod: {detail}")]
    ControlPlaneCannotReach {
        /// The API server's message.
        detail: String,
    },
    /// The Service has no ready endpoints.
    #[error("the Prometheus Service has no ready endpoints: {detail}")]
    NoEndpoints {
        /// The API server's message.
        detail: String,
    },
    /// The Service does not exist (a 404 `Status`).
    #[error("the Prometheus Service was not found: {message}")]
    ServiceNotFound {
        /// The API server's message.
        message: String,
    },
    /// Any other answer that is not Prometheus's.
    #[error("unexpected answer through the service proxy (HTTP {status}): {detail}")]
    Unexpected {
        /// The HTTP status.
        status: u16,
        /// The start of the body or the `Status` message, at most 300 characters.
        detail: String,
    },
}

/// A range the limits refuse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum RangeError {
    /// `end` is before `start`.
    #[error("the range ends before it starts")]
    EndBeforeStart,
    /// Shorter than 5 minutes.
    #[error("a range of {seconds} s is shorter than 5 minutes")]
    TooShort {
        /// The range asked for.
        seconds: u64,
    },
    /// Longer than 7 days.
    #[error("a range of {seconds} s is longer than 7 days")]
    TooLong {
        /// The range asked for.
        seconds: u64,
    },
    /// A step under 15 s.
    #[error("a step of {step} s is finer than 15 s")]
    StepTooSmall {
        /// The step asked for.
        step: u64,
    },
    /// More than 250 steps.
    #[error("{points} steps is more than 250")]
    TooManyPoints {
        /// `ceil(range / step)`.
        points: u64,
    },
}

/// Everything that can go wrong asking an in-cluster Prometheus.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PrometheusError {
    /// The request could not be built.
    #[error("could not build the Prometheus request: {0}")]
    Request(String),
    /// No full answer within [`QUERY_TIMEOUT`].
    #[error("the Prometheus query timed out after {seconds} s")]
    Timeout {
        /// The limit.
        seconds: u64,
    },
    /// The API server could not be reached, or the connection broke.
    #[error("could not reach the API server: {0}")]
    Transport(String),
    /// The body is over [`BODY_LIMIT`].
    #[error("the Prometheus answer is larger than {limit} bytes")]
    BodyTooLarge {
        /// The limit.
        limit: usize,
    },
    /// A successful HTTP answer that is not JSON.
    #[error("the answer is not JSON")]
    NotJson,
    /// JSON that is not a Prometheus query response.
    #[error("not a Prometheus query response")]
    NotPrometheus,
    /// The response has no `data.result`.
    #[error("the query response carried no result")]
    NoResult,
    /// Prometheus refused or failed the query (`status: "error"`, any HTTP code).
    #[error("Prometheus refused the query ({error_type}): {error}")]
    Query {
        /// `errorType`, e.g. `bad_data`, `execution`, `timeout`.
        error_type: String,
        /// `error`.
        error: String,
    },
    /// A result type the request did not ask for.
    #[error("unexpected result type `{found}` for {asked}")]
    ResultType {
        /// What came back.
        found: String,
        /// What was asked.
        asked: &'static str,
    },
    /// The service proxy did not hand back Prometheus's answer.
    #[error(transparent)]
    Proxy(#[from] ProxyFailure),
    /// The range is outside the limits.
    #[error(transparent)]
    Range(#[from] RangeError),
    /// Listing Services is forbidden: the cluster may well run a Prometheus; it could not be
    /// looked for. Never reported as "none found".
    #[error("listing Services is forbidden: {0}")]
    ServiceListForbidden(String),
    /// Listing Services failed for another reason. Never reported as "none found".
    #[error("listing Services failed: {0}")]
    ServiceListFailed(String),
}

/// A checked range: `start` and `end` in Unix seconds, `step` in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RangeRequest {
    start: u64,
    end: u64,
    step: u64,
}

impl RangeRequest {
    /// A range inside the limits: 5 minutes to 7 days, a step of at least 15 s, and at most 250
    /// steps (`ceil(range / step) <= 250`, which is `step >= ceil(range / 250)`).
    ///
    /// # Errors
    ///
    /// [`RangeError`] naming the limit broken.
    pub fn new(start: u64, end: u64, step: u64) -> Result<Self, RangeError> {
        let seconds = end.checked_sub(start).ok_or(RangeError::EndBeforeStart)?;
        if seconds < MIN_RANGE_SECONDS {
            return Err(RangeError::TooShort { seconds });
        }
        if seconds > MAX_RANGE_SECONDS {
            return Err(RangeError::TooLong { seconds });
        }
        if step < MIN_STEP_SECONDS {
            return Err(RangeError::StepTooSmall { step });
        }
        let points = seconds.div_ceil(step);
        if points > MAX_POINTS {
            return Err(RangeError::TooManyPoints { points });
        }
        Ok(Self { start, end, step })
    }

    /// Start, Unix seconds.
    pub fn start(&self) -> u64 {
        self.start
    }

    /// End, Unix seconds.
    pub fn end(&self) -> u64 {
        self.end
    }

    /// Step, seconds.
    pub fn step(&self) -> u64 {
        self.step
    }
}

/// Percent-encode one query-string value.
///
/// Everything outside the unreserved set is escaped: notably `+`, which a decoder reads as a
/// space, and the `{}"=~` a selector is made of.
pub fn encode_query(value: &str) -> String {
    let mut out = String::with_capacity(value.len() * 2);
    for byte in value.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(*byte));
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

fn proxy_base(namespace: &str, service: &str, port: i32) -> String {
    format!("/api/v1/namespaces/{namespace}/services/{service}:{port}/proxy/api/v1")
}

/// The API server path that proxies one instant query to a Service.
pub fn instant_query_path(namespace: &str, service: &str, port: i32, query: &str) -> String {
    format!(
        "{}/query?query={}",
        proxy_base(namespace, service, port),
        encode_query(query)
    )
}

/// The API server path that proxies one range query to a Service. The step is sent in seconds
/// ("float number of seconds" in the Prometheus API).
pub fn range_query_path(
    namespace: &str,
    service: &str,
    port: i32,
    query: &str,
    range: &RangeRequest,
) -> String {
    format!(
        "{}/query_range?query={}&start={}&end={}&step={}",
        proxy_base(namespace, service, port),
        encode_query(query),
        range.start,
        range.end,
        range.step
    )
}

/// A label value escaped for a double-quoted PromQL string, as the provider templates do
/// (`lensai-plugin-host` `QueryTemplate::render`): a backslash and a double quote get a
/// backslash. `None` when the value holds a control character, which is refused, not sent.
pub fn escape_label_value(value: &str) -> Option<String> {
    if value.chars().any(char::is_control) {
        return None;
    }
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        if matches!(c, '\\' | '"') {
            out.push('\\');
        }
        out.push(c);
    }
    Some(out)
}

/// `value` with every RE2 metacharacter escaped, as Go's `regexp.QuoteMeta` does, so a regex
/// matcher matches only it. Escape the result with [`escape_label_value`] before quoting it.
pub fn quote_meta(value: &str) -> String {
    let mut quoted = String::with_capacity(value.len());
    for c in value.chars() {
        if "\\.+*?()|[]{}^$".contains(c) {
            quoted.push('\\');
        }
        quoted.push(c);
    }
    quoted
}

fn quoted(text: &str) -> String {
    let mut out: String = text.chars().take(MAX_QUOTED).collect();
    if text.chars().count() > MAX_QUOTED {
        out.push('…');
    }
    out
}

/// What the API server's `Status` object says, as a failure.
fn status_failure(status: u16, object: &Value) -> ProxyFailure {
    let text = |key: &str| object.get(key).and_then(Value::as_str).unwrap_or("");
    let message = text("message").to_owned();
    let reason = text("reason");
    let code = object
        .get("code")
        .and_then(Value::as_u64)
        .and_then(|c| u16::try_from(c).ok())
        .unwrap_or(status);
    // The dial-failure wording is `pending` (see the tests): matched loosely, on the parts a Go
    // dial error carries.
    const DIAL: &[&str] = &[
        "error trying to reach service",
        "dial tcp",
        "i/o timeout",
        "connection refused",
        "no route to host",
    ];
    match (code, reason) {
        (403, _) | (_, "Forbidden") => ProxyFailure::Forbidden { message },
        (401, _) | (_, "Unauthorized") => ProxyFailure::ApiServerUnauthorized { message },
        (404, _) | (_, "NotFound") => ProxyFailure::ServiceNotFound { message },
        _ if message.contains("no endpoints available") => ProxyFailure::NoEndpoints {
            detail: quoted(&message),
        },
        (500..=599, _) if DIAL.iter().any(|d| message.contains(d)) => {
            ProxyFailure::ControlPlaneCannotReach {
                detail: quoted(&message),
            }
        }
        _ => ProxyFailure::Unexpected {
            status: code,
            detail: quoted(&message),
        },
    }
}

/// Read a response from the service proxy: Prometheus's envelope (passed on, to be read by the
/// parser), or the failure it stands for.
///
/// # Errors
///
/// [`PrometheusError::Proxy`] for an answer that is not Prometheus's, [`PrometheusError::NotJson`]
/// for a 2xx that is not JSON.
pub fn classify_response(status: u16, body: &[u8]) -> Result<Value, PrometheusError> {
    let parsed: Option<Value> = serde_json::from_slice(body).ok();
    if let Some(value) = parsed {
        let is_envelope = matches!(
            value.get("status").and_then(Value::as_str),
            Some("success" | "error")
        );
        if is_envelope {
            return Ok(value);
        }
        if value.get("kind").and_then(Value::as_str) == Some("Status") {
            return Err(status_failure(status, &value).into());
        }
        if (200..300).contains(&status) {
            // Valid JSON that is neither: the parser says it is not Prometheus.
            return Ok(value);
        }
    }
    match status {
        200..=299 => Err(PrometheusError::NotJson),
        401 | 403 => Err(ProxyFailure::BackendAuthRefused { status }.into()),
        _ => Err(ProxyFailure::Unexpected {
            status,
            detail: quoted(String::from_utf8_lossy(body).trim()),
        }
        .into()),
    }
}

/// GET `path` from the API server, with the body cap and the timeout, and classify the answer.
pub(super) async fn get_proxied(
    client: &kube::Client,
    path: &str,
) -> Result<Value, PrometheusError> {
    let request = Request::get(path)
        .body(kube::client::Body::empty())
        .map_err(|e| PrometheusError::Request(e.to_string()))?;
    let exchange = async {
        let response = client
            .send(request)
            .await
            .map_err(|e| PrometheusError::Transport(e.to_string()))?;
        let status = response.status().as_u16();
        let body = Limited::new(response.into_body(), BODY_LIMIT)
            .collect()
            .await
            .map_err(|e| {
                if e.downcast_ref::<LengthLimitError>().is_some() {
                    PrometheusError::BodyTooLarge { limit: BODY_LIMIT }
                } else {
                    PrometheusError::Transport(e.to_string())
                }
            })?
            .to_bytes();
        classify_response(status, &body)
    };
    tokio::time::timeout(QUERY_TIMEOUT, exchange)
        .await
        .map_err(|_| PrometheusError::Timeout {
            seconds: QUERY_TIMEOUT.as_secs(),
        })?
}
