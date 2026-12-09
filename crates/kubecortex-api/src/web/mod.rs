//! The two explicit-action network paths of Wave 36, both started by a user action in Settings
//! (rule D6): the release feed ([`updates`]) and a Git host's token check ([`git_host`]). One GET
//! helper serves both: no redirects (the token goes to the typed host and nowhere else), the 10 s
//! limit, the 4 MiB body cap, and the Offline gate checked before anything is built or sent.
//! Tests use a loopback server only (rule E4).

pub(crate) mod git_host;
pub(crate) mod updates;

use crate::backend::BoxFuture;
use crate::external::OfflineGate;
use crate::external::secret::Secret;
use kubecortex_kube::prometheus::{BODY_LIMIT, QUERY_TIMEOUT};
use reqwest::header::{ACCEPT, AUTHORIZATION, HeaderValue};

/// What a host answered.
#[derive(Debug, Clone, PartialEq)]
pub struct WebAnswer {
    /// The HTTP status.
    pub status: u16,
    /// The body as JSON, when it was JSON.
    pub body: Option<serde_json::Value>,
}

/// Why nothing was answered.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WebError {
    /// The Offline switch is on, so nothing was sent.
    #[error("Offline is on, so nothing was sent")]
    Offline,
    /// The host could not be reached or did not answer in time.
    #[error("{detail}")]
    CannotConnect {
        /// What went wrong, without any credential.
        detail: String,
    },
    /// The answer was larger than the limit.
    #[error("the answer is larger than {limit} bytes")]
    TooLarge {
        /// The limit.
        limit: usize,
    },
    /// The credential has a character an HTTP header cannot hold.
    #[error("the token has a character that cannot be sent")]
    BadCredential,
}

/// One GET that answers JSON. The real one is [`HttpClient`]; a headless render or an app test
/// puts a fake in its place with `Api::with_web`.
pub trait WebClient: Send + Sync {
    /// GET `url`, with `bearer` as `Authorization: Bearer ...` when given.
    fn get_json(
        &self,
        url: String,
        bearer: Option<Secret>,
    ) -> BoxFuture<Result<WebAnswer, WebError>>;
}

/// The HTTP client of the app. The `reqwest` client is built per request, so it is made after
/// the app installed its TLS provider, however early this struct was made.
#[derive(Debug, Clone)]
pub struct HttpClient {
    gate: OfflineGate,
    system_proxy: bool,
}

impl HttpClient {
    /// A client. `system_proxy` follows the environment's proxy settings (the app); tests turn it
    /// off.
    #[must_use]
    pub fn new(gate: OfflineGate, system_proxy: bool) -> Self {
        Self { gate, system_proxy }
    }

    fn build(&self) -> Result<reqwest::Client, String> {
        // reqwest panics on a missing provider when it builds its TLS settings.
        if rustls::crypto::CryptoProvider::get_default().is_none() {
            return Err("TLS is not initialised in this process".to_owned());
        }
        let mut builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(QUERY_TIMEOUT)
            .user_agent("kubecortex");
        if !self.system_proxy {
            builder = builder.no_proxy();
        }
        builder
            .build()
            .map_err(|_| "the HTTP client could not be built".to_owned())
    }
}

impl WebClient for HttpClient {
    fn get_json(
        &self,
        url: String,
        bearer: Option<Secret>,
    ) -> BoxFuture<Result<WebAnswer, WebError>> {
        let this = self.clone();
        Box::pin(async move {
            if this.gate.is_on() {
                return Err(WebError::Offline);
            }
            let http = this
                .build()
                .map_err(|detail| WebError::CannotConnect { detail })?;
            let mut request = http.get(&url).header(
                ACCEPT,
                HeaderValue::from_static("application/vnd.github+json"),
            );
            if let Some(token) = &bearer {
                let mut value = HeaderValue::from_str(&format!("Bearer {}", token.expose()))
                    .map_err(|_| WebError::BadCredential)?;
                value.set_sensitive(true);
                request = request.header(AUTHORIZATION, value);
            }
            let scrub = |text: String| match &bearer {
                Some(token) if !token.expose().is_empty() => {
                    text.replace(token.expose(), "<redacted>")
                }
                Some(_) | None => text,
            };
            let mut response = request
                .send()
                .await
                .map_err(|error| WebError::CannotConnect {
                    detail: scrub(describe(&error)),
                })?;
            let status = response.status().as_u16();
            let mut body: Vec<u8> = Vec::new();
            loop {
                match response.chunk().await {
                    Ok(Some(chunk)) => {
                        if body.len().saturating_add(chunk.len()) > BODY_LIMIT {
                            return Err(WebError::TooLarge { limit: BODY_LIMIT });
                        }
                        body.extend_from_slice(&chunk);
                    }
                    Ok(None) => break,
                    Err(error) => {
                        return Err(WebError::CannotConnect {
                            detail: scrub(describe(&error)),
                        });
                    }
                }
            }
            Ok(WebAnswer {
                status,
                body: serde_json::from_slice(&body).ok(),
            })
        })
    }
}

/// A transport error in words, without the address (which may be long) or any credential.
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

#[cfg(test)]
mod tests;
