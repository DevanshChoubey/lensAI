//! Wave 17: the list filter on Karpenter and Secret sync, driven through the whole app over a
//! fixture context (rule E4). The helpers are `tests_w17_filter.rs`'s.
//!
//! provenance for the whole module: derived from the approved mock (`design/mock/index.html` at
//! 99a0353: `SCREENS.karpenter` and `SCREENS.esync` with their `lfAny` calls, `lfField`,
//! `noMatch(noun, total, false)` and `w17None`; `design/mock/NOTES.md`, "List filter on Scaling,
//! KEDA, Karpenter and Secret sync"; shots `design/mock-shots-w17/f09`-`f15`). All objects are
//! fictional (rule E7) and every count is hand-derived from them:
//!
//! - Karpenter, from `mock_scaling_inputs()` (`kubecortex-api` `fixture_backend/scaling_data.rs`) plus
//!   one `NodeClaim` the tests add: `NodePools` burst and general (general at its memory limit);
//!   pending pods orders-worker-6d5-a, -b and -c in checkout and fraud-score-1 in payments, each
//!   with the scheduler's "Insufficient" message; `NodeClaims` burst-q9w4z (pool burst, no node
//!   yet) and general-v7n3t (pool general, node ip-10-4-2-9.example.internal): 8 rows.
//! - Secret sync, written here (shapes from the external-secrets.io API pages read 2026-11-30, as
//!   the demo fixture's): `ExternalSecrets` shop/db-creds (store vault-eu, target Secret
//!   db-credentials, keys username and password), shop/api-keys (store aws-sm, no target name so
//!   the Secret is api-keys) and web/session-key (store gcp-web, target Secret session-token);
//!   stores aws-sm (`SecretStore` in shop, provider aws), gcp-web (`SecretStore` in web, provider
//!   gcpsm) and vault-eu (`ClusterSecretStore`, provider vault): 6 rows over every namespace. The
//!   read follows the namespace scope; on `shop` the fixture leaves shop's objects and the
//!   cluster-scoped store: 4 rows, and the namespace is no longer matched (Wave 14 rule).

