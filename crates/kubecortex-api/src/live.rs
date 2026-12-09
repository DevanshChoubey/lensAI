//! The Path tab's live checks (Wave 38): DNS, TCP, TLS and an HTTP GET, run only when the user
//! presses a button, either from this computer (an Ingress host) or through the API server's service
//! proxy. No pod is created. The seam is [`LiveProbe`]: the real one is [`NetProbe`]; tests and
//! renders put a scripted one in its place, so nothing here reaches a network in a test (rule E4).
//!
//! Hygiene: no credentials are sent, redirects are not followed, the body is not read (the status
//! line is the answer), every step has a time limit, and the Offline switch is checked before a
//! name is looked up.

use crate::backend::BoxFuture;
use crate::external::OfflineGate;
use kubecortex_core::{
    LiveCheck, LiveOutcome, LiveRefusal, LiveRow, LiveState, QueryErrorKind, QueryResult,
};
use std::time::{Duration, Instant};

/// How long each step may take.
const STEP_LIMIT: Duration = Duration::from_secs(5);
/// How long the HTTPS request (handshake and status line) may take.
const REQUEST_LIMIT: Duration = Duration::from_secs(10);

/// Runs the checks that leave this computer.
pub trait LiveProbe: Send + Sync {
    /// DNS, TCP, TLS and an HTTP GET of `https://{host}/`.
    fn check_from_computer(&self, host: String) -> BoxFuture<LiveOutcome>;
}

/// The real probe: this computer's own network.
#[derive(Debug, Clone)]
pub struct NetProbe {
    gate: OfflineGate,
}

impl NetProbe {
    /// A probe that checks `gate` before it sends anything.
    #[must_use]
    pub fn new(gate: OfflineGate) -> Self {
        Self { gate }
    }
}

fn millis(since: Instant) -> Option<u64> {
    u64::try_from(since.elapsed().as_millis()).ok()
}

fn row(
    check: LiveCheck,
    state: LiveState,
    detail: impl Into<String>,
    since: Option<Instant>,
) -> LiveRow {
    LiveRow {
        check,
        state,
        detail: detail.into(),
        took_millis: since.and_then(millis),
    }
}

fn not_run(check: LiveCheck, why: &str) -> LiveRow {
    row(check, LiveState::NotRun, format!("Not run: {why}"), None)
}

