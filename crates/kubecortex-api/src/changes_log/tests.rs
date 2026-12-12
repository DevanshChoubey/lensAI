//! The recorder over hand-written objects. Provenance: `derived` from the Kubernetes
//! server-side-apply docs (managedFields entries name a `manager` and a `fieldsV1` set whose keys
//! are `f:<field>` and `k:{"name":"<item>"}` for keyed list items, an empty object marking an
//! owned field; <https://kubernetes.io/docs/reference/using-api/server-side-apply/>, read
//! 2026-12-09) and from the mock's History states (design/mock/NOTES.md, "Feature gaps"). Names
//! are fictional.

#![allow(clippy::doc_markdown, reason = "provenance text quotes field names")]

use super::{ChangeKind, ChangeRecorder, diff, manager_of};
use kubecortex_core::{ContextId, ObjectRef, ResourceKind};
use serde_json::json;
use std::time::{Duration, UNIX_EPOCH};

fn of(kind: ResourceKind, name: &str) -> ObjectRef {
    ObjectRef {
        context: ContextId("c".to_owned()),
        namespace: Some("payments".to_owned()),
        kind,
        name: name.to_owned(),
    }
}

fn dep(replicas: i64, image: &str, ready: i64) -> serde_json::Value {
    json!({"metadata": {"managedFields": [
        {"manager": "helm", "operation": "Update", "time": "2026-12-09T13:14:00Z",
         "fieldsV1": {"f:spec": {"f:replicas": {}, "f:template": {"f:spec": {"f:containers":
            {"k:{\"name\":\"api\"}": {"f:image": {}}}}}}}},
        {"manager": "kube-controller-manager", "operation": "Update", "subresource": "status",
         "time": "2026-12-09T13:40:05Z", "fieldsV1": {"f:status": {"f:readyReplicas": {}}}}]},
     "spec": {"replicas": replicas, "template": {"spec": {"containers": [{"name": "api", "image": image}]}}},
     "status": {"readyReplicas": ready}})
}

fn t(s: u64) -> std::time::SystemTime {
    UNIX_EPOCH + Duration::from_secs(s)
}

#[test]
fn a_changed_replica_count_and_image_are_two_lines_named_by_path_with_the_list_item_by_name() {
    let (spec, status) = diff(&dep(1, "r/api:1", 1), &dep(2, "r/api:2", 1));
    let paths: Vec<&str> = spec.iter().map(|l| l.path.as_str()).collect();
    assert_eq!(
        paths,
        ["spec.replicas", "spec.template.spec.containers[api].image"]
    );
    assert_eq!(spec[0].before.as_deref(), Some("1"));
    assert_eq!(spec[0].after.as_deref(), Some("2"));
    assert_eq!(status, Vec::new());
}

#[test]
fn the_manager_is_the_entry_whose_fields_cover_every_changed_path_and_none_when_no_entry_does() {
    let new = dep(2, "r/api:2", 2);
    let (spec, status) = diff(&dep(1, "r/api:1", 1), &new);
    assert_eq!(manager_of(&new, &spec).as_deref(), Some("helm"));
    assert_eq!(
        manager_of(&new, &status).as_deref(),
        Some("kube-controller-manager")
    );
    // A path no entry owns: not recorded, never a guess.
    let other = json!({"spec": {"paused": true}});
    let (s, _) = diff(&json!({"spec": {}}), &other);
    assert_eq!(manager_of(&new, &s), None);
}

