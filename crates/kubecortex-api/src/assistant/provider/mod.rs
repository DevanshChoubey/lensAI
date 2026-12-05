//! The assistant's transport: [`HttpProvider`], kubecortex-llm's [`Provider`] over HTTP (Wave 7 B7).
//!
//! The request builders and stream parsers are kubecortex-llm's pure pieces. The transport is ours,
//! because KubeCortex's `HttpProvider` carries its own system prompt, keeps the key in a plain
//! `String` inside a `Debug` type, and reports every failure as one string (see
//! `docs/plans/wave-7.md`, "What KubeCortex does"). Here:
//!
//! - the key is read from the keychain on first use, lives in an [`ApiKey`] (no `Debug`, no
//!   `Clone`, zeroed on drop), goes into a header marked sensitive, and is never in an error, a
//!   log field or the settings file (rule D7);
//! - every failure is a closed [`AssistantError`] written into the turn's error slot before the
//!   `LlmError` (fixed text only, never the URL, the body or the transport's own message) is
//!   returned (rules A1, A3);
//! - nothing here runs by itself: the model is contacted only when a caller calls
//!   `stream_turn` or `list_models`, which the API makes from a user action (rule D6).
//!
//! Build one provider per user action (a send, Load models, Test connection): the key is read
//! once, on the first request, and is dropped with the provider.

mod models;
mod status;
mod stream;
#[cfg(test)]
mod test_server;
#[cfg(test)]
mod tests;

use super::key::ApiKey;
use super::turn::ErrorSlot;
use super::vault::{KeyError, KeyVault};
use async_trait::async_trait;
use kubecortex_core::{AssistantError, Clock, ProviderKind as SettingKind, SystemClock};
use kubecortex_llm::{
    LlmError, ModelInfo, Provider, ProviderConfig as LlmDefaults, ProviderKind, StreamItem,
    ToolDef, Turn,
};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use reqwest::{RequestBuilder, Response, Url};
use std::fmt;
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::OnceCell;

/// The most of an error body that is read; the provider's text is cut far below this later.
const ERROR_BODY_CAP: usize = 16 * 1024;

/// Which provider, where, and which model. Holds no key.
#[derive(Clone)]
pub struct ProviderConfig {
    /// The provider. `Compatible` needs [`ProviderConfig::base_url`].
    pub kind: SettingKind,
    /// The address, with no query, fragment or credentials. `None` takes the provider's default
    /// host, whose provenance is `pending` (not read from the vendor's documentation).
    pub base_url: Option<String>,
    /// The model id.
    pub model: String,
    /// The reply limit sent to providers that need one.
    pub max_tokens: u32,
    /// How long to wait for a connection.
    pub connect_timeout: Duration,
    /// How long to wait for the next piece of an answer (not the length of a whole reply).
    pub read_timeout: Duration,
    /// Whether the system's proxy settings apply. Tests turn it off so loopback stays loopback.
    pub system_proxy: bool,
}

impl ProviderConfig {
    /// A config with the default limits: 10 s to connect, 60 s between pieces of an answer.
    pub fn new(kind: SettingKind, base_url: Option<String>, model: String) -> Self {
        Self {
            kind,
            base_url,
            model,
            max_tokens: 4096,
            connect_timeout: Duration::from_secs(10),
            read_timeout: Duration::from_secs(60),
            system_proxy: true,
        }
    }
}

impl fmt::Debug for ProviderConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The address can carry credentials a user pasted, so only whether one is set is shown.
        f.debug_struct("ProviderConfig")
            .field("kind", &self.kind)
            .field("base_url", &self.base_url.as_ref().map(|_| "<set>"))
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

/// Why a provider could not be built. Carries no address, no key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProviderBuildError {
    /// A compatible endpoint needs an address and none was given.
    #[error("a compatible endpoint needs an address")]
    BaseUrlMissing,
    /// The address cannot be used.
    #[error("the endpoint address cannot be used: {reason}")]
    BaseUrlInvalid {
        /// Why, in a fixed sentence.
        reason: &'static str,
    },
    /// The model id cannot be put in a request address.
    #[error("the model id has characters that cannot be used for this provider")]
    ModelInvalid,
    /// No process-wide TLS crypto provider is installed; the application installs one at start.
    #[error("no TLS crypto provider is installed")]
    NoCryptoProvider,
    /// The HTTP client could not be built.
    #[error("the HTTP client could not be built")]
    Client,
}

/// A [`Provider`] that talks HTTP to one of the four kinds of provider.
pub struct HttpProvider {
    kind: ProviderKind,
    base: String,
    host: String,
    model: String,
    max_tokens: u32,
    /// Whether the address is plain http to a host that is not this machine: a key is never sent
    /// there.
    plain_remote: bool,
    system: String,
    http: reqwest::Client,
    vault: Arc<KeyVault>,
    key: OnceCell<Option<ApiKey>>,
    errors: ErrorSlot,
    clock: Arc<dyn Clock>,
    gemini_round: AtomicU64,
}

