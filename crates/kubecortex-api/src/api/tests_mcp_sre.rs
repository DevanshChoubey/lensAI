//! The SRE agent's MCP surface through `Api` over an in-memory pipe (Wave 32). Expected values
//! are `derived` from the design's section 5 (tools, prompts and resources, read only; outbox
//! first; no more access than the exposed contexts; a pickup is recorded) and rule A1. The MCP
//! wire shapes for `prompts/*` and `resources/*` (`messages`, `contents`, the capability keys)
//! are recalled from the MCP specification without network access and are `pending` a re-read.

#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote detector and type names"
)]
#![cfg(feature = "fixtures")]

use super::Api;
use super::tests_mcp::{Pipe, api_with_client, staging};
use crate::sre::handoff::HANDOFF_CLOSING;
use crate::sre::{Links, Run, Thresholds};
use kubecortex_core::sre::{
    DetectorKind as D, Finding, FindingKey, FindingState, GroupKind, IssueId, WhatChanged,
};
use kubecortex_core::{ContextId, Freshness, McpCallResult, ObjectRef, ResourceKind as K};
use serde_json::{Value, json};
use std::collections::BTreeSet;

fn finding(context: &str, name: &str, detector: D, api: &Api) -> Finding {
    let now = api.clock.now();
    let object = ObjectRef {
        context: ContextId(context.to_owned()),
        namespace: Some("payments".to_owned()),
        kind: K::Pod,
        name: name.to_owned(),
    };
    Finding {
        key: FindingKey::new(&object.context, detector, &object),
        detector,
        namespace: object.namespace.clone(),
        context: object.context.clone(),
        object,
        severity: detector.severity(),
        first_seen: now,
        last_seen: now,
        checked_at: now,
        freshness: Freshness::Live,
        readings: vec![],
        state: FindingState::Open,
    }
}

