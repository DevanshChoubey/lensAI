//! The Claude Code channel push over an in-memory pipe (Wave 35). Expected values are `derived`
//! from the channels reference, read 2026-12-09 (`https://code.claude.com/docs/en/channels-reference`:
//! capability `experimental['claude/channel']`, method `notifications/claude/channel`, params
//! `content` and `meta`, identifier-only meta keys, no acknowledgement), from the MCP page of the
//! same docs (a channel server that negotiates 2026-07-28 is not registered), and from rules A1
//! (no claim the protocol does not confirm) and D7 (masked text only). `pending`: that a server may
//! notify before `notifications/initialized`, how Claude Code escapes `meta` values, the
//! `content` size limit, Claude Code's `clientInfo.name`.

#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote detector and type names"
)]
#![cfg(feature = "fixtures")]

use super::Api;
use super::test_support_free::wait_until;
use super::tests_mcp::{Pipe, TOKEN, api_with_client, staging};
use crate::sre::{Links, Run, Thresholds};
use kubecortex_core::sre::{
    ChannelPush, DetectorKind as D, Finding, FindingKey, FindingState, GroupKind, IssueId,
    WhatChanged,
};
use kubecortex_core::{ContextId, Freshness, ObjectRef, ResourceKind as K};
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn add(api: &Api, context: &str, name: &str) -> IssueId {
    let now = api.clock.now();
    let object = ObjectRef {
        context: ContextId(context.to_owned()),
        namespace: Some("payments".to_owned()),
        kind: K::Pod,
        name: name.to_owned(),
    };
    let finding = Finding {
        key: FindingKey::new(&object.context, D::CrashLoop, &object),
        detector: D::CrashLoop,
        namespace: object.namespace.clone(),
        context: object.context.clone(),
        object,
        severity: D::CrashLoop.severity(),
        first_seen: now,
        last_seen: now,
        checked_at: now,
        freshness: Freshness::Live,
        readings: vec![],
        state: FindingState::Open,
    };
    let run = Run {
        context: ContextId(context.to_owned()),
        now,
        findings: vec![finding],
        links: Links::default(),
        not_run: BTreeSet::new(),
        changes: WhatChanged::NothingInWindow,
    };
    api.with_sre_issues(|b| b.apply_run(&run, &Thresholds::default()));
    IssueId::new(
        &ContextId(context.to_owned()),
        GroupKind::Owner,
        &format!("Pod payments/{name}"),
    )
}

fn sent(api: &Api, context: &str, name: &str) -> IssueId {
    let id = add(api, context, name);
    api.with_sre_issues(|b| b.send(&id, api.clock.now()))
        .unwrap();
    id
}

fn push_state(api: &Api, id: &IssueId) -> Option<ChannelPush> {
    api.with_sre_issues(|b| {
        b.get(id)
            .and_then(|i| i.sent.as_ref().and_then(|s| s.push.clone()))
    })
}

/// An initialized session and its `initialize` result.
fn session(api: &Api) -> (Pipe, Value) {
    let mut pipe = Pipe::open(api, TOKEN);
    let init = pipe.request(1, "initialize", &json!({"protocolVersion": "2025-03-26"}));
    pipe.line(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}).to_string());
    (pipe, init)
}

fn editor(api: &Api) -> kubecortex_core::McpClientId {
    api.mcp_clients()[0].id
}

/// After `pipe.request` answered, nothing else was written before it: the next thing is the
/// answer to a ping.
fn nothing_pending(pipe: &mut Pipe, id: u64) {
    let pong = pipe.request(id, "ping", &json!({}));
    assert_eq!(pong["id"], id, "{pong}");
}

