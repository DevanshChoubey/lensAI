//! The one place an External URL is asked (Wave 36): a GET with the user's authentication, the
//! 10 s query limit, the 4 MiB body cap and no redirects (the credentials go to the typed address
//! and nowhere else). The Offline switch is checked here, before anything is built or sent.

use super::OfflineGate;
use super::secret::Secret;
use super::secrets::Credentials;
use super::sigv4::sign_get;
use kubecortex_core::{Clock, ExternalFailure};
use kubecortex_kube::prometheus::{
    BODY_LIMIT, PrometheusError, ProxyFailure, QUERY_TIMEOUT, classify_response,
};
use reqwest::header::{AUTHORIZATION, HeaderValue};
use std::sync::Arc;

/// The service name Amazon Managed Service for Prometheus signs for.
pub(crate) const AMP_SERVICE: &str = "aps";

/// Sends requests to External URLs.
#[derive(Clone)]
pub(crate) struct Sender {
    http: Result<reqwest::Client, String>,
    gate: OfflineGate,
    clock: Arc<dyn Clock>,
}

impl std::fmt::Debug for Sender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sender").finish_non_exhaustive()
    }
}

impl Sender {
    /// A sender. `system_proxy` follows the environment's proxy settings (the app); tests turn it
    /// off. A missing TLS provider is kept as the reason every request then fails with.
    pub(crate) fn new(gate: OfflineGate, clock: Arc<dyn Clock>, system_proxy: bool) -> Self {
        // reqwest panics on a missing provider when it builds its TLS settings.
        let http = if rustls::crypto::CryptoProvider::get_default().is_none() {
            Err("TLS is not initialised in this process".to_owned())
        } else {
            let mut builder = reqwest::Client::builder()
                // The credentials must not follow a redirect to another address.
                .redirect(reqwest::redirect::Policy::none())
                .timeout(QUERY_TIMEOUT)
                .user_agent("kubecortex");
            if !system_proxy {
                builder = builder.no_proxy();
            }
            builder
                .build()
                .map_err(|_| "the HTTP client could not be built".to_owned())
        };
        Self { http, gate, clock }
    }