/// Whether `error`, or something it was caused by, is a TLS error (rustls's own type): then the
/// handshake failed after the connection was made. Walked through the error's `source` chain, not
/// matched on its text.
fn tls_cause(error: &(dyn std::error::Error + 'static)) -> Option<String> {
    let mut at: Option<&(dyn std::error::Error + 'static)> = Some(error);
    while let Some(e) = at {
        if let Some(tls) = e.downcast_ref::<rustls::Error>() {
            return Some(tls.to_string());
        }
        at = e.source();
    }
    None
}

impl LiveProbe for NetProbe {
    fn check_from_computer(&self, host: String) -> BoxFuture<LiveOutcome> {
        let gate = self.gate.clone();
        Box::pin(async move {
            if gate.is_on() {
                return LiveOutcome::Refused(LiveRefusal::Offline);
            }
            let mut rows = Vec::new();
            let started = Instant::now();
            let lookup =
                tokio::time::timeout(STEP_LIMIT, tokio::net::lookup_host((host.as_str(), 443)))
                    .await;
            let addrs: Vec<std::net::SocketAddr> = match lookup {
                Ok(Ok(found)) => found.collect(),
                Ok(Err(e)) => {
                    rows.push(row(
                        LiveCheck::Dns,
                        LiveState::Failed,
                        format!("{host}: the name did not resolve ({e})"),
                        Some(started),
                    ));
                    return finish(rows);
                }
                Err(_) => {
                    rows.push(row(
                        LiveCheck::Dns,
                        LiveState::Failed,
                        format!("{host}: no answer within {} s", STEP_LIMIT.as_secs()),
                        Some(started),
                    ));
                    return finish(rows);
                }
            };
            let Some(first) = addrs.first().copied() else {
                rows.push(row(
                    LiveCheck::Dns,
                    LiveState::Failed,
                    format!("{host}: the name has no address"),
                    Some(started),
                ));
                return finish(rows);
            };
            let shown: Vec<String> = addrs.iter().map(|a| a.ip().to_string()).collect();
            rows.push(row(
                LiveCheck::Dns,
                LiveState::Passed,
                format!("{host} is {}", shown.join(", ")),
                Some(started),
            ));
            let tcp_started = Instant::now();
            match tokio::time::timeout(STEP_LIMIT, tokio::net::TcpStream::connect(first)).await {
                Ok(Ok(_)) => rows.push(row(
                    LiveCheck::Tcp,
                    LiveState::Passed,
                    format!("{first} connected"),
                    Some(tcp_started),
                )),
                Ok(Err(e)) => {
                    rows.push(row(
                        LiveCheck::Tcp,
                        LiveState::Failed,
                        format!("{first}: {e}"),
                        Some(tcp_started),
                    ));
                    return finish(rows);
                }
                Err(_) => {
                    rows.push(row(
                        LiveCheck::Tcp,
                        LiveState::Failed,
                        format!("{first}: no answer within {} s", STEP_LIMIT.as_secs()),
                        Some(tcp_started),
                    ));
                    return finish(rows);
                }
            }
            https_rows(&host, first, &mut rows).await;
            finish(rows)
        })
    }
}

fn finish(mut rows: Vec<LiveRow>) -> LiveOutcome {
    for check in [
        LiveCheck::Dns,
        LiveCheck::Tcp,
        LiveCheck::Tls,
        LiveCheck::Http,
    ] {
        if !rows.iter().any(|r| r.check == check) {
            let why = match rows.last() {
                Some(last) if last.state == LiveState::Failed => "an earlier check failed",
                Some(_) | None => "an earlier check did not say",
            };
            rows.push(not_run(check, why));
        }
    }
    LiveOutcome::Ran { rows }
}

/// TLS and HTTP are one request, so the TLS row is told from the HTTP row by what failed.
async fn https_rows(host: &str, at: std::net::SocketAddr, rows: &mut Vec<LiveRow>) {
    if rustls::crypto::CryptoProvider::get_default().is_none() {
        rows.push(row(
            LiveCheck::Tls,
            LiveState::Unknown,
            "TLS is not initialised in this process",
            None,
        ));
        return;
    }
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(REQUEST_LIMIT)
        .no_proxy()
        .resolve(host, at)
        .user_agent("kubecortex")
        .build();
    let Ok(client) = client else {
        rows.push(row(
            LiveCheck::Tls,
            LiveState::Unknown,
            "the HTTP client could not be built",
            None,
        ));
        return;
    };
    let started = Instant::now();
    match client.get(format!("https://{host}/")).send().await {
        Ok(response) => {
            let took = millis(started);
            rows.push(LiveRow {
                check: LiveCheck::Tls,
                state: LiveState::Passed,
                detail: "Handshake completed and this computer accepted the certificate".to_owned(),
                took_millis: None,
            });
            let status = response.status().as_u16();
            let state = if status < 400 {
                LiveState::Passed
            } else {
                LiveState::Failed
            };
            rows.push(LiveRow {
                check: LiveCheck::Http,
                state,
                detail: format!("GET / answered {}", status_words(status)),
                took_millis: took,
            });
        }
        Err(error) => {
            if let Some(why) = tls_cause(&error) {
                rows.push(row(LiveCheck::Tls, LiveState::Failed, why, Some(started)));
            } else if error.is_timeout() {
                rows.push(row(
                    LiveCheck::Tls,
                    LiveState::Unknown,
                    format!("No answer within {} s, so the handshake and the request cannot be told apart", REQUEST_LIMIT.as_secs()),
                    Some(started),
                ));
            } else {
                rows.push(LiveRow {
                    check: LiveCheck::Tls,
                    state: LiveState::Unknown,
                    detail:
                        "The request failed in a way that does not say whether the handshake did"
                            .to_owned(),
                    took_millis: None,
                });
                rows.push(row(
                    LiveCheck::Http,
                    LiveState::Failed,
                    error.without_url().to_string(),
                    Some(started),
                ));
            }
        }
    }
}

/// An HTTP status as words: `200 OK`.
#[must_use]
pub fn status_words(status: u16) -> String {
    let name = match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        301 => "Moved Permanently",
        302 => "Found",
        304 => "Not Modified",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        429 => "Too Many Requests",
        500 => "Internal Server Error",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "",
    };
    if name.is_empty() {
        status.to_string()
    } else {
        format!("{status} {name}")
    }
}

/// What the API server's service proxy answered for a GET of `/`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyAnswer {
    /// The HTTP status the Service (or its pod) answered: not a Kubernetes `Status` object, which
    /// the backend turns into an error.
    pub status: u16,
    /// How long it took.
    pub took_millis: u64,
}

/// The rows for a proxy check: one HTTP row. A refusal by the API server (a `Status` object the
/// backend turned into an error) is [`LiveRefusal::ProxyForbidden`] only for 403; a 401, a 404 or
/// a 503 `Status` is something else and says so. An answer from behind the proxy, 403 included, is a
/// result, not a refusal.
#[must_use]
pub fn proxy_outcome(answer: &QueryResult<ProxyAnswer>, service: &str, port: &str) -> LiveOutcome {
    match answer {
        QueryResult::Value(found) => {
            let a = &found.value;
            let state = if a.status < 400 {
                LiveState::Passed
            } else {
                LiveState::Failed
            };
            LiveOutcome::Ran {
                rows: vec![LiveRow {
                    check: LiveCheck::Http,
                    state,
                    detail: format!(
                        "GET / through Service {service} port {port} answered {}",
                        status_words(a.status)
                    ),
                    took_millis: Some(a.took_millis),
                }],
            }
        }
        QueryResult::Unsupported { reason } => {
            LiveOutcome::Refused(LiveRefusal::ProxyUnavailable {
                detail: reason.clone(),
            })
        }
        QueryResult::Error(e) => match e.kind {
            QueryErrorKind::Forbidden => LiveOutcome::Refused(LiveRefusal::ProxyForbidden {
                detail: e.message.clone(),
            }),
            QueryErrorKind::NotServed
            | QueryErrorKind::ConnectionFailed
            | QueryErrorKind::AuthExpired
            | QueryErrorKind::BadKubeconfig
            | QueryErrorKind::Conflict
            | QueryErrorKind::Refused
            | QueryErrorKind::Unsupported
            | QueryErrorKind::Other => LiveOutcome::Refused(LiveRefusal::ProxyUnavailable {
                detail: e.message.clone(),
            }),
        },
    }
}

