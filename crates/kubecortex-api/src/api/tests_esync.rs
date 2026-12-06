//! Wave 11 Secret sync through `Api` over the fixture backend (rules A1, A3, A4, A5, D7). The
//! fixture's cluster data is invented; each expectation carries its own derivation from the
//! external-secrets.io API pages (read 2026-11-30) or from the fixture data above it. The
//! controller's reaction to a force sync is `pending` (decision P3).
#![cfg(feature = "fixtures")]

use super::Api;
use super::test_support_free::{api_over, wait_ticket};
use crate::{Confirmation, FixtureBackend};
use kubecortex_core::esync::{
    CreationPolicy, DataEntry, EsoKind, EsoVersion, EsyncState, EsyncView, ExternalSecretForm,
    KeyNames, Link, Listed, Ownership, PolicyChoice, RefreshState, SyncedBy, Why,
};
use kubecortex_core::{
    ActionOutcome, ContextId, DryRun, GatedPatchTarget, NamespaceScope, QueryResult,
};
use serde_json::json;
use std::sync::Arc;
use std::time::Duration;

fn setup() -> (Api, Arc<FixtureBackend>) {
    let backend = Arc::new(FixtureBackend::demo_dropping_after(Duration::from_hours(1)));
    (api_over(backend.clone()), backend)
}

fn ctx(name: &str) -> ContextId {
    ContextId(name.to_owned())
}

fn state(api: &Api, context: &str) -> EsyncState {
    let result = wait_ticket(api.esync(&ctx(context), NamespaceScope::All));
    let QueryResult::Value(s) = result else {
        panic!("expected a state: {result:?}");
    };
    s.value
}

fn view(api: &Api) -> EsyncView {
    match state(api, "staging-eu") {
        EsyncState::Installed(view) => *view,
        other @ (EsyncState::NotInstalled { .. }
        | EsyncState::NotReadable { .. }
        | EsyncState::UnsupportedVersion { .. }) => panic!("expected installed: {other:?}"),
    }
}

fn items<T: Clone>(list: &Listed<Vec<T>>) -> Vec<T> {
    match list {
        Listed::Items(items) => items.clone(),
        Listed::Unavailable { reason } => panic!("list unavailable: {reason}"),
    }
}

#[test]
fn the_list_has_stores_and_external_secrets_with_state() {
    // derived: fixture data in esync_demo.rs. db-creds refreshed 10 min before the fixed clock
    // with a 1h interval is fresh; stale-token 3h before with 15m is stale (age > interval,
    // ExternalSecret API page: refreshInterval is how often the controller refreshes).
    let v = view(&setup().0);
    assert_eq!(v.version, EsoVersion::V1);
    assert_eq!(items(&v.stores).len(), 1);
    assert_eq!(items(&v.cluster_stores).len(), 1);
    let es = items(&v.external_secrets);
    let by = |n: &str| es.iter().find(|e| e.name == n).unwrap();
    assert!(matches!(by("db-creds").refresh, RefreshState::Fresh { .. }));
    assert!(matches!(
        by("stale-token").refresh,
        RefreshState::Stale { age, interval }
            if age == Duration::from_hours(3) && interval == Duration::from_mins(15)
    ));
    assert_eq!(by("db-creds").creation_policy, CreationPolicy::Owner);
}

#[test]
fn keys_are_names_and_unsupported_for_data_from() {
    // derived: spec.data[].secretKey names a key; spec.dataFrom extracts all values, so the
    // names are unknowable without reading data (ExternalSecret API page, 2026-11-30).
    let v = view(&setup().0);
    let es = items(&v.external_secrets);
    let by = |n: &str| es.iter().find(|e| e.name == n).unwrap();
    assert_eq!(
        by("db-creds").keys,
        KeyNames::Known(vec!["password".into(), "username".into()])
    );
    assert!(matches!(by("api-keys").keys, KeyNames::Unsupported { .. }));
}

#[test]
fn attention_names_the_unready_store_and_the_stale_secret() {
    // derived: aws-sm is Ready=False and is named by one ExternalSecret (api-keys); stale-token
    // is past its interval.
    let v = view(&setup().0);
    assert!(v.attention.iter().any(|a| a.name == "aws-sm"
        && a.kind == EsoKind::SecretStore
        && matches!(&a.why, Why::NotReady { users: 1, .. })));
    assert!(
        v.attention
            .iter()
            .any(|a| a.name == "stale-token" && matches!(a.why, Why::Stale { .. }))
    );
}