#[test]
fn the_first_look_records_nothing_a_change_is_a_row_and_a_new_object_is_not_a_change() {
    let ctx = ContextId("c".to_owned());
    let mut r = ChangeRecorder::default();
    let d = of(ResourceKind::Deployment, "api");
    assert!(
        r.history(&d).is_none(),
        "before the recorder started nothing is known"
    );
    r.observe(
        &ctx,
        t(100),
        &[ResourceKind::Deployment],
        vec![(d.clone(), dep(1, "r/api:1", 1))],
    );
    let h = r.history(&d).expect("started");
    assert_eq!(h.started, t(100));
    assert_eq!(h.rows, Vec::new());
    r.observe(
        &ctx,
        t(160),
        &[ResourceKind::Deployment],
        vec![
            (d.clone(), dep(2, "r/api:1", 2)),
            (of(ResourceKind::Deployment, "late"), dep(1, "r/x:1", 1)),
        ],
    );
    let rows = r.history(&d).expect("started").rows;
    assert_eq!(rows.len(), 2);
    // Newest first, status then spec pushed in one pass: both at 160.
    assert!(
        rows.iter()
            .any(|x| x.kind == ChangeKind::Spec && x.by.as_deref() == Some("helm"))
    );
    assert!(rows.iter().any(|x| x.kind == ChangeKind::Status));
    assert_eq!(
        r.history(&of(ResourceKind::Deployment, "late"))
            .expect("started")
            .rows,
        Vec::new()
    );
}

#[test]
fn a_value_under_a_credential_name_is_hidden_and_a_secret_is_never_kept() {
    let (spec, _) = diff(
        &json!({"spec": {"env": [{"name": "DB_PASSWORD", "value": "a"}]}}),
        &json!({"spec": {"env": [{"name": "DB_PASSWORD", "value": "b"}]}}),
    );
    // The path names the env var, so the value is hidden.
    assert_eq!(spec[0].after.as_deref(), Some("(hidden)"));
    let ctx = ContextId("c".to_owned());
    let mut r = ChangeRecorder::default();
    let s = of(ResourceKind::Secret, "db");
    r.observe(
        &ctx,
        t(1),
        &[ResourceKind::Secret],
        vec![(s.clone(), json!({"spec": {"x": 1}}))],
    );
    r.observe(
        &ctx,
        t(2),
        &[ResourceKind::Secret],
        vec![(s.clone(), json!({"spec": {"x": 2}}))],
    );
    assert_eq!(r.history(&s).expect("started").rows, Vec::new());
}

#[test]
fn history_is_bounded_per_object_and_a_warning_event_is_recorded_once() {
    let ctx = ContextId("c".to_owned());
    let mut r = ChangeRecorder::default();
    let d = of(ResourceKind::Deployment, "api");
    for i in 0..150 {
        r.observe(
            &ctx,
            t(i),
            &[ResourceKind::Deployment],
            vec![(d.clone(), dep(i64::try_from(i).unwrap_or(0), "r/api:1", 1))],
        );
    }
    assert_eq!(
        r.history(&d).expect("started").rows.len(),
        super::PER_OBJECT
    );
    let w = vec![(
        d.clone(),
        "uid-1".to_owned(),
        "BackOff".to_owned(),
        "restarting".to_owned(),
        t(400),
    )];
    r.observe_warnings(&ctx, t(500), w.clone());
    r.observe_warnings(&ctx, t(501), w);
    let rows = r.history(&d).expect("started").rows;
    assert_eq!(
        rows.iter()
            .filter(|x| x.kind == ChangeKind::Warning)
            .count(),
        1
    );
}

#[test]
fn spec_changes_become_wave_32_change_events_oldest_first() {
    let ctx = ContextId("c".to_owned());
    let mut r = ChangeRecorder::default();
    assert!(r.spec_changes(&ctx).is_none());
    let d = of(ResourceKind::Deployment, "api");
    r.observe(
        &ctx,
        t(1),
        &[ResourceKind::Deployment],
        vec![(d.clone(), dep(1, "r/api:1", 1))],
    );
    r.observe(
        &ctx,
        t(9),
        &[ResourceKind::Deployment],
        vec![(d.clone(), dep(3, "r/api:1", 1))],
    );
    let c = r.spec_changes(&ctx).expect("started");
    assert_eq!(c.len(), 1);
    assert_eq!(c[0].at, t(9));
    assert_eq!(c[0].subject, d);
}