    /// GET `base` + `suffix` (a path as Prometheus serves it) with `credentials`; the parsed
    /// JSON body. `path` names what was asked in a failure.
    ///
    /// # Errors
    ///
    /// [`ExternalFailure`]: `Offline` before anything is sent; `CredentialsUnavailable` when the
    /// request cannot be signed; `Refused` for a 401 or 403; `CannotConnect` for no answer;
    /// `NotPrometheus` for an answer that is not Prometheus's.
    pub(crate) async fn get(
        &self,
        base: &str,
        suffix: &str,
        credentials: &Credentials,
    ) -> Result<serde_json::Value, ExternalFailure> {
        if self.gate.is_on() {
            return Err(ExternalFailure::Offline);
        }
        let url = reqwest::Url::parse(&format!("{}{suffix}", base.trim_end_matches('/'))).map_err(
            |_| ExternalFailure::CannotConnect {
                detail: "the address is not a URL".to_owned(),
            },
        )?;
        let http = self
            .http
            .as_ref()
            .map_err(|reason| ExternalFailure::CannotConnect {
                detail: reason.clone(),
            })?;
        let mut request = http.get(url.clone());
        request = self.authorise(request, &url, credentials)?;
        let scrub = |text: String| scrub(text, credentials);
        let mut response =
            request
                .send()
                .await
                .map_err(|error| ExternalFailure::CannotConnect {
                    detail: scrub(describe(&error)),
                })?;
        let status = response.status().as_u16();
        let mut body: Vec<u8> = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    if body.len().saturating_add(chunk.len()) > BODY_LIMIT {
                        return Err(ExternalFailure::NotPrometheus {
                            path: suffix.to_owned(),
                            detail: format!("the answer is larger than {BODY_LIMIT} bytes"),
                        });
                    }
                    body.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(error) => {
                    return Err(ExternalFailure::CannotConnect {
                        detail: scrub(describe(&error)),
                    });
                }
            }
        }
        // The status decides a refusal before the body is looked at: a gateway may answer 401 in
        // Prometheus's own error envelope, which `classify_response` would take as an answer.
        if status == 401 || status == 403 {
            return Err(ExternalFailure::Refused { status });
        }
        match classify_response(status, &body) {
            Ok(value) => Ok(value),
            Err(PrometheusError::Proxy(ProxyFailure::BackendAuthRefused { status })) => {
                Err(ExternalFailure::Refused { status })
            }
            Err(PrometheusError::Proxy(ProxyFailure::Unexpected { status, detail })) => {
                Err(ExternalFailure::NotPrometheus {
                    path: suffix.to_owned(),
                    detail: scrub(format!("answered HTTP {status}: {detail}")),
                })
            }
            Err(other) => Err(ExternalFailure::NotPrometheus {
                path: suffix.to_owned(),
                detail: scrub(other.to_string()),
            }),
        }
    }

    fn authorise(
        &self,
        request: reqwest::RequestBuilder,
        url: &reqwest::Url,
        credentials: &Credentials,
    ) -> Result<reqwest::RequestBuilder, ExternalFailure> {
        match credentials {
            Credentials::None => Ok(request),
            Credentials::Bearer(token) => {
                let mut value = HeaderValue::from_str(&format!("Bearer {}", token.expose()))
                    .map_err(|_| {
                        unusable("the bearer token has a character a header cannot hold")
                    })?;
                value.set_sensitive(true);
                Ok(request.header(AUTHORIZATION, value))
            }
            Credentials::Basic { user, password } => {
                Ok(request.basic_auth(user, Some(password.expose())))
            }
            Credentials::SigV4 { region, keys } => {
                let now = self
                    .clock
                    .now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .ok()
                    .and_then(|d| i64::try_from(d.as_secs()).ok())
                    .ok_or_else(|| unusable("the clock is before 1970"))?;
                let signed = sign_get(url, now, region, AMP_SERVICE, keys)
                    .map_err(|error| unusable(&error.to_string()))?;
                let mut authorization = HeaderValue::from_str(signed.authorization.expose())
                    .map_err(|_| unusable("the signature could not be put in a header"))?;
                authorization.set_sensitive(true);
                let mut request = request
                    .header("x-amz-date", signed.amz_date)
                    .header(AUTHORIZATION, authorization);
                if let Some(token) = signed.security_token {
                    let mut value = HeaderValue::from_str(token.expose()).map_err(|_| {
                        unusable("the session token has a character a header cannot hold")
                    })?;
                    value.set_sensitive(true);
                    request = request.header("x-amz-security-token", value);
                }
                Ok(request)
            }
        }
    }
}

fn unusable(detail: &str) -> ExternalFailure {
    ExternalFailure::CredentialsUnavailable {
        detail: detail.to_owned(),
    }
}

/// A transport error in words. The error's own text names the URL, which may be long but holds no
/// credential (the address cannot carry one); the chain is joined for the cause.
fn describe(error: &reqwest::Error) -> String {
    if error.is_timeout() {
        return format!("timed out after {} s", QUERY_TIMEOUT.as_secs());
    }
    let mut text = if error.is_connect() {
        "connection failed".to_owned()
    } else {
        "the request failed".to_owned()
    };
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

/// `text` with every secret of `credentials` replaced, in case a server echoes one back.
fn scrub(mut text: String, credentials: &Credentials) -> String {
    let secrets: Vec<&Secret> = match credentials {
        Credentials::None => Vec::new(),
        Credentials::Bearer(token) => vec![token],
        Credentials::Basic { password, .. } => vec![password],
        Credentials::SigV4 { keys, .. } => {
            let mut all = vec![&keys.secret_access_key];
            all.extend(keys.session_token.as_ref());
            all
        }
    };
    for secret in secrets {
        if !secret.expose().is_empty() {
            text = text.replace(secret.expose(), "<redacted>");
        }
    }
    text
}

#[cfg(test)]
mod tests;