#[test]
fn the_trace_walks_store_secret_and_pods_each_with_its_source_field() {
    // derived: db-creds names ClusterSecretStore vault-eu in spec.secretStoreRef, writes Secret
    // db-credentials (spec.target.name), which carries an ownerReference to it, and pod
    // checkout-api-5d8f-2 reads it through env secretKeyRef.
    let v = view(&setup().0);
    let trace = v.trace("shop", "db-creds").unwrap();
    assert!(matches!(&trace.store, Link::Established { node, source }
        if node.name == "vault-eu" && source.contains("secretStoreRef")));
    let Link::Established { node, source } = &trace.secret else {
        panic!("secret link: {:?}", trace.secret);
    };
    assert_eq!(node.name, "db-credentials");
    assert!(source.contains("spec.target.name"));
    assert_eq!(node.ownership, Ownership::ThisExternalSecret);
    let Link::Established { node: pods, .. } = &trace.pods else {
        panic!("pods link: {:?}", trace.pods);
    };
    assert_eq!(pods.len(), 1);
    assert_eq!(pods[0].pod, "checkout-api-5d8f-2");
}

#[test]
fn synced_by_is_owner_not_synced_or_unknown() {
    // derived: ownerReference to the ExternalSecret -> Owner; a Secret nothing names -> NotSynced.
    let (api, _) = setup();
    let by = |name: &str| {
        let QueryResult::Value(s) =
            wait_ticket(api.secret_synced_by(&ctx("staging-eu"), "shop", name))
        else {
            panic!("expected a value");
        };
        s.value
    };
    assert_eq!(
        by("db-credentials"),
        SyncedBy::Owner {
            external_secret: "db-creds".into()
        }
    );
    assert_eq!(by("hand-made"), SyncedBy::NotSynced);
}

#[test]
fn not_installed_and_v1beta1_fallback() {
    // derived: kind-dev has no CRD; prod-payments serves v1beta1 only, so the app reads and
    // writes v1beta1 and shows it (wave-11.md: v1 falling back to v1beta1).
    let (api, _) = setup();
    assert!(matches!(
        state(&api, "kind-dev"),
        EsyncState::NotInstalled { .. }
    ));
    let EsyncState::Installed(v) = state(&api, "prod-payments") else {
        panic!("expected installed");
    };
    assert_eq!(v.version, EsoVersion::V1beta1);
    assert_eq!(v.served_versions, vec!["v1beta1".to_owned()]);
}

#[test]
fn a_context_without_a_script_is_unsupported_not_empty() {
    // derived: rule A1.
    let (api, _) = setup();
    let result = wait_ticket(api.esync(&ctx("edge-lab"), NamespaceScope::All));
    assert!(
        matches!(result, QueryResult::Unsupported { .. }),
        "{result:?}"
    );
}

fn target_of(name: &str, rv: &str) -> (GatedPatchTarget, String) {
    (
        GatedPatchTarget {
            context: ctx("staging-eu"),
            group: "external-secrets.io".into(),
            version: "v1".into(),
            kind: "ExternalSecret".into(),
            plural: "externalsecrets".into(),
            namespace: Some("shop".into()),
            name: name.into(),
        },
        rv.into(),
    )
}

