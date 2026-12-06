//! Provider tests against a loopback server started inside each test. Provenance, in general:
//! the status meanings are `derived` from RFC 9110 and RFC 6585 (see `status.rs`); the stream and
//! models bodies under `testdata/provider/` are hand-written from the shapes KubeCortex's parsers
//! read, so the vendors' real bodies are `pending`; the request properties (one call, no body,
//! which headers) are `derived` from the Wave 7 plan, rule D6 and rule D7.

use super::test_server::{Reply, Server, cut_short, http, sse};
use super::*;
use crate::assistant::KeyVault;
use kubecortex_core::ProviderKind as Kind;
use kubecortex_llm::StopReason;
use std::sync::Mutex;

const KEY: &str = "sk-test-CANARY-7731";
const ANTHROPIC_OK: &str = include_str!("../../../testdata/provider/anthropic_stream_ok.sse");
const ANTHROPIC_CUT: &str =
    include_str!("../../../testdata/provider/anthropic_stream_truncated.sse");
const OPENAI_OK: &str = include_str!("../../../testdata/provider/openai_stream_ok.sse");
const OPENAI_ERR_ITEM: &str =
    include_str!("../../../testdata/provider/openai_stream_error_item.sse");
const GEMINI_OK: &str = include_str!("../../../testdata/provider/gemini_stream_ok.sse");
const MODELS_OPENAI: &str = include_str!("../../../testdata/provider/models_openai.json");
const MODELS_ANTHROPIC: &str = include_str!("../../../testdata/provider/models_anthropic.json");
const MODELS_GEMINI: &str = include_str!("../../../testdata/provider/models_gemini.json");
const MODELS_WRONG: &str = include_str!("../../../testdata/provider/models_wrong_shape.json");
const MODELS_NO_ID: &str = include_str!("../../../testdata/provider/models_entry_without_id.json");
const ERR_401: &str = include_str!("../../../testdata/provider/error_401_echoes_key.json");
const ERR_500: &str = include_str!("../../../testdata/provider/error_500_echoes_key.json");

fn install_crypto() {
    rustls::crypto::ring::default_provider()
        .install_default()
        .ok();
}

fn config(kind: Kind, base: &str) -> ProviderConfig {
    let mut c = ProviderConfig::new(kind, Some(base.to_owned()), "test-model".to_owned());
    c.system_proxy = false;
    c.connect_timeout = Duration::from_secs(2);
    c.read_timeout = Duration::from_secs(2);
    c
}

struct Rig {
    provider: HttpProvider,
    errors: ErrorSlot,
    vault: Arc<KeyVault>,
}

impl Rig {
    fn with(kind: Kind, base: &str, vault: KeyVault) -> Self {
        Self::from_config(&config(kind, base), vault)
    }

    fn from_config(config: &ProviderConfig, vault: KeyVault) -> Self {
        install_crypto();
        let errors = ErrorSlot::default();
        let vault = Arc::new(vault);
        let provider = HttpProvider::new(
            config,
            Arc::clone(&vault),
            Arc::clone(&errors),
            "SYSTEM".to_owned(),
        )
        .expect("provider builds");
        Self {
            provider,
            errors,
            vault,
        }
    }

    fn keyed(kind: Kind, base: &str) -> Self {
        Self::with(kind, base, KeyVault::memory_with_key(KEY))
    }