use super::tests::wait_until;
use super::tests_w17_filter::{H, clear, filter, go, lab, open, placeholder, row, shown};
use egui_kittest::kittest::Queryable;
use kubecortex_api::{DeliveryScenario, ScalingScenario, Scenario, Step, mock_scaling_inputs};
use kubecortex_core::{
    CustomObject, OperatorFamily, OperatorPresence, OperatorStatus, ResultScope, ScalingInputs,
    ToolRead,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

// ---------------------------------------------------------------- Karpenter

const KARP: &str = "Filter Karpenter objects";

fn with_second_claim() -> ScalingInputs {
    let mut inputs = mock_scaling_inputs();
    if let ToolRead::Read(karp) = &mut inputs.karpenter {
        let mut claim = karp.claims.first().cloned().expect("the fixture's claim");
        claim.name = "general-v7n3t".to_owned();
        claim.nodepool_label = Some("general".to_owned());
        claim.node_name = Some("ip-10-4-2-9.example.internal".to_owned());
        karp.claims.push(claim);
    }
    inputs
}

fn karpenter_over(inputs: ScalingInputs) -> H {
    let backend = lab(Scenario {
        scaling: ScalingScenario {
            inputs: Some(inputs),
        },
        ..Scenario::default()
    });
    let mut h = open(backend, None);
    go(&mut h, "Karpenter");
    h
}

fn karpenter() -> H {
    let mut h = karpenter_over(with_second_claim());
    wait_until(&mut h, "the Karpenter objects", |h| {
        h.query_by_label(KARP).is_some() && row(h, "general-v7n3t")
    });
    h
}

#[test]
fn karpenter_placeholder_names_the_matched_fields() {
    let h = karpenter();
    assert_eq!(
        placeholder(&h, KARP).as_deref(),
        Some("Filter by name, namespace, NodePool or node")
    );
}

#[test]
fn karpenter_matches_a_pool_and_its_claim_and_says_no_pending_pod_matches() {
    let mut h = karpenter();
    filter(&mut h, KARP, "burst");
    h.get_by_label("2 of 8");
    assert!(row(&h, "burst"));
    assert!(row(&h, "burst-q9w4z"));
    assert!(!row(&h, "general"));
    assert!(shown(&h, "No pending pods match \u{201c}burst\u{201d}."));
}

#[test]
fn karpenter_keeps_the_limit_notice_whatever_the_filter_hides() {
    // general and general-v7n3t (by its name and its pool); no pending pod.
    let mut h = karpenter();
    filter(&mut h, KARP, "general");
    h.get_by_label("2 of 8");
    assert!(row(&h, "general"));
    assert!(row(&h, "general-v7n3t"));
    assert!(shown(&h, "No pending pods match \u{201c}general\u{201d}."));
    assert!(shown(&h, "NodePool general is at a limit"));
}

#[test]
fn karpenter_matches_a_claims_node() {
    let mut h = karpenter();
    filter(&mut h, KARP, "ip-10-4-2");
    h.get_by_label("1 of 8");
    assert!(row(&h, "general-v7n3t"));
    assert!(shown(&h, "No NodePools match \u{201c}ip-10-4-2\u{201d}."));
    assert!(shown(
        &h,
        "No pending pods match \u{201c}ip-10-4-2\u{201d}."
    ));
}

#[test]
fn karpenter_matches_a_pending_pod_by_name_and_namespace() {
    let mut h = karpenter();
    filter(&mut h, KARP, "orders-worker");
    h.get_by_label("3 of 8");
    assert!(row(&h, "orders-worker-6d5-c"));
    clear(&mut h);
    filter(&mut h, KARP, "payments");
    h.get_by_label("1 of 8");
    assert!(row(&h, "fraud-score-1"));
    assert!(shown(&h, "No NodeClaims match \u{201c}payments\u{201d}."));
}

#[test]
fn karpenter_no_match_keeps_the_limit_notice() {
    let mut h = karpenter();
    filter(&mut h, KARP, "zz-nothing");
    h.get_by_label("0 of 8");
    assert!(shown(
        &h,
        "No NodePools, pending pods or NodeClaims match \u{201c}zz-nothing\u{201d}"
    ));
    assert!(shown(
        &h,
        "The list has 8 NodePools, pending pods or NodeClaims"
    ));
    assert!(shown(&h, "NodePool general is at a limit"));
}

#[test]
fn karpenter_never_matches_the_schedulers_words() {
    let mut h = karpenter();
    filter(&mut h, KARP, "insufficient");
    assert!(shown(
        &h,
        "No NodePools, pending pods or NodeClaims match \u{201c}insufficient\u{201d}"
    ));
}

#[test]
fn karpenter_not_installed_has_no_filter() {
    let mut inputs = mock_scaling_inputs();
    inputs.karpenter = ToolRead::NotInstalled {
        crd: "nodepools.karpenter.sh".to_owned(),
    };
    let mut h = karpenter_over(inputs);
    wait_until(&mut h, "the state", |h| {
        shown(h, "Karpenter is not installed on this cluster")
    });
    assert!(h.query_by_label(KARP).is_none());
}

#[test]
fn karpenter_with_no_objects_has_no_filter() {
    let mut inputs = mock_scaling_inputs();
    inputs.pending.clear();
    if let ToolRead::Read(karp) = &mut inputs.karpenter {
        karp.pools.clear();
        karp.claims.clear();
    }
    let mut h = karpenter_over(inputs);
    wait_until(&mut h, "the empty list", |h| shown(h, "NodePool"));
    h.run_steps(3);
    assert!(h.query_by_label(KARP).is_none());
}

// ---------------------------------------------------------------- Secret sync

const ESYNC: &str = "Filter Secret sync objects";

fn object(ns: Option<&str>, name: &str, fields: &Value) -> CustomObject {
    CustomObject {
        namespace: ns.map(str::to_owned),
        name: name.to_owned(),
        resource_version: "8100".to_owned(),
        created: Some(kubecortex_api::fixture_epoch()),
        labels: BTreeMap::new(),
        annotations: BTreeMap::new(),
        fields: fields.as_object().map_or_else(BTreeMap::new, |m| {
            m.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
        }),
        lifecycle: kubecortex_core::ObjectLifecycle::default(),
    }
}

fn ready() -> Value {
    json!({"conditions": [{"type": "Ready", "status": "True", "reason": "Valid"}]})
}

fn store(ns: Option<&str>, name: &str, provider: &str) -> CustomObject {
    object(
        ns,
        name,
        &json!({"spec": {"provider": {provider: {}}}, "status": ready()}),
    )
}

fn external_secret(ns: &str, name: &str, spec: &Value) -> CustomObject {
    object(
        Some(ns),
        name,
        &json!({"spec": spec, "status": {"refreshTime": "2027-01-15T07:50:00Z",
            "conditions": [{"type": "Ready", "status": "True", "reason": "SecretSynced"}]}}),
    )
}

fn esync_objects() -> BTreeMap<(String, String), Vec<Step<CustomObject>>> {
    let key = |plural: &str| ("external-secrets.io".to_owned(), plural.to_owned());
    let live = |rows| vec![Step::Rows(rows, ResultScope::Complete)];
    let secrets = vec![
        external_secret(
            "shop",
            "db-creds",
            &json!({"refreshInterval": "1h",
                "secretStoreRef": {"name": "vault-eu", "kind": "ClusterSecretStore"},
                "target": {"name": "db-credentials"},
                "data": [{"secretKey": "username", "remoteRef": {"key": "shop/db"}},
                         {"secretKey": "password", "remoteRef": {"key": "shop/db"}}]}),
        ),
        external_secret(
            "shop",
            "api-keys",
            &json!({"refreshInterval": "1h",
                "secretStoreRef": {"name": "aws-sm", "kind": "SecretStore"},
                "data": [{"secretKey": "token", "remoteRef": {"key": "shop/api"}}]}),
        ),
        external_secret(
            "web",
            "session-key",
            &json!({"refreshInterval": "1h",
                "secretStoreRef": {"name": "gcp-web", "kind": "SecretStore"},
                "target": {"name": "session-token"},
                "data": [{"secretKey": "value", "remoteRef": {"key": "web/session"}}]}),
        ),
    ];
    let mut map = BTreeMap::new();
    map.insert(
        key("secretstores"),
        live(vec![
            store(Some("shop"), "aws-sm", "aws"),
            store(Some("web"), "gcp-web", "gcpsm"),
        ]),
    );
    map.insert(
        key("clustersecretstores"),
        live(vec![store(None, "vault-eu", "vault")]),
    );
    map.insert(key("externalsecrets"), live(secrets));
    map
}

fn esync_backend(presence: OperatorPresence) -> kubecortex_api::FixtureBackend {
    lab(Scenario {
        delivery: DeliveryScenario {
            presence: Some(vec![OperatorStatus {
                family: OperatorFamily::ExternalSecrets,
                presence,
            }]),
            objects: esync_objects(),
            ..DeliveryScenario::default()
        },
        ..Scenario::default()
    })
}

fn installed() -> OperatorPresence {
    OperatorPresence::Installed {
        served_versions: vec!["v1".to_owned()],
    }
}

fn esync(scope: Option<&str>) -> H {
    let mut h = open(esync_backend(installed()), scope);
    go(&mut h, "Secret sync");
    wait_until(&mut h, "the Secret sync objects", |h| {
        h.query_by_label(ESYNC).is_some() && row(h, "api-keys")
    });
    h
}

#[test]
fn esync_placeholder_names_the_matched_fields_in_each_scope() {
    let h = esync(None);
    assert_eq!(
        placeholder(&h, ESYNC).as_deref(),
        Some("Filter by name, namespace, store or Secret")
    );
    let h = esync(Some("shop"));
    assert_eq!(
        placeholder(&h, ESYNC).as_deref(),
        Some("Filter by name, store or Secret")
    );
}

#[test]
fn esync_matches_the_target_secret_and_says_no_store_matches() {
    let mut h = esync(None);
    filter(&mut h, ESYNC, "db-credentials");
    h.get_by_label("1 of 6");
    assert!(row(&h, "db-creds"));
    assert!(!row(&h, "api-keys"));
    assert!(shown(&h, "No stores match \u{201c}db-credentials\u{201d}."));
}

#[test]
fn esync_matches_a_store_in_both_tables() {
    // db-creds names vault-eu as its store; vault-eu is a store row.
    let mut h = esync(None);
    filter(&mut h, ESYNC, "vault-eu");
    h.get_by_label("2 of 6");
    assert!(row(&h, "db-creds"));
    assert!(row(&h, "vault-eu"));
    assert!(!row(&h, "session-key"));
}

#[test]
fn esync_matches_a_stores_kind_and_provider() {
    let mut h = esync(None);
    filter(&mut h, ESYNC, "clustersecretstore");
    h.get_by_label("1 of 6");
    assert!(row(&h, "vault-eu"));
    assert!(shown(
        &h,
        "No ExternalSecrets match \u{201c}clustersecretstore\u{201d}."
    ));
    clear(&mut h);
    filter(&mut h, ESYNC, "gcpsm");
    h.get_by_label("1 of 6");
    assert!(row(&h, "gcp-web"));
}

#[test]
fn esync_matches_the_namespace_while_the_list_spans_namespaces() {
    // session-key only by its namespace (web); gcp-web by its name and namespace.
    let mut h = esync(None);
    filter(&mut h, ESYNC, "web");
    h.get_by_label("2 of 6");
    assert!(row(&h, "session-key"));
    assert!(row(&h, "gcp-web"));
}

#[test]
fn esync_on_one_namespace_does_not_match_it() {
    // On shop: db-creds, api-keys, aws-sm and vault-eu; no name, store or Secret says "shop".
    let mut h = esync(Some("shop"));
    filter(&mut h, ESYNC, "shop");
    h.get_by_label("0 of 4");
    assert!(shown(
        &h,
        "No ExternalSecrets or stores match \u{201c}shop\u{201d}"
    ));
    assert!(shown(&h, "This is the filter, not an empty namespace."));
}

#[test]
fn esync_never_matches_key_names() {
    let mut h = esync(None);
    for key in ["username", "password"] {
        filter(&mut h, ESYNC, key);
        assert!(
            shown(
                &h,
                &format!("No ExternalSecrets or stores match \u{201c}{key}\u{201d}")
            ),
            "{key} matched a row"
        );
        clear(&mut h);
    }
}

#[test]
fn esync_no_match_keeps_needs_attention() {
    let mut h = esync(None);
    filter(&mut h, ESYNC, "zz-nothing");
    h.get_by_label("0 of 6");
    assert!(shown(&h, "The list has 6 ExternalSecrets or stores"));
    assert!(shown(&h, "Needs attention"));
}

#[test]
fn esync_not_installed_has_no_filter() {
    let presence = OperatorPresence::NotInstalled {
        crd: "externalsecrets.external-secrets.io".to_owned(),
    };
    let mut h = open(esync_backend(presence), None);
    go(&mut h, "Secret sync");
    wait_until(&mut h, "the state", |h| {
        shown(h, "External Secrets is not installed on this cluster")
    });
    assert!(h.query_by_label(ESYNC).is_none());
}

#[test]
fn esync_with_no_objects_has_no_filter() {
    let live = || vec![Step::Rows(Vec::new(), ResultScope::Complete)];
    let mut objects = BTreeMap::new();
    for plural in ["secretstores", "clustersecretstores", "externalsecrets"] {
        objects.insert(
            ("external-secrets.io".to_owned(), plural.to_owned()),
            live(),
        );
    }
    let backend = lab(Scenario {
        delivery: DeliveryScenario {
            presence: Some(vec![OperatorStatus {
                family: OperatorFamily::ExternalSecrets,
                presence: installed(),
            }]),
            objects,
            ..DeliveryScenario::default()
        },
        ..Scenario::default()
    });
    let mut h = open(backend, None);
    go(&mut h, "Secret sync");
    wait_until(&mut h, "the empty list", |h| shown(h, "ExternalSecrets"));
    h.run_steps(3);
    assert!(h.query_by_label(ESYNC).is_none());
}