impl fmt::Debug for HttpProvider {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpProvider")
            .field("kind", &self.kind)
            .field("host", &self.host)
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

fn to_kind(kind: SettingKind) -> ProviderKind {
    match kind {
        SettingKind::Anthropic => ProviderKind::Anthropic,
        SettingKind::OpenAi => ProviderKind::OpenAi,
        SettingKind::Gemini => ProviderKind::Gemini,
        SettingKind::Compatible => ProviderKind::OpenAiCompatible,
    }
}

/// The parts of a validated address: the base without a trailing slash, the host label, and
/// whether it is plain http to another machine.
fn parse_base(text: &str) -> Result<(String, String, bool), ProviderBuildError> {
    let bad = |reason| ProviderBuildError::BaseUrlInvalid { reason };
    let url = Url::parse(text).map_err(|_| bad("it is not an address"))?;
    let plain = match url.scheme() {
        "https" => false,
        "http" => true,
        _ => return Err(bad("it must start with https:// or http://")),
    };
    if !url.username().is_empty() || url.password().is_some() {
        return Err(bad("it must not contain a user name or password"));
    }
    if url.query().is_some() || url.fragment().is_some() {
        return Err(bad("it must not have a query or fragment"));
    }
    let Some(host) = url.host_str() else {
        return Err(bad("it has no host"));
    };
    let label = url
        .port()
        .map_or_else(|| host.to_owned(), |port| format!("{host}:{port}"));
    let bare = host.trim_start_matches('[').trim_end_matches(']');
    let local = bare == "localhost"
        || bare.ends_with(".localhost")
        || bare
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    Ok((
        url.as_str().trim_end_matches('/').to_owned(),
        label,
        plain && !local,
    ))
}

impl HttpProvider {
    /// Builds a provider. Reads nothing from the keychain and makes no request (rule D6): the key
    /// is read on the first request. `errors` is where a failure's typed reason is left for the
    /// turn (see `ErrorSlot`); `system` is the system prompt the caller owns.
    ///
    /// # Errors
    ///
    /// [`ProviderBuildError`] when the address or model cannot be used, no TLS crypto provider is
    /// installed, or the client cannot be built.
    pub fn new(
        config: &ProviderConfig,
        vault: Arc<KeyVault>,
        errors: ErrorSlot,
        system: String,
    ) -> Result<Self, ProviderBuildError> {
        let kind = to_kind(config.kind);
        let address = match (&config.base_url, kind) {
            (Some(url), _) => url.clone(),
            (None, ProviderKind::OpenAiCompatible) => {
                return Err(ProviderBuildError::BaseUrlMissing);
            }
            (None, ProviderKind::Anthropic | ProviderKind::OpenAi | ProviderKind::Gemini) => {
                LlmDefaults::default_base_url(kind).to_owned()
            }
        };
        let (base, host, plain_remote) = parse_base(&address)?;
        // A Gemini model id is a path segment of the request address.
        let path_safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_');
        if kind == ProviderKind::Gemini && !config.model.chars().all(path_safe) {
            return Err(ProviderBuildError::ModelInvalid);
        }
        // reqwest panics on a missing provider when it builds its TLS settings.
        if rustls::crypto::CryptoProvider::get_default().is_none() {
            return Err(ProviderBuildError::NoCryptoProvider);
        }
        let mut builder = reqwest::Client::builder()
            // The key header is not stripped on a cross-host redirect, so none is followed.
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(config.connect_timeout)
            .read_timeout(config.read_timeout)
            .user_agent("kubecortex");
        if !config.system_proxy {
            builder = builder.no_proxy();
        }
        let http = builder.build().map_err(|_| ProviderBuildError::Client)?;
        Ok(Self {
            kind,
            base,
            host,
            model: config.model.clone(),
            max_tokens: config.max_tokens,
            plain_remote,
            system,
            http,
            vault,
            key: OnceCell::new(),
            errors,
            clock: Arc::new(SystemClock),
            gemini_round: AtomicU64::new(0),
        })
    }

    /// Replaces the clock used to read a `Retry-After` date.
    #[must_use]
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> Self {
        self.clock = clock;
        self
    }

    /// The host (and port, when not the default) requests go to.
    pub fn host(&self) -> &str {
        &self.host
    }

    /// Writes the typed reason where the turn reads it, and returns the error the trait wants,
    /// with fixed text only.
    fn fail(&self, typed: AssistantError) -> LlmError {
        let text = typed.to_string();
        *self.errors.lock().unwrap_or_else(PoisonError::into_inner) = Some(typed);
        LlmError::Api(text)
    }