    fn typed(&self) -> Option<AssistantError> {
        self.errors
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    async fn stream(&self) -> (Result<(), LlmError>, Vec<StreamItem>) {
        let items = Mutex::new(Vec::new());
        let result = self
            .provider
            .stream_turn(
                &[Turn::User("why is it failing?".to_owned())],
                &[],
                &mut |i| {
                    items.lock().unwrap().push(i);
                },
            )
            .await;
        (result, items.into_inner().unwrap())
    }
}

fn text_of(items: &[StreamItem]) -> String {
    items
        .iter()
        .filter_map(|i| match i {
            StreamItem::Text(t) => Some(t.as_str()),
            StreamItem::Thinking(_)
            | StreamItem::ToolCall(_)
            | StreamItem::Done(_)
            | StreamItem::Error(_)
            | StreamItem::Usage(_) => None,
        })
        .collect()
}

#[tokio::test]
async fn each_status_maps_to_its_closed_error_through_the_wire() {
    // provenance: derived from RFC 9110 (401, 403) and RFC 6585 (429, with Retry-After in
    // delay-seconds), recalled 2026-11-29 without browsing; other statuses keep their number.
    let cases: [(Reply, AssistantError); 6] = [
        (
            http(401, &[], "{}"),
            AssistantError::KeyRejected { status: 401 },
        ),
        (
            http(403, &[], "{}"),
            AssistantError::KeyRejected { status: 403 },
        ),
        (
            http(429, &[], "{}"),
            AssistantError::RateLimited { retry_after: None },
        ),
        (
            http(429, &[("retry-after", "40")], "{}"),
            AssistantError::RateLimited {
                retry_after: Some(Duration::from_secs(40)),
            },
        ),
        (
            http(503, &[], r#"{"error":{"message":"busy"}}"#),
            AssistantError::provider_failed(Some(503), "busy"),
        ),
        (
            http(302, &[("location", "http://127.0.0.1:9/x")], ""),
            AssistantError::provider_failed(Some(302), "the provider gave no details"),
        ),
    ];
    for (reply, expected) in cases {
        let server = Server::start(vec![reply.clone(), reply]).await;
        let rig = Rig::keyed(Kind::OpenAi, &server.base());
        let (result, items) = rig.stream().await;
        assert!(result.is_err() && items.is_empty());
        assert_eq!(rig.typed(), Some(expected.clone()), "stream_turn");
        assert!(rig.provider.list_models().await.is_err());
        assert_eq!(rig.typed(), Some(expected), "list_models");
    }
}

#[tokio::test]
async fn a_redirect_is_not_followed_so_the_key_cannot_leave() {
    // provenance: derived from rule D7: the key header is not stripped on a cross-host redirect,
    // so the client follows none. The second server stands for "another host".
    let elsewhere = Server::start(vec![http(200, &[], "{}")]).await;
    let location = format!("{}/steal", elsewhere.base());
    let server = Server::start(vec![http(307, &[("location", &location)], "")]).await;
    let rig = Rig::keyed(Kind::Anthropic, &server.base());
    assert!(rig.stream().await.0.is_err());
    assert_eq!(
        rig.typed(),
        Some(AssistantError::provider_failed(
            Some(307),
            "the provider gave no details"
        ))
    );
    assert!(elsewhere.requests().is_empty());
}

#[tokio::test]
async fn a_refused_connection_is_unreachable_with_the_host_and_no_address_text() {
    // provenance: derived from the Wave 7 plan's mapping: "connect error or timeout Unreachable".
    let closed = Server::start(vec![]).await;
    let base = closed.base();
    let host = closed.addr.to_string();
    drop(closed);
    tokio::time::sleep(Duration::from_millis(50)).await;
    let rig = Rig::keyed(Kind::OpenAi, &base);
    let (result, _) = rig.stream().await;
    let Some(AssistantError::Unreachable { host: seen, .. }) = rig.typed() else {
        panic!("expected Unreachable");
    };
    assert_eq!(seen, host);
    let text = format!("{result:?}");
    assert!(!text.contains("http://") && !text.contains(KEY), "{text}");
}

#[tokio::test]
async fn an_answer_that_never_comes_is_unreachable_after_the_read_timeout() {
    // provenance: derived from the Wave 7 plan's mapping (timeout is Unreachable) and the
    // client's read timeout, set short here.
    let server = Server::start(vec![Reply::Silent]).await;
    let mut c = config(Kind::OpenAi, &server.base());
    c.read_timeout = Duration::from_millis(300);
    let rig = Rig::from_config(&c, KeyVault::memory_with_key(KEY));
    let started = Instant::now();
    assert!(rig.stream().await.0.is_err());
    let Some(AssistantError::Unreachable { after, .. }) = rig.typed() else {
        panic!("expected Unreachable");
    };
    assert!(after >= Duration::from_millis(250) && started.elapsed() < Duration::from_secs(5));
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_connect_that_times_out_is_unreachable() {
    // provenance: derived from the Wave 7 plan's mapping (connect timeout is Unreachable). A
    // loopback listener with a backlog of one that nobody accepts from drops further SYNs on
    // Linux, so the connect hangs; no packet leaves this machine.
    let socket = tokio::net::TcpSocket::new_v4().expect("socket");
    socket
        .bind("127.0.0.1:0".parse().expect("addr"))
        .expect("bind");
    let addr = socket.local_addr().expect("addr");
    let _listener = socket.listen(1).expect("listen");
    let mut held = Vec::new();
    for _ in 0..4 {
        if let Ok(Ok(s)) = tokio::time::timeout(
            Duration::from_millis(200),
            tokio::net::TcpStream::connect(addr),
        )
        .await
        {
            held.push(s);
        }
    }
    let mut c = config(Kind::OpenAi, &format!("http://{addr}"));
    c.connect_timeout = Duration::from_millis(300);
    let rig = Rig::from_config(&c, KeyVault::memory_with_key(KEY));
    assert!(rig.stream().await.0.is_err());
    let Some(AssistantError::Unreachable { after, .. }) = rig.typed() else {
        panic!("expected Unreachable");
    };
    assert!(
        after >= Duration::from_millis(250),
        "it waited, it was not refused: {after:?}"
    );
    drop(held);
}

#[tokio::test]
async fn a_stream_that_ends_without_a_terminal_item_is_provider_failed() {
    // provenance: derived from the Wave 7 plan: "a stream ending without a terminal item
    // ProviderFailed". Two ways to end early: a clean close, and a connection that dies in the
    // middle of the body (Content-Length promised more than was sent).
    let truncated = AssistantError::provider_failed(
        None,
        "the provider's stream ended before the reply was finished",
    );
    let server = Server::start(vec![sse(ANTHROPIC_CUT)]).await;
    let rig = Rig::keyed(Kind::Anthropic, &server.base());
    let (result, items) = rig.stream().await;
    assert!(result.is_err());
    assert_eq!(
        text_of(&items),
        "Two pods ",
        "what arrived was passed on, but the turn failed"
    );
    assert_eq!(rig.typed(), Some(truncated));

    let server = Server::start(vec![cut_short(5000, ANTHROPIC_CUT)]).await;
    let rig = Rig::keyed(Kind::Anthropic, &server.base());
    assert!(rig.stream().await.0.is_err());
    assert_eq!(
        rig.typed(),
        Some(AssistantError::provider_failed(
            None,
            "the connection broke while the reply was streaming"
        ))
    );
}

#[tokio::test]
async fn a_complete_stream_for_each_kind_yields_its_text_and_a_clean_stop() {
    // provenance: pending for the vendors' wire shapes (hand-written fixtures, see
    // testdata/provider); the expected text is read off the fixture files.
    let cases = [
        (Kind::Anthropic, ANTHROPIC_OK, "/v1/messages"),
        (Kind::OpenAi, OPENAI_OK, "/chat/completions"),
        (Kind::Compatible, OPENAI_OK, "/chat/completions"),
        (
            Kind::Gemini,
            GEMINI_OK,
            "/v1beta/models/test-model:streamGenerateContent?alt=sse",
        ),
    ];
    for (kind, body, path) in cases {
        let server = Server::start(vec![sse(body)]).await;
        let rig = Rig::keyed(kind, &server.base());
        let (result, items) = rig.stream().await;
        assert!(result.is_ok(), "{kind:?}");
        assert_eq!(text_of(&items), "Two pods crash [s1].", "{kind:?}");
        assert!(
            items
                .iter()
                .any(|i| matches!(i, StreamItem::Done(StopReason::EndTurn))),
            "{kind:?}"
        );
        let seen = server.requests();
        assert_eq!(seen.len(), 1, "{kind:?}");
        assert_eq!(
            (seen[0].method.as_str(), seen[0].path.as_str()),
            ("POST", path),
            "{kind:?}"
        );
        // Our system prompt, not KubeCortex's, is what is sent.
        let sent = String::from_utf8_lossy(&seen[0].body).into_owned();
        assert!(
            sent.contains("SYSTEM") && !sent.contains("kubecortex"),
            "{kind:?}: {sent}"
        );
    }
}

#[tokio::test]
async fn the_key_goes_in_the_providers_header_and_nowhere_else() {
    // provenance: pending for the header names (KubeCortex's `auth_headers`, not checked against
    // the vendors' docs); the placement rules are derived from rule D7.
    let cases = [
        (Kind::Anthropic, OPENAI_OK, "x-api-key", KEY.to_owned()),
        (
            Kind::OpenAi,
            OPENAI_OK,
            "authorization",
            format!("Bearer {KEY}"),
        ),
        (Kind::Gemini, GEMINI_OK, "x-goog-api-key", KEY.to_owned()),
    ];
    for (kind, body, header, value) in cases {
        let server = Server::start(vec![sse(body)]).await;
        let rig = Rig::keyed(kind, &server.base());
        rig.stream().await.0.ok();
        let seen = server.requests();
        assert_eq!(seen[0].header(header), Some(value.as_str()), "{kind:?}");
        let elsewhere = seen[0].path.contains(KEY)
            || String::from_utf8_lossy(&seen[0].body).contains(KEY)
            || seen[0]
                .headers
                .iter()
                .any(|(k, v)| k != header && v.contains(KEY));
        assert!(!elsewhere, "{kind:?}");
    }
    install_crypto();
    let rig = Rig::keyed(Kind::OpenAi, "http://127.0.0.1:9");
    let key = ApiKey::new(KEY.to_owned());
    let map = rig.provider.headers(key.as_ref()).expect("headers");
    assert!(map.values().all(HeaderValue::is_sensitive));
    assert!(!format!("{map:?}").contains(KEY));
}

#[tokio::test]
async fn models_list_and_test_connection_make_one_call_with_no_cluster_data() {
    // provenance: derived from the Wave 7 plan's Tests (Provider): "Load models and Test
    // connection each make exactly one call to the models endpoint and send no cluster data".
    // Test connection is `list_models` (api/wave7.rs). The bodies are hand-written (pending).
    let cases = [
        (
            Kind::OpenAi,
            MODELS_OPENAI,
            "/models",
            vec!["gpt-a", "gpt-b"],
        ),
        (
            Kind::Anthropic,
            MODELS_ANTHROPIC,
            "/v1/models?limit=1000",
            vec!["claude-a", "claude-b"],
        ),
        (
            Kind::Gemini,
            MODELS_GEMINI,
            "/v1beta/models?pageSize=1000",
            vec!["gemini-a", "gemini-b"],
        ),
    ];
    for (kind, body, path, ids) in cases {
        let server = Server::start(vec![http(
            200,
            &[("content-type", "application/json")],
            body,
        )])
        .await;
        let rig = Rig::keyed(kind, &server.base());
        let models = rig.provider.list_models().await.expect("models");
        let got: Vec<&str> = models.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(got, ids, "{kind:?}: sorted by id, no duplicates");
        let seen = server.requests();
        assert_eq!(seen.len(), 1, "{kind:?}: exactly one call");
        assert_eq!(
            (seen[0].method.as_str(), seen[0].path.as_str()),
            ("GET", path)
        );
        assert!(seen[0].body.is_empty(), "{kind:?}: no body");
        assert!(seen[0].header("content-type").is_none());
    }
}

#[tokio::test]
async fn a_models_answer_of_the_wrong_shape_is_an_error_not_an_empty_list() {
    // provenance: derived from rule A1 (a result is a value, Unsupported or a typed error).
    for body in [MODELS_WRONG, MODELS_NO_ID, "not json"] {
        let server = Server::start(vec![http(200, &[], body)]).await;
        let rig = Rig::keyed(Kind::OpenAi, &server.base());
        assert!(rig.provider.list_models().await.is_err(), "{body}");
        assert!(
            matches!(
                rig.typed(),
                Some(AssistantError::ProviderFailed { status: None, .. })
            ),
            "{body}"
        );
    }
}

#[tokio::test]
async fn nothing_is_sent_by_building_or_holding_a_provider() {
    // provenance: derived from rule D6: no request, and no keychain call, until a caller asks.
    let server = Server::start(vec![sse(OPENAI_OK)]).await;
    let rig = Rig::keyed(Kind::OpenAi, &server.base());
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(server.requests().is_empty());
    assert_eq!(rig.vault.memory_calls(), Some(0));
    rig.stream().await.0.ok();
    rig.stream().await.0.ok();
    assert_eq!(
        rig.vault.memory_calls(),
        Some(1),
        "the key is read once per provider"
    );
}

#[tokio::test]
async fn the_key_state_decides_whether_a_request_is_made() {
    // provenance: derived from the Wave 7 plan ("KeyState { InKeychain, SessionOnly, NotNeeded }"
    // and O3: no key without a keychain): a hosted provider with no saved key is `NoProvider`
    // and sends nothing; a compatible endpoint with no key sends no auth header; a keychain
    // failure is named and sends nothing.
    let server = Server::start(vec![sse(OPENAI_OK)]).await;
    let rig = Rig::with(Kind::OpenAi, &server.base(), KeyVault::memory());
    assert!(rig.stream().await.0.is_err());
    assert_eq!(rig.typed(), Some(AssistantError::NoProvider));
    assert!(server.requests().is_empty());

    let rig = Rig::with(Kind::Compatible, &server.base(), KeyVault::memory());
    assert!(rig.stream().await.0.is_ok());
    let seen = server.requests();
    assert_eq!(seen.len(), 1);
    assert!(seen[0].header("authorization").is_none());

    let rig = Rig::with(Kind::OpenAi, &server.base(), KeyVault::memory_unavailable());
    assert!(rig.stream().await.0.is_err());
    let Some(AssistantError::ProviderFailed {
        status: None,
        message,
    }) = rig.typed()
    else {
        panic!("expected ProviderFailed");
    };
    assert!(
        message.starts_with("the system keychain could not be read"),
        "{message}"
    );
    assert_eq!(server.requests().len(), 1);
}

#[tokio::test]
async fn a_key_is_never_sent_over_plain_http_to_another_machine() {
    // provenance: derived from rule D7: a key in clear on the network is a leak. The address is
    // never contacted: the refusal comes before the request is made.
    let rig = Rig::keyed(Kind::OpenAi, "http://models.example.invalid:8080");
    assert!(rig.provider.list_models().await.is_err());
    let Some(AssistantError::ProviderFailed {
        status: None,
        message,
    }) = rig.typed()
    else {
        panic!("expected ProviderFailed");
    };
    assert!(message.contains("plain http"), "{message}");
}

#[tokio::test]
async fn a_key_echoed_by_the_provider_never_reaches_an_error_a_debug_or_a_fixture() {
    // provenance: derived from rule D7 (no secret in Debug, logs or errors). The server echoes
    // the key in a 401 body, a 500 body and an in-stream error item; the canary must not appear
    // in the `LlmError`, in Display or Debug of the typed error, in the provider's or config's
    // Debug, or in the saved fixtures.
    let echo = |body: &str| body.replace("__KEY__", KEY);
    let cases = [
        http(401, &[], &echo(ERR_401)),
        http(500, &[], &echo(ERR_500)),
        sse(&echo(OPENAI_ERR_ITEM)),
    ];
    for reply in cases {
        let server = Server::start(vec![reply]).await;
        let rig = Rig::keyed(Kind::OpenAi, &server.base());
        let (result, items) = rig.stream().await;
        let typed = rig.typed();
        let mut shown = vec![
            format!("{result:?}"),
            format!("{typed:?}"),
            format!("{:?}", rig.provider),
        ];
        shown.push(format!("{:?}", config(Kind::OpenAi, &server.base())));
        shown.push(typed.as_ref().map_or_default(ToString::to_string));
        shown.push(
            typed
                .as_ref()
                .and_then(|t| t.provider_message())
                .unwrap_or_default()
                .to_owned(),
        );
        shown.extend(items.iter().map(|i| format!("{i:?}")));
        if let Some(StreamItem::Error(text)) = items.first() {
            assert!(
                text.contains("[key]"),
                "the echo is replaced, not dropped: {text}"
            );
        }
        for text in shown {
            assert!(!text.contains(KEY), "canary leaked: {text}");
        }
        if let Some(AssistantError::ProviderFailed { message, .. }) = typed {
            assert!(
                message.contains("[key]"),
                "the echo is replaced, not dropped: {message}"
            );
        }
    }
    for text in [ERR_401, ERR_500, OPENAI_ERR_ITEM, MODELS_OPENAI] {
        assert!(
            !text.contains(KEY) && !text.contains("sk-"),
            "fixtures hold no key"
        );
    }
}

#[test]
fn an_address_or_model_that_cannot_be_used_is_a_typed_build_error() {
    // provenance: derived from rule A1 and D7: no guessed address, no credentials in one.
    install_crypto();
    let build = |kind, base: Option<&str>, model: &str| {
        let c = ProviderConfig::new(kind, base.map(str::to_owned), model.to_owned());
        HttpProvider::new(
            &c,
            Arc::new(KeyVault::memory()),
            ErrorSlot::default(),
            String::new(),
        )
        .map(|_| ())
    };
    assert_eq!(
        build(Kind::Compatible, None, "m"),
        Err(ProviderBuildError::BaseUrlMissing)
    );
    for bad in [
        "ftp://x.example",
        "https://user:pass@x.example",
        "https://x.example/v1?key=1",
        "https://x.example/#frag",
        "not a url",
    ] {
        assert!(
            matches!(
                build(Kind::Compatible, Some(bad), "m"),
                Err(ProviderBuildError::BaseUrlInvalid { .. })
            ),
            "{bad}"
        );
    }
    assert_eq!(
        build(Kind::Gemini, None, "a/b?c"),
        Err(ProviderBuildError::ModelInvalid)
    );
    assert_eq!(
        build(
            Kind::Compatible,
            Some("http://localhost:11434/v1/"),
            "llama/3:8b"
        ),
        Ok(())
    );
    assert_eq!(build(Kind::Anthropic, None, "m"), Ok(()));
    let c = ProviderConfig::new(
        Kind::Compatible,
        Some("https://u:SECRETPW@x.example".to_owned()),
        "m".to_owned(),
    );
    assert!(!format!("{c:?}").contains("SECRETPW"));
}
