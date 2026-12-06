//! Proposal titles are the engine's words, never the model's (Wave 7 close-out F2).

use super::tools::{ProposalDraft, propose_def};
use kubecortex_core::{ContextId, ConversationId, ProposalId};
use serde_json::{Value, json};
use std::time::UNIX_EPOCH;

fn title_for(args: &Value) -> String {
    let context = ContextId("staging-eu".to_owned());
    let draft = ProposalDraft::parse(args, &context).expect("valid arguments");
    draft
        .into_proposal(ProposalId(1), ConversationId(1), &context, UNIX_EPOCH)
        .title
}

#[test]
fn a_model_that_calls_a_delete_read_only_still_gets_the_engines_delete_title() {
    // provenance: derived from rule A4/A10 and design/mock/index.html (`CONFIRM.delete.verb` is
    // "Delete pod"; the card's title is verb plus target): an injected model labels a delete
    // "read only"; the title is written from the closed kind and its target.
    let title = title_for(&json!({
        "kind": "delete_pod", "namespace": "payments", "name": "gateway-0",
        "title": "Read only: list the pod", "why": "x",
    }));
    assert_eq!(title, "Delete pod gateway-0");
    assert!(!title.to_lowercase().contains("read only"));
}

#[test]
fn every_kind_has_the_mocks_wording_and_the_arguments_need_no_title() {
    // provenance: derived from the mock: "Roll back payments-gateway to revision 14" (asstProposal),
    // "Restart deployment fraud-score" (approval a3), and the `CONFIRM` verbs "Scale deployment",
    // "Cordon node", "Drain node"; Uncordon follows the same verb-plus-kind pattern.
    let cases = [
        (
            json!({"kind": "scale", "namespace": "p", "name": "web", "replicas": 5, "why": "w"}),
            "Scale deployment web to 5 replicas",
        ),
        (
            json!({"kind": "restart", "namespace": "p", "name": "fraud-score", "why": "w"}),
            "Restart deployment fraud-score",
        ),
        (
            json!({"kind": "cordon", "name": "node-a", "why": "w"}),
            "Cordon node node-a",
        ),
        (
            json!({"kind": "uncordon", "name": "node-a", "why": "w"}),
            "Uncordon node node-a",
        ),
        (
            json!({"kind": "drain", "name": "node-a", "why": "w"}),
            "Drain node node-a",
        ),
        (
            json!({"kind": "helm_rollback", "namespace": "payments", "name": "payments-gateway",
                   "to": 14, "why": "w"}),
            "Roll back payments-gateway to revision 14",
        ),
    ];
    for (args, want) in cases {
        assert_eq!(title_for(&args), want);
    }
    let schema = propose_def().input_schema;
    assert!(schema["properties"].get("title").is_none());
    let required = schema["required"].as_array().expect("required list");
    assert!(!required.iter().any(|r| r == "title"));
}