/// derived (channels reference, "Server options"): `experimental['claude/channel']` is `{}` and
/// its presence registers the listener; the app declares it only for a client the user turned
/// push on for, and a client with push off sees no `experimental` key at all.
#[test]
fn the_channel_capability_is_declared_only_for_a_client_with_push_on() {
    let (api, _spy) = api_with_client();
    let (_pipe, off) = session(&api);
    assert!(
        off["result"]["capabilities"].get("experimental").is_none(),
        "{off}"
    );
    assert!(
        !off["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("<channel>")
    );
    api.mcp_set_channel_push(editor(&api), true).unwrap();
    assert!(api.mcp_channel_push(editor(&api)));
    let (_pipe, on) = session(&api);
    assert_eq!(
        on["result"]["capabilities"]["experimental"],
        json!({"claude/channel": {}}),
        "{on}"
    );
    assert!(on["result"]["capabilities"]["tools"].is_object());
    let text = on["result"]["instructions"].as_str().unwrap();
    assert!(
        text.contains("<channel>") && text.contains("no reply tool"),
        "{text}"
    );
    // Not the permission relay: it would let a channel answer tool approvals.
    assert!(
        on["result"]["capabilities"]["experimental"]
            .get("claude/channel/permission")
            .is_none()
    );
}

/// derived (`https://code.claude.com/docs/en/channels`, "Restrict which channel plugins can run",
/// read 2026-12-09): on the v2 MCP client runtime Claude Code does not register a channel server
/// that negotiates protocol revision 2026-07-28. The server never offers it: asked for it, it
/// answers with the preferred older revision. `pending`: how Claude Code asks for it (the page
/// says stdio servers are asked by default), so only the server's side is pinned.
#[test]
fn the_server_never_negotiates_revision_2026_07_28() {
    assert!(!super::super::mcp::session::PROTOCOL_VERSIONS.contains(&"2026-07-28"));
    let (api, _spy) = api_with_client();
    api.mcp_set_channel_push(editor(&api), true).unwrap();
    let mut pipe = Pipe::open(&api, TOKEN);
    let init = pipe.request(1, "initialize", &json!({"protocolVersion": "2026-07-28"}));
    assert_eq!(init["result"]["protocolVersion"], "2025-03-26", "{init}");
}

/// derived (channels reference, "Notification format"): a push is one `notifications/claude/channel`
/// message with no id, `params.content` a string and `params.meta` string values under identifier
/// keys. The content is the handoff, ending with the id line. The outbox says the line was
/// written and never "delivered": Claude Code does not acknowledge, and the pickup mark stays empty
/// until the tool reads the issue.
#[test]
fn a_sent_issue_is_pushed_as_one_channel_event_and_only_written_is_claimed() {
    let (api, _spy) = api_with_client();
    api.mcp_set_exposed(&staging(), true);
    api.mcp_set_channel_push(editor(&api), true).unwrap();
    let (mut pipe, _init) = session(&api);
    let id = sent(&api, "staging-eu", "crashy");
    assert_eq!(api.mcp_push_issue(&id), ChannelPush::Queued);
    let event = pipe.recv().expect("the channel event");
    assert_eq!(event["method"], "notifications/claude/channel");
    assert_eq!(event["jsonrpc"], "2.0");
    assert!(
        event.get("id").is_none(),
        "a notification has no id: {event}"
    );
    let content = event["params"]["content"].as_str().unwrap();
    assert!(
        content.starts_with("KubeCortex issue: Crash loop on Pod payments/crashy"),
        "{content}"
    );
    assert!(
        content.ends_with(&format!("Issue id: {}", id.as_str())),
        "{content}"
    );
    let meta = event["params"]["meta"].as_object().unwrap();
    assert_eq!(meta.len(), 1);
    for (key, value) in meta {
        assert!(
            key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'),
            "{key}"
        );
        assert!(value.is_string());
    }
    // derived: wave-8.md (CrashLoop is high severity); the word is the badge text of the approved
    // mock (`design/mock/index.html`, `SRE_SEV`: High, Medium, Low).
    assert_eq!(meta["severity"], "High");
    wait_until(|| matches!(push_state(&api, &id), Some(ChannelPush::Written { .. })));
    let Some(ChannelPush::Written { client, .. }) = push_state(&api, &id) else {
        panic!("not written");
    };
    assert_eq!(client, "editor");
    let picked = api
        .with_sre_issues(|b| b.get(&id).and_then(|i| i.sent.clone()))
        .unwrap();
    assert!(picked.picked_up.is_none(), "a write is not a pickup");
    // The only evidence of receipt: the tool reads it.
    let read = pipe.tool(5, "kubecortex_issue", &json!({"id": id.as_str()}));
    assert!(!read.1);
    let picked = api
        .with_sre_issues(|b| b.get(&id).and_then(|i| i.sent.clone()))
        .unwrap();
    assert_eq!(picked.picked_up.unwrap().client, "editor");
}

/// derived (rule D7, design section 5): the event carries the masked handoff only. A pod whose
/// name looks like a credential assignment (fictional) is masked in the content, and the meta
/// carries no name at all.
#[test]
fn the_pushed_content_is_masked_and_meta_holds_no_names() {
    let (api, _spy) = api_with_client();
    api.mcp_set_exposed(&staging(), true);
    api.mcp_set_channel_push(editor(&api), true).unwrap();
    let (mut pipe, _init) = session(&api);
    let id = sent(&api, "staging-eu", "x-password=CANARY-PW-9001");
    assert_eq!(api.mcp_push_issue(&id), ChannelPush::Queued);
    let event = pipe.recv().expect("the channel event");
    let text = event.to_string();
    assert!(!text.contains("CANARY-PW-9001"), "{text}");
    assert!(
        event["params"]["content"]
            .as_str()
            .unwrap()
            .contains("[masked]")
    );
}

/// derived (docs/plans/wave-35.md, outcome table; rule A1): each reason a push does not happen is
/// its own outcome, recorded on the sent mark, and no line is written in any of them.
#[test]
fn every_reason_not_to_push_is_its_own_outcome_and_writes_nothing() {
    let (api, _spy) = api_with_client();
    api.mcp_set_exposed(&staging(), true);
    let unsent = add(&api, "staging-eu", "unsent");
    assert!(matches!(
        api.mcp_push_issue(&unsent),
        ChannelPush::Withheld { .. }
    ));
    let ghost = IssueId("staging-eu|owner|Pod payments/none".to_owned());
    assert!(matches!(
        api.mcp_push_issue(&ghost),
        ChannelPush::Withheld { .. }
    ));
    let id = sent(&api, "staging-eu", "a");
    // No client has push on.
    let off = api.mcp_push_issue(&id);
    assert!(matches!(off, ChannelPush::Off { .. }), "{off:?}");
    assert_eq!(push_state(&api, &id), Some(off));
    // Push on, no session connected.
    api.mcp_set_channel_push(editor(&api), true).unwrap();
    assert_eq!(api.mcp_push_issue(&id), ChannelPush::NoSession);
    assert_eq!(push_state(&api, &id), Some(ChannelPush::NoSession));
    // A session that started before push was on never declared the capability.
    api.mcp_set_channel_push(editor(&api), false).unwrap();
    let (mut early, _init) = session(&api);
    api.mcp_set_channel_push(editor(&api), true).unwrap();
    let stale = api.mcp_push_issue(&id);
    let ChannelPush::Off { reason } = &stale else {
        panic!("{stale:?}");
    };
    assert!(reason.contains("reconnect"), "{reason}");
    nothing_pending(&mut early, 10);
    // An unexposed context: withheld, and recorded.
    let hidden = sent(&api, "prod-payments", "h");
    let withheld = api.mcp_push_issue(&hidden);
    assert!(
        matches!(withheld, ChannelPush::Withheld { .. }),
        "{withheld:?}"
    );
    assert_eq!(push_state(&api, &hidden), Some(withheld));
    nothing_pending(&mut early, 11);
}

/// derived (rule A11 and the lock: nothing is read or sent while the app is locked): a locked app
/// pushes nothing.
#[test]
fn a_locked_app_pushes_nothing() {
    let (api, _spy) = api_with_client();
    api.mcp_set_exposed(&staging(), true);
    api.mcp_set_channel_push(editor(&api), true).unwrap();
    let (mut pipe, _init) = session(&api);
    let id = sent(&api, "staging-eu", "locked");
    api.gate.set_locked(true);
    let outcome = api.mcp_push_issue(&id);
    assert!(
        matches!(&outcome, ChannelPush::Withheld { reason } if reason.contains("locked")),
        "{outcome:?}"
    );
    api.gate.set_locked(false);
    // A ping answers while locked, so it shows no event was written.
    nothing_pending(&mut pipe, 20);
}

/// derived: only a registered client can have push turned on.
#[test]
fn push_can_be_set_only_for_a_registered_client() {
    let (api, _spy) = api_with_client();
    let gone = kubecortex_core::McpClientId(999);
    assert!(matches!(
        api.mcp_set_channel_push(gone, true),
        Err(crate::McpError::UnknownClient)
    ));
    assert!(!api.mcp_channel_push(gone));
    assert!(!api.mcp_channel_push(editor(&api)), "off by default");
}

/// derived (docs/plans/wave-35.md: "re-checks at emit time"; rules D7 and A1): the user may change
/// anything between the hand-over and the write. A job handed to the session after the user turned
/// push off, un-exposed the context or locked the app writes nothing and records why.
#[test]
fn the_session_checks_again_before_it_writes() {
    let (api, _spy) = api_with_client();
    api.mcp_set_exposed(&staging(), true);
    api.mcp_set_channel_push(editor(&api), true).unwrap();
    let (mut pipe, _init) = session(&api);
    let id = sent(&api, "staging-eu", "late");
    let sender = {
        let (_on, targets) = api.mcp.core.push_targets();
        targets
            .senders
            .first()
            .cloned()
            .expect("a declared session")
    };
    let hand_over = |_api: &Api| {
        sender
            .try_send(crate::mcp::channel::PushJob { id: id.clone() })
            .unwrap();
    };
    let outcome_after = |api: &Api| {
        api.with_sre_issues(|b| b.begin_push(&id, ChannelPush::Queued))
            .unwrap();
        hand_over(api);
        wait_until(|| push_state(api, &id) != Some(ChannelPush::Queued));
        push_state(api, &id).unwrap()
    };
    api.mcp_set_channel_push(editor(&api), false).unwrap();
    assert!(matches!(outcome_after(&api), ChannelPush::Off { .. }));
    api.mcp_set_channel_push(editor(&api), true).unwrap();
    api.mcp_set_exposed(&staging(), false);
    assert!(matches!(outcome_after(&api), ChannelPush::Withheld { .. }));
    api.mcp_set_exposed(&staging(), true);
    api.gate.set_locked(true);
    assert!(matches!(outcome_after(&api), ChannelPush::Withheld { .. }));
    api.gate.set_locked(false);
    nothing_pending(&mut pipe, 30);
    // With everything as it was, the same hand-over writes.
    assert!(matches!(outcome_after(&api), ChannelPush::Written { .. }));
    assert!(pipe.recv().is_some());
}

/// A stream whose writes fail once `broken` is set, reads and earlier writes going to `inner`.
struct BreakableWrite<W> {
    inner: W,
    broken: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl<W: tokio::io::AsyncWrite + Unpin> tokio::io::AsyncWrite for BreakableWrite<W> {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        if self.broken.load(std::sync::atomic::Ordering::SeqCst) {
            return std::task::Poll::Ready(Err(std::io::ErrorKind::BrokenPipe.into()));
        }
        std::pin::Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

/// derived (rule A1; docs/plans/wave-35.md, outcome table): when the write itself fails the outbox
/// says `Failed`, never `Written`; and jobs still queued when the session ends do not stay
/// `Queued` for good.
#[test]
fn a_failed_write_is_recorded_as_failed_and_nothing_stays_queued() {
    let (api, _spy) = api_with_client();
    api.mcp_set_exposed(&staging(), true);
    api.mcp_set_channel_push(editor(&api), true).unwrap();
    let broken = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (ours, theirs) = tokio::io::duplex(1 << 20);
    let (theirs_read, theirs_write) = tokio::io::split(theirs);
    api.mcp_session_over(tokio::io::join(
        theirs_read,
        BreakableWrite {
            inner: theirs_write,
            broken: std::sync::Arc::clone(&broken),
        },
    ));
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let (read, mut write) = tokio::io::split(ours);
    let mut read = tokio::io::BufReader::new(read);
    rt.block_on(async {
        use tokio::io::{AsyncBufReadExt, AsyncWriteExt};
        let hello = json!({"lens_mcp_hello": 1, "token": TOKEN}).to_string();
        let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": "2025-03-26"}})
        .to_string();
        write
            .write_all(format!("{hello}\n{init}\n").as_bytes())
            .await
            .unwrap();
        let mut line = String::new();
        read.read_line(&mut line).await.unwrap();
        assert!(line.contains("claude/channel"), "{line}");
    });
    let id = sent(&api, "staging-eu", "broken");
    broken.store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(api.mcp_push_issue(&id), ChannelPush::Queued);
    // More jobs than the session will read before its write fails.
    let sender = api.mcp.core.push_targets().1.senders.first().cloned();
    for _ in 0..4 {
        if let Some(sender) = &sender {
            let _full_or_closed = sender.try_send(crate::mcp::channel::PushJob { id: id.clone() });
        }
    }
    wait_until(|| matches!(push_state(&api, &id), Some(ChannelPush::Failed { .. })));
    assert!(!matches!(
        push_state(&api, &id),
        Some(ChannelPush::Written { .. })
    ));
    // The session has ended: a new hand-over fails at once instead of waiting for nobody.
    wait_until(|| api.mcp_clients()[0].connections == 0);
    let again = api.mcp_push_issue(&id);
    assert_eq!(
        again,
        ChannelPush::NoSession,
        "the connection is gone: {again:?}"
    );
}