    /// The saved key, read once on the blocking pool. `None` is a provider that needs none (a
    /// compatible endpoint with no key saved).
    async fn key(&self) -> Result<Option<&ApiKey>, AssistantError> {
        let loaded = self
            .key
            .get_or_try_init(|| async {
                let vault = Arc::clone(&self.vault);
                match tokio::task::spawn_blocking(move || vault.load()).await {
                    Ok(Ok(key)) => Ok(key),
                    Ok(Err(KeyError::Unavailable { reason } | KeyError::Failed { reason })) => {
                        Err(AssistantError::provider_failed(
                            None,
                            &format!("the system keychain could not be read: {reason}"),
                        ))
                    }
                    Err(_) => Err(AssistantError::provider_failed(
                        None,
                        "the system keychain could not be read",
                    )),
                }
            })
            .await?;
        match (loaded.as_ref(), self.kind) {
            (None, ProviderKind::OpenAiCompatible) => Ok(None),
            (None, ProviderKind::Anthropic | ProviderKind::OpenAi | ProviderKind::Gemini) => {
                Err(AssistantError::NoProvider)
            }
            (Some(key), _) => Ok(Some(key)),
        }
    }

    /// The headers for a request: the provider's protocol headers and, with a key, its auth
    /// header, marked sensitive so no logger prints it.
    fn headers(&self, key: Option<&ApiKey>) -> Result<HeaderMap, AssistantError> {
        let mut map = HeaderMap::new();
        let Some(key) = key else {
            return Ok(map);
        };
        if self.plain_remote {
            return Err(AssistantError::provider_failed(
                None,
                "the key is not sent over plain http to another machine; use an https address",
            ));
        }
        let unusable = || {
            AssistantError::provider_failed(
                None,
                "the saved key has characters that cannot be sent in a header",
            )
        };
        for (name, value) in kubecortex_llm::HttpProvider::auth_headers(self.kind, key.expose()) {
            let name = HeaderName::from_bytes(name.as_bytes()).map_err(|_| unusable())?;
            let made = HeaderValue::from_str(&value);
            let mut bytes = value.into_bytes();
            kubecortex_core::zero_in_place(&mut bytes);
            let mut value = made.map_err(|_| unusable())?;
            value.set_sensitive(true);
            map.insert(name, value);
        }
        Ok(map)
    }

    /// Adds the headers to `request` and sends it. A failure to connect or an answer that does
    /// not come is [`AssistantError::Unreachable`]; any non-success status goes through the
    /// status mapping.
    async fn send(
        &self,
        request: RequestBuilder,
        key: Option<&ApiKey>,
    ) -> Result<Response, AssistantError> {
        let request = request.headers(self.headers(key)?);
        let started = Instant::now();
        let response = match request.send().await {
            Ok(response) => response,
            // The error's own text can carry the address, so only its kind is used.
            Err(e) if e.is_connect() || e.is_timeout() => {
                tracing::debug!(host = %self.host, "provider unreachable");
                return Err(AssistantError::Unreachable {
                    host: self.host.clone(),
                    after: started.elapsed(),
                });
            }
            Err(_) => {
                return Err(AssistantError::provider_failed(
                    None,
                    "the request could not be sent",
                ));
            }
        };
        if response.status().is_success() {
            return Ok(response);
        }
        Err(self.http_error(response, key).await)
    }

    async fn http_error(&self, mut response: Response, key: Option<&ApiKey>) -> AssistantError {
        let status = response.status().as_u16();
        let retry_after = response
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);
        let mut body = Vec::new();
        while body.len() < ERROR_BODY_CAP {
            match response.chunk().await {
                Ok(Some(chunk)) => body.extend_from_slice(&chunk),
                Ok(None) | Err(_) => break,
            }
        }
        let text = String::from_utf8_lossy(&body);
        let mut message = status::message_of(&text);
        if let Some(key) = key {
            message = key.redact(&message);
        }
        tracing::debug!(host = %self.host, status, "provider answered with an error");
        status::classify(status, retry_after.as_deref(), self.clock.now(), &message)
    }
}

#[async_trait]
impl Provider for HttpProvider {
    async fn stream_turn(
        &self,
        turns: &[Turn],
        tools: &[ToolDef],
        on_item: &mut (dyn FnMut(StreamItem) + Send),
    ) -> Result<(), LlmError> {
        self.errors
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        self.run_turn(turns, tools, on_item)
            .await
            .map_err(|typed| self.fail(typed))
    }

    async fn list_models(&self) -> Result<Vec<ModelInfo>, LlmError> {
        self.errors
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        self.models().await.map_err(|typed| self.fail(typed))
    }
}

impl HttpProvider {
    /// One call to the models endpoint, with no body.
    async fn models(&self) -> Result<Vec<ModelInfo>, AssistantError> {
        let key = self.key().await?;
        let url = models::models_url(self.kind, &self.base);
        let response = self.send(self.http.get(url), key).await?;
        let body: serde_json::Value = response.json().await.map_err(|_| {
            AssistantError::provider_failed(None, "the models list could not be read as JSON")
        })?;
        models::parse_models(self.kind, &body)
            .map_err(|reason| AssistantError::provider_failed(None, reason))
    }
}