#[test]
fn force_sync_patches_only_the_annotation_bound_to_the_shown_version() {
    // derived: the documented force sync is the annotation force-sync=$(date +%s)
    // (external-secrets.io FAQ, 2026-11-30). The fixed clock reads 500000 h = 1800000000 s.
    let (api, backend) = setup();
    let v = view(&api);
    let force = api.force_sync_of(&v, "shop", "db-creds").unwrap();
    assert_eq!(force.resource_version, "6101");
    assert_eq!(
        force.patch,
        json!({"metadata": {"annotations": {"force-sync": "1800000000"}}})
    );
    let plan = wait_ticket(api.prepare_force_sync(&ctx("staging-eu"), &force)).unwrap();
    assert!(matches!(plan.dry_run(), DryRun::Accepted { .. }));
    assert!(plan.controller_dependent());
    let outcome = wait_ticket(api.confirm_merge_patch(plan, Confirmation::default()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    let applied = backend.applied_patches();
    assert_eq!(applied.len(), 1);
    assert_eq!(applied[0].resource_version, "6101");
}

#[test]
fn force_sync_of_a_changed_object_is_a_conflict_and_changes_nothing() {
    // derived: rule A5, resourceVersion bound; another writer moved the object.
    let (api, backend) = setup();
    let v = view(&api);
    let force = api.force_sync_of(&v, "shop", "db-creds").unwrap();
    backend.move_object(&target_of("db-creds", "").0, "6999");
    let plan = wait_ticket(api.prepare_force_sync(&ctx("staging-eu"), &force)).unwrap();
    assert!(
        matches!(plan.dry_run(), DryRun::Rejected(_)),
        "{:?}",
        plan.dry_run()
    );
    assert_eq!(backend.applied_patches().len(), 0);
}

fn form(name: &str) -> ExternalSecretForm {
    ExternalSecretForm {
        version: EsoVersion::V1,
        namespace: "shop".into(),
        name: name.into(),
        store_kind: EsoKind::ClusterSecretStore,
        store_name: "vault-eu".into(),
        refresh_interval: "1h".into(),
        target_name: None,
        creation_policy: PolicyChoice::Owner,
        data: vec![DataEntry {
            secret_key: "token".into(),
            remote_key: "shop/new".into(),
            property: None,
        }],
    }
}

#[test]
fn create_from_template_dry_runs_then_creates_through_the_gate() {
    // derived: rule A4: dry run first, then the real create; the object sent is the form's
    // manifest, and what is created is recorded by the fixture.
    let (api, backend) = setup();
    let plan =
        wait_ticket(api.prepare_esync_create(&ctx("staging-eu"), &form("new-token"))).unwrap();
    assert!(matches!(plan.dry_run(), DryRun::Accepted { .. }));
    assert!(plan.yaml().contains("kind: ExternalSecret"));
    assert_eq!(
        backend.created_external_secrets(&ctx("staging-eu")).len(),
        0
    );
    let outcome = wait_ticket(api.confirm_esync_create(plan, Confirmation::default()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    let created = backend.created_external_secrets(&ctx("staging-eu"));
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].body["kind"], json!("ExternalSecret"));
    assert_eq!(created[0].body["metadata"]["name"], json!("new-token"));
}

#[test]
fn creating_over_an_existing_external_secret_is_rejected_by_the_dry_run() {
    // derived: db-creds exists in the fixture; a create of it must not overwrite.
    let (api, backend) = setup();
    let plan =
        wait_ticket(api.prepare_esync_create(&ctx("staging-eu"), &form("db-creds"))).unwrap();
    assert!(matches!(plan.dry_run(), DryRun::Rejected(_)));
    let outcome = wait_ticket(api.confirm_esync_create(plan, Confirmation::default()));
    assert!(
        !matches!(outcome, ActionOutcome::Done { .. }),
        "{outcome:?}"
    );
    assert_eq!(
        backend.created_external_secrets(&ctx("staging-eu")).len(),
        0
    );
}

#[test]
fn an_incomplete_form_never_reaches_the_backend() {
    // derived: a form with an empty store name is a problem listed by the engine.
    let (api, backend) = setup();
    let mut bad = form("x");
    bad.store_name = String::new();
    let result = wait_ticket(api.prepare_esync_create(&ctx("staging-eu"), &bad));
    assert!(result.is_err());
    assert_eq!(
        backend.created_external_secrets(&ctx("staging-eu")).len(),
        0
    );
}

#[test]
fn a_protected_context_needs_the_typed_name_and_cancels_without_it() {
    // derived: rules A4/A5 for protected contexts; the same gate as every action.
    let (api, backend) = setup();
    api.set_protected(&ctx("staging-eu"), true).unwrap();
    // provenance: A11 (owner decision 2026-11-30, rule A11 in docs/engineering-rules.md). Was: a plan, cancelled at confirm without the typed name; now a
    // create on production is refused at prepare, before the dry run.
    let error =
        wait_ticket(api.prepare_esync_create(&ctx("staging-eu"), &form("new-token"))).unwrap_err();
    assert!(error.message.contains("A11"), "{}", error.message);
    assert_eq!(
        backend.created_external_secrets(&ctx("staging-eu")).len(),
        0
    );
}