#[test]
fn a_secret_handed_to_observe_is_neither_kept_nor_shown_and_its_changes_come_from_key_sizes() {
    // derived (Decision 2, rule D7): a full Secret object (values included) given to `observe`
    // is skipped; nothing of it reaches the recorder's Debug, its rows or the fresh changes.
    // Secret changes are recorded from key names and sizes (`observe_secrets`).
    const SENTINEL: &str = "SENTINEL-hunter2-xyzzy";
    const SENTINEL_B64: &str = "U0VOVElORUwtaHVudGVyMi14eXp6eQ==";
    let secret = |size_note: &str| {
        json!({"metadata": {"name": "orders-queue"},
               "data": {"password": SENTINEL_B64, "note": size_note},
               "stringData": {"password": SENTINEL},
               "spec": {"password": SENTINEL}, "status": {"token": SENTINEL}})
    };
    let mut r = ChangeRecorder::default();
    let c = ContextId("c".to_owned());
    r.observe(
        &c,
        t(1),
        &[ResourceKind::Secret],
        vec![(of(ResourceKind::Secret, "orders-queue"), secret("a"))],
    );
    r.observe(
        &c,
        t(2),
        &[ResourceKind::Secret],
        vec![(of(ResourceKind::Secret, "orders-queue"), secret("b"))],
    );
    assert_eq!(r.take_fresh(&c), Vec::new());
    let shown = format!("{r:?}");
    assert!(
        !shown.contains(SENTINEL) && !shown.contains(SENTINEL_B64),
        "{shown}"
    );
    // From sizes: password 24 -> 32 bytes and a new key.
    let row = |keys: &[(&str, u64)]| kubecortex_core::SecretRow {
        name: "orders-queue".to_owned(),
        namespace: "payments".to_owned(),
        type_: "Opaque".to_owned(),
        keys: keys
            .iter()
            .map(|(n, b)| kubecortex_core::SecretKey {
                name: (*n).to_owned(),
                bytes: *b,
            })
            .collect(),
        created: None,
    };
    r.observe_secrets(&c, t(3), &[row(&[("password", 24)])]);
    assert_eq!(
        r.take_fresh(&c),
        Vec::new(),
        "the first read only starts the record"
    );
    r.observe_secrets(&c, t(4), &[row(&[("password", 32), ("vhost", 8)])]);
    let fresh = r.take_fresh(&c);
    assert_eq!(fresh.len(), 1);
    assert_eq!(
        fresh[0].what,
        "key password changed size, key vhost added (values are not stored)"
    );
    assert_eq!(fresh[0].by, None);
    // Equal sizes are not a change this read can see.
    r.observe_secrets(&c, t(5), &[row(&[("password", 32), ("vhost", 8)])]);
    assert_eq!(r.take_fresh(&c), Vec::new());
}

#[test]
fn a_config_map_data_change_is_a_spec_change_and_a_credential_named_key_is_hidden() {
    // derived: the mock's `cm-spec` row (data key CART_BATCH_SIZE "25" to "50"); a key whose name
    // says password/token/secret is masked like any credential path (D7).
    let cm = |batch: &str, pw: &str| json!({"metadata": {}, "data": {"CART_BATCH_SIZE": batch, "DB_PASSWORD": pw}});
    let (spec, status) = diff(&cm("25", "one"), &cm("50", "two"));
    assert_eq!(status, Vec::new());
    let lines: Vec<(&str, Option<&str>, Option<&str>)> = spec
        .iter()
        .map(|l| (l.path.as_str(), l.before.as_deref(), l.after.as_deref()))
        .collect();
    assert_eq!(
        lines,
        [
            ("data.CART_BATCH_SIZE", Some("25"), Some("50")),
            ("data.DB_PASSWORD", Some("(hidden)"), Some("(hidden)")),
        ]
    );
}