fn add(api: &Api, context: &str, name: &str, detector: D) -> IssueId {
    let f = finding(context, name, detector, api);
    let run = Run {
        context: ContextId(context.to_owned()),
        now: api.clock.now(),
        findings: vec![f],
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

fn value_of(result: &(Value, bool)) -> &Value {
    assert!(!result.1, "{}", result.0);
    &result.0["value"]
}

/// derived (design section 5): the two tools are in `tools/list` and read only; the server
/// advertises prompts and resources.
#[test]
fn the_issue_tools_are_listed_read_only_and_prompts_and_resources_are_advertised() {
    let (api, _spy) = api_with_client();
    let mut pipe = Pipe::initialized(&api);
    let list = pipe.request(2, "tools/list", &json!({}));
    for name in ["kubecortex_issues", "kubecortex_issue"] {
        let tool = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .unwrap_or_else(|| panic!("{name} missing"));
        assert_eq!(tool["annotations"]["readOnlyHint"], true);
    }
    let init = pipe.request(3, "initialize", &json!({"protocolVersion": "2025-03-26"}));
    assert!(init["result"]["capabilities"]["prompts"].is_object());
    assert!(init["result"]["capabilities"]["resources"].is_object());
}

/// derived (A1 and section 5): an empty store answers an empty list that says it is not a health
/// claim; only exposed contexts show; the outbox comes first.
#[test]
fn the_issue_list_shows_exposed_contexts_only_and_the_outbox_first() {
    let (api, _spy) = api_with_client();
    let mut pipe = Pipe::initialized(&api);
    api.mcp_set_exposed(&staging(), true);
    let empty = pipe.tool(10, "kubecortex_issues", &json!({}));
    assert_eq!(value_of(&empty), &json!([]));
    assert!(
        empty.0["coverage"]
            .as_str()
            .unwrap()
            .contains("does not mean")
    );
    add(&api, "staging-eu", "crashy", D::CrashLoop);
    let sent = add(&api, "staging-eu", "queued", D::ImagePull);
    add(&api, "prod-payments", "hidden", D::CrashLoop);
    api.with_sre_issues(|b| b.send(&sent, api.clock.now()))
        .unwrap();
    let r = pipe.tool(11, "kubecortex_issues", &json!({}));
    let titles: Vec<&str> = value_of(&r)
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["title"].as_str().unwrap())
        .collect();
    assert_eq!(
        titles,
        [
            "Image pull on Pod payments/queued",
            "Crash loop on Pod payments/crashy"
        ]
    );
}

/// derived: reading a sent issue returns the handoff and records the pickup (client name, time);
/// the first client's pickup stays; an unsent issue records nothing; an issue on an unexposed
/// context answers exactly like a missing one.
#[test]
fn reading_a_sent_issue_records_the_pickup_and_hides_unexposed_contexts() {
    let (api, _spy) = api_with_client();
    let mut pipe = Pipe::initialized(&api);
    api.mcp_set_exposed(&staging(), true);
    let id = add(&api, "staging-eu", "queued", D::ImagePull);
    let hidden = add(&api, "prod-payments", "hidden", D::CrashLoop);
    api.with_sre_issues(|b| b.send(&id, api.clock.now()))
        .unwrap();
    api.with_sre_issues(|b| b.send(&hidden, api.clock.now()))
        .unwrap();
    let r = pipe.tool(10, "kubecortex_issue", &json!({"id": id.as_str()}));
    let v = value_of(&r);
    assert_eq!(v["id"], id.as_str());
    assert!(v["handoff"].as_str().unwrap().ends_with(HANDOFF_CLOSING));
    let picked = api
        .with_sre_issues(|b| b.get(&id).and_then(|i| i.sent.clone()))
        .unwrap()
        .picked_up
        .unwrap();
    assert_eq!(picked.client, "editor");
    let missing = pipe.tool(
        11,
        "kubecortex_issue",
        &json!({"id": "staging-eu|owner|Pod payments/none"}),
    );
    let other = pipe.tool(12, "kubecortex_issue", &json!({"id": hidden.as_str()}));
    assert!(missing.1 && other.1);
    assert_eq!(missing.0["reason"], other.0["reason"]);
    assert!(
        api.with_sre_issues(|b| b.get(&hidden).and_then(|i| i.sent.clone()))
            .unwrap()
            .picked_up
            .is_none(),
        "an unexposed issue is not picked up"
    );
    let bad = pipe.tool(13, "kubecortex_issue", &json!({"id": "x", "extra": 1}));
    assert!(bad.1);
}

/// derived (design section 5): the prompts `issue` and `issues` give the handoff text and the
/// list; an unknown prompt or issue is an invalid-params error (-32602).
#[test]
fn prompts_give_the_handoff_and_the_list() {
    let (api, _spy) = api_with_client();
    let mut pipe = Pipe::initialized(&api);
    api.mcp_set_exposed(&staging(), true);
    let id = add(&api, "staging-eu", "queued", D::ImagePull);
    api.with_sre_issues(|b| b.send(&id, api.clock.now()))
        .unwrap();
    let list = pipe.request(10, "prompts/list", &json!({}));
    let names: Vec<&str> = list["result"]["prompts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["issue", "issues"]);
    let got = pipe.request(
        11,
        "prompts/get",
        &json!({"name": "issue", "arguments": {"id": id.as_str()}}),
    );
    let text = got["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap();
    assert!(
        text.starts_with("KubeCortex issue: Image pull on Pod payments/queued"),
        "{text}"
    );
    let all = pipe.request(12, "prompts/get", &json!({"name": "issues"}));
    let text = all["result"]["messages"][0]["content"]["text"]
        .as_str()
        .unwrap();
    assert!(text.contains("Image pull on Pod payments/queued"), "{text}");
    let unknown = pipe.request(13, "prompts/get", &json!({"name": "other"}));
    assert_eq!(unknown["error"]["code"], -32602);
    let gone = pipe.request(
        14,
        "prompts/get",
        &json!({"name": "issue", "arguments": {"id": "nope"}}),
    );
    assert_eq!(gone["error"]["code"], -32602);
}

/// derived: resources list the issues on exposed contexts, read by a percent-encoded uri, and an
/// unknown uri is -32602.
#[test]
fn resources_list_and_read_issues() {
    let (api, _spy) = api_with_client();
    let mut pipe = Pipe::initialized(&api);
    api.mcp_set_exposed(&staging(), true);
    let id = add(&api, "staging-eu", "queued", D::ImagePull);
    add(&api, "prod-payments", "hidden", D::CrashLoop);
    api.with_sre_issues(|b| b.send(&id, api.clock.now()))
        .unwrap();
    let list = pipe.request(10, "resources/list", &json!({}));
    let uris: Vec<String> = list["result"]["resources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["uri"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(uris.len(), 2, "{uris:?}");
    assert_eq!(uris[0], "kubecortex://issues");
    let read = pipe.request(11, "resources/read", &json!({"uri": uris[1]}));
    let text = read["result"]["contents"][0]["text"].as_str().unwrap();
    assert!(text.contains("Image pull on Pod payments/queued"));
    let bad = pipe.request(
        12,
        "resources/read",
        &json!({"uri": "kubecortex://issue/nope"}),
    );
    assert_eq!(bad["error"]["code"], -32602);
    let templates = pipe.request(13, "resources/templates/list", &json!({}));
    assert_eq!(
        templates["result"]["resourceTemplates"][0]["name"],
        "KubeCortex issue"
    );
}

/// derived (design section 5 and the session's rules): prompts and resources are counted against
/// the call budget (120 a minute), and each call is in the activity log.
#[test]
fn prompts_and_resources_use_the_call_budget_and_the_activity_log() {
    let (api, _spy) = api_with_client();
    let mut pipe = Pipe::initialized(&api);
    pipe.request(10, "prompts/list", &json!({}));
    assert!(
        api.mcp_activity()
            .iter()
            .any(|l| l.tool == "prompts/list" && matches!(l.result, McpCallResult::Answered))
    );
    for id in 0..119 {
        let r = pipe.request(20 + id, "resources/list", &json!({}));
        assert!(r.get("result").is_some(), "{r}");
    }
    let over = pipe.request(500, "resources/list", &json!({}));
    assert_eq!(over["error"]["code"], -32000);
}