/// A probe that answers a scripted outcome and counts its calls (tests and headless renders: it
/// opens no socket).
#[cfg(feature = "fixtures")]
#[derive(Debug, Clone)]
pub struct ScriptedProbe {
    outcome: LiveOutcome,
    calls: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

#[cfg(feature = "fixtures")]
impl ScriptedProbe {
    /// A probe answering `outcome` to every host.
    #[must_use]
    pub fn new(outcome: LiveOutcome) -> Self {
        Self {
            outcome,
            calls: std::sync::Arc::default(),
        }
    }

    /// The hosts it was asked about, in order.
    #[must_use]
    pub fn calls(&self) -> Vec<String> {
        self.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }
}

#[cfg(feature = "fixtures")]
impl LiveProbe for ScriptedProbe {
    fn check_from_computer(&self, host: String) -> BoxFuture<LiveOutcome> {
        self.calls
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(host);
        let outcome = self.outcome.clone();
        Box::pin(async move { outcome })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::{ContextId, QueryError, Target};

    fn err(kind: QueryErrorKind, message: &str) -> QueryResult<ProxyAnswer> {
        QueryResult::Error(QueryError {
            kind,
            target: Target {
                context: ContextId("c".to_owned()),
                namespace: None,
                kind: "Service proxy".to_owned(),
                name: None,
            },
            message: message.to_owned(),
        })
    }

    #[test]
    fn status_words_name_the_common_codes_and_leave_others_as_numbers() {
        // derived: RFC 9110 reason phrases for 200, 403 and 503; 418 is left as a number.
        assert_eq!(status_words(200), "200 OK");
        assert_eq!(status_words(403), "403 Forbidden");
        assert_eq!(status_words(503), "503 Service Unavailable");
        assert_eq!(status_words(418), "418");
    }

    #[test]
    fn a_403_from_the_api_server_is_a_refusal_with_its_reason() {
        let out = proxy_outcome(
            &err(QueryErrorKind::Forbidden, "services \"x:80\" is forbidden"),
            "x",
            "80",
        );
        assert_eq!(
            out,
            LiveOutcome::Refused(LiveRefusal::ProxyForbidden {
                detail: "services \"x:80\" is forbidden".to_owned()
            })
        );
    }

    #[test]
    fn other_api_server_failures_are_not_called_a_permission_problem() {
        for kind in [
            QueryErrorKind::Other,
            QueryErrorKind::ConnectionFailed,
            QueryErrorKind::AuthExpired,
        ] {
            assert!(matches!(
                proxy_outcome(&err(kind, "no endpoints available"), "x", "80"),
                LiveOutcome::Refused(LiveRefusal::ProxyUnavailable { .. })
            ));
        }
    }

    #[test]
    fn a_403_the_service_itself_answered_is_a_failed_check_not_a_refusal() {
        let answer = QueryResult::Value(kubecortex_core::Snapshot {
            value: ProxyAnswer {
                status: 403,
                took_millis: 12,
            },
            freshness: kubecortex_core::Freshness::Snapshot {
                at: std::time::UNIX_EPOCH,
            },
            scope: kubecortex_core::ResultScope::Complete,
        });
        let LiveOutcome::Ran { rows } = proxy_outcome(&answer, "x", "80") else {
            panic!("the check ran");
        };
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].state, LiveState::Failed);
        assert_eq!(
            rows[0].detail,
            "GET / through Service x port 80 answered 403 Forbidden"
        );
        assert_eq!(rows[0].took_millis, Some(12));
    }

    #[test]
    fn a_tls_error_is_found_in_the_source_chain_and_other_errors_are_not() {
        #[derive(Debug)]
        struct Outer(rustls::Error);
        impl std::fmt::Display for Outer {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("error sending request")
            }
        }
        impl std::error::Error for Outer {
            fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
                Some(&self.0)
            }
        }
        let tls = Outer(rustls::Error::NoCertificatesPresented);
        assert!(tls_cause(&tls).is_some());
        let plain = std::io::Error::other("refused");
        assert_eq!(tls_cause(&plain), None);
    }

    #[test]
    fn offline_stops_the_probe_before_a_name_is_looked_up() {
        let gate = OfflineGate::new();
        gate.set(true);
        let probe = NetProbe::new(gate);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("runtime");
        let out = runtime.block_on(probe.check_from_computer("pay.example.com".to_owned()));
        assert_eq!(out, LiveOutcome::Refused(LiveRefusal::Offline));
    }
}
