//! Wave 11 Secret sync against a real cluster. Expected values are derived from
//! `e2e/scenario/22-esync-crds.yaml` and `23-esync.yaml` (hand-written minimal External Secrets
//! CRDs and objects; no operator runs) and the external-secrets.io API pages read 2026-11-30.
//! Status is written by the test through the status subresource, standing in for a controller
//! (controller effects stay `pending`, decision P3).

use kubecortex_core::esync::{EsoVersion, EsyncState, EsyncView, KeyNames, Link, Ownership, SyncedBy};
use kubecortex_core::{QueryResult, esync::Listed};
use kubecortex_e2e::scenario::{ESYNC, ESYNC_CANARY};
use kubecortex_e2e::{Harness, await_ticket, text_of};

fn view(h: &Harness) -> EsyncView {
    match await_ticket(h.api.esync(&h.context, Harness::ns(ESYNC))) {
        QueryResult::Value(s) => match s.value {
            EsyncState::Installed(v) => *v,
            other => panic!("expected installed: {other:?}"),
        },
        other => panic!("expected a value: {other:?}"),
    }
}

fn items<T: Clone>(l: &Listed<Vec<T>>) -> Vec<T> {
    match l {
        Listed::Items(i) => i.clone(),
        Listed::Unavailable { reason } => panic!("unavailable: {reason}"),
    }
}

#[test]
fn the_list_reads_the_store_and_both_external_secrets_at_v1() {
    // derived: 22-esync-crds.yaml serves v1 only; 23-esync.yaml has one SecretStore (vault) and
    // two ExternalSecrets, db-creds (spec.data with keys username and password) and all-keys
    // (spec.dataFrom, so its key names are unsupported, never guessed).
    let h = Harness::connect();
    let v = view(&h);
    assert_eq!(v.version, EsoVersion::V1);
    assert_eq!(items(&v.stores).len(), 1);
    let es = items(&v.external_secrets);
    let by = |n: &str| es.iter().find(|e| e.name == n).expect("listed");
    assert_eq!(
        by("db-creds").keys,
        KeyNames::Known(vec!["password".into(), "username".into()])
    );
    assert!(matches!(by("all-keys").keys, KeyNames::Unsupported { .. }));
}

#[test]
fn the_trace_reaches_the_secret_and_the_pod_that_uses_it() {
    // derived: db-creds writes target Secret db-credentials (spec.target.name), which exists in
    // the namespace without an ownerReference (no controller ran), and pod esync-user reads it
    // through env secretKeyRef. No pod uses the Secret any other way.
    let h = Harness::connect();
    let trace = view(&h).trace(ESYNC, "db-creds").expect("traced");
    let Link::Established { node, .. } = &trace.secret else {
        panic!("secret link: {:?}", trace.secret);
    };
    assert_eq!(node.name, "db-credentials");
    assert_eq!(node.ownership, Ownership::Unowned);
    let Link::Established { node: pods, .. } = &trace.pods else {
        panic!("pods link: {:?}", trace.pods);
    };
    assert_eq!(pods.len(), 1);
    assert_eq!(pods[0].pod, "esync-user");
}

#[test]
fn a_secret_nothing_owns_is_not_synced_by_an_owner_reference() {
    // derived: db-credentials has no ownerReferences, and db-creds does name it as its target,
    // so the mark is Targeted (not Owner, which needs the reference).
    let h = Harness::connect();
    let result = await_ticket(h.api.secret_synced_by(&h.context, ESYNC, "db-credentials"));
    let QueryResult::Value(s) = result else {
        panic!("expected a value: {result:?}");
    };
    assert_eq!(
        s.value,
        SyncedBy::Targeted {
            external_secret: "db-creds".into()
        }
    );
}

#[test]
fn no_secret_value_appears_in_anything_the_engine_returns() {
    // derived: rule D7. The Secret db-credentials holds the canary; the state, a trace and the
    // synced-by mark are printed with Debug and must not contain it.
    let h = Harness::connect();
    let v = view(&h);
    let trace = v.trace(ESYNC, "db-creds");
    let mark = await_ticket(h.api.secret_synced_by(&h.context, ESYNC, "db-credentials"));
    let shown = format!("{v:?} {trace:?} {mark:?}");
    assert!(
        !shown.contains(ESYNC_CANARY) && !shown.contains("svc_esync"),
        "a value leaked"
    );
}

#[test]
fn force_sync_writes_only_the_annotation_and_a_stale_version_is_refused() {
    // derived: the documented force sync is the annotation force-sync=<unix seconds> on the
    // ExternalSecret (external-secrets.io FAQ, 2026-11-30). The patch binds to the shown
    // resourceVersion (rule A5): after kubectl changes the object, the dry run is rejected.
    let h = Harness::connect();
    let v = view(&h);
    let force = h.api.force_sync_of(&v, ESYNC, "all-keys").expect("found");
    let out = h.kubectl(&[
        "-n",
        ESYNC,
        "label",
        "externalsecret",
        "all-keys",
        "kubecortex-e2e-moved=1",
        "--overwrite",
    ]);
    assert!(out.status.success(), "{}", text_of(&out));
    let plan =
        await_ticket(h.api.prepare_force_sync(&h.context, &force)).expect("dry run answered");
    assert!(
        matches!(plan.dry_run(), kubecortex_core::DryRun::Rejected(_)),
        "{:?}",
        plan.dry_run()
    );
    let ann = h.kubectl(&[
        "-n",
        ESYNC,
        "get",
        "externalsecret",
        "all-keys",
        "-o",
        "jsonpath={.metadata.annotations}",
    ]);
    assert!(!text_of(&ann).contains("force-sync"), "nothing was written");
}
