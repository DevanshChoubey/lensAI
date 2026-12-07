//! Wave 30: the owned-object walk under an Application's declared resources.
//!
//! provenance (derived; read 2026-12-07):
//! - kubernetes.io/docs/concepts/overview/working-with-objects/owners-dependents/: "A namespaced
//!   owner must exist in the same namespace as the dependent"; "Cross-namespace owner references
//!   are disallowed by design". So the walk reads one namespace, and matches an owner by kind and
//!   name there.
//! - The Wave 29 mock (`design/mock/index.html`, owner approved 2026-12-06): `w29TreeArgo` draws
//!   Deployment → `ReplicaSet` → Pod and `CronJob` → Job → Pod under the declared resources;
//!   `w29Visible` keeps a node in Workloads when it and every node above it are of `W29_WL`
//!   (Deployment, `StatefulSet`, `DaemonSet`, `ReplicaSet`, `CronJob`, Job, Pod).
//!
//! `pending`: that `server: https://kubernetes.default.svc` and `name: in-cluster` both name the
//! cluster Argo CD runs in. argo-cd.readthedocs.io (declarative-setup, cluster-management, read
//! 2026-12-07) uses each form in examples but no page read states that they are the same
//! cluster; it is recalled, and needs a live check.

use super::json::tests::object;
use super::*;
use crate::operators::OwnerMark;
use serde_json::json;

fn owned(kind: OwnedKind, ns: &str, name: &str, owner: (&str, &str)) -> OwnedObject {
    let mut o = object(ns, name, "1", json!({"status": {"phase": "Running"}}));
    o.lifecycle.owners = vec![OwnerMark {
        kind: owner.0.to_owned(),
        name: owner.1.to_owned(),
    }];
    OwnedObject::from_object(kind, &o)
}

fn declared(kind: &str, ns: &str, name: &str) -> ArgoResource {
    ArgoAppDetail::from_object(&object(
        "argocd",
        "a",
        "1",
        json!({"status": {"resources": [{"kind": kind, "namespace": ns, "name": name,
                                         "version": "v1", "status": "Synced"}]}}),
    ))
    .resources
    .into_iter()
    .next()
    .expect("one declared resource")
}

fn shape(tree: &OwnedTree) -> Vec<(usize, &str)> {
    tree.nodes
        .iter()
        .map(|n| (n.depth, n.name.as_str()))
        .collect()
}

#[test]
fn a_deployment_owns_its_replicasets_and_their_pods_in_pre_order() {
    let rs = [
        owned(
            OwnedKind::ReplicaSet,
            "shop",
            "api-new",
            ("Deployment", "api"),
        ),
        owned(
            OwnedKind::ReplicaSet,
            "shop",
            "api-old",
            ("Deployment", "api"),
        ),
    ];
    let pods = [
        owned(
            OwnedKind::Pod,
            "shop",
            "api-new-b",
            ("ReplicaSet", "api-new"),
        ),
        owned(
            OwnedKind::Pod,
            "shop",
            "api-new-a",
            ("ReplicaSet", "api-new"),
        ),
        owned(
            OwnedKind::Pod,
            "shop",
            "api-old-a",
            ("ReplicaSet", "api-old"),
        ),
        // Another namespace: never this Deployment's (owners share the namespace).
        owned(
            OwnedKind::Pod,
            "other",
            "api-new-z",
            ("ReplicaSet", "api-new"),
        ),
    ];
    let tree = owned_tree(
        &[declared("Deployment", "shop", "api")],
        "shop",
        &[
            (OwnedKind::ReplicaSet, KindRead::Rows(&rs)),
            (OwnedKind::Job, KindRead::Rows(&[])),
            (OwnedKind::Pod, KindRead::Rows(&pods)),
        ],
    );
    assert_eq!(
        shape(&tree),
        vec![
            (1, "api-new"),
            (2, "api-new-a"),
            (2, "api-new-b"),
            (1, "api-old"),
            (2, "api-old-a"),
        ]
    );
    assert_eq!(tree.not_read, Vec::<OwnedKind>::new());
    assert_eq!(
        tree.nodes.first().map(|n| n.root.as_str()),
        Some("Deployment/shop/api")
    );
    assert_eq!(
        tree.nodes.get(1).map(|n| n.parent.as_str()),
        Some("ReplicaSet/shop/api-new")
    );
    assert_eq!(
        tree.nodes.get(1).and_then(|n| n.phase.as_deref()),
        Some("Running")
    );
}

#[test]
fn a_kind_not_read_is_named_and_the_rest_still_drawn() {
    let jobs = [owned(
        OwnedKind::Job,
        "shop",
        "settle-1",
        ("CronJob", "settle"),
    )];
    let tree = owned_tree(
        &[declared("CronJob", "shop", "settle")],
        "shop",
        &[
            (OwnedKind::ReplicaSet, KindRead::Rows(&[])),
            (OwnedKind::Job, KindRead::Rows(&jobs)),
            (OwnedKind::Pod, KindRead::NotRead),
        ],
    );
    assert_eq!(shape(&tree), vec![(1, "settle-1")]);
    assert_eq!(tree.not_read, vec![OwnedKind::Pod]);
}

#[test]
fn a_loop_of_owners_is_drawn_once_and_the_depth_is_bounded() {
    // A malformed chain: a and b own each other under the Deployment. Each is drawn once.
    let rs = [
        owned(OwnedKind::ReplicaSet, "shop", "a", ("Deployment", "api")),
        owned(OwnedKind::ReplicaSet, "shop", "b", ("ReplicaSet", "a")),
    ];
    let mut looped = owned(OwnedKind::ReplicaSet, "shop", "a2", ("ReplicaSet", "b"));
    looped.owners.push(OwnerMark {
        kind: "ReplicaSet".into(),
        name: "a2".into(),
    });
    let deeper = owned(OwnedKind::ReplicaSet, "shop", "c", ("ReplicaSet", "a2"));
    let all = [rs[0].clone(), rs[1].clone(), looped, deeper];
    let tree = owned_tree(
        &[declared("Deployment", "shop", "api")],
        "shop",
        &[(OwnedKind::ReplicaSet, KindRead::Rows(&all))],
    );
    // a (1), b (2), a2 (3); c would be at 4, past OWNED_DEPTH (3).
    assert_eq!(shape(&tree), vec![(1, "a"), (2, "b"), (3, "a2")]);
    assert!(tree.too_deep);
    // Jobs and Pods were not handed over: named, not empty.
    assert_eq!(tree.not_read, vec![OwnedKind::Job, OwnedKind::Pod]);
}

#[test]
fn the_walk_stops_at_the_cap_and_counts_what_it_left_out() {
    let pods: Vec<OwnedObject> = (0..OWNED_CAP + 3)
        .map(|i| {
            owned(
                OwnedKind::Pod,
                "shop",
                &format!("p{i:04}"),
                ("StatefulSet", "db"),
            )
        })
        .collect();
    let tree = owned_tree(
        &[declared("StatefulSet", "shop", "db")],
        "shop",
        &[
            (OwnedKind::ReplicaSet, KindRead::Rows(&[])),
            (OwnedKind::Job, KindRead::Rows(&[])),
            (OwnedKind::Pod, KindRead::Rows(&pods)),
        ],
    );
    assert_eq!(tree.nodes.len(), OWNED_CAP);
    assert_eq!(tree.cut, 3);
}

#[test]
fn declared_resources_elsewhere_are_counted_not_walked() {
    let tree = owned_tree(
        &[
            declared("Deployment", "shop", "api"),
            declared("Deployment", "billing", "invoices"),
        ],
        "shop",
        &[],
    );
    assert_eq!(tree.outside, 1);
}

#[test]
fn only_an_application_on_this_cluster_with_a_namespace_is_walked() {
    let here = |server: Option<&str>, name: Option<&str>, ns: Option<&str>| ArgoDestination {
        server: server.map(str::to_owned),
        name: name.map(str::to_owned),
        namespace: ns.map(str::to_owned),
    };
    assert_eq!(
        owned_scope(&here(
            Some("https://kubernetes.default.svc"),
            None,
            Some("shop")
        )),
        Ok("shop".to_owned())
    );
    assert_eq!(
        owned_scope(&here(None, Some("in-cluster"), Some("shop"))),
        Ok("shop".to_owned())
    );
    assert_eq!(
        owned_scope(&here(
            Some("https://k8s-east.example.com"),
            None,
            Some("shop")
        )),
        Err(OwnedRefusal::OtherCluster(
            "https://k8s-east.example.com".to_owned()
        ))
    );
    assert_eq!(
        owned_scope(&here(Some("https://kubernetes.default.svc"), None, None)),
        Err(OwnedRefusal::NoNamespace)
    );
}

#[test]
fn workloads_are_the_mocks_kinds() {
    for kind in [
        "Deployment",
        "StatefulSet",
        "DaemonSet",
        "ReplicaSet",
        "CronJob",
        "Job",
        "Pod",
    ] {
        assert!(is_workload_kind(kind), "{kind}");
    }
    for kind in ["Service", "ConfigMap", "Ingress"] {
        assert!(!is_workload_kind(kind), "{kind}");
    }
}

// ---- per-resource events (`w29ChangesTab`: the last 5 for the resource and what it owns) ----

fn event(involved: (&str, &str), ns: &str, reason: &str, secs: Option<u64>) -> crate::EventRow {
    crate::EventRow {
        namespace: ns.to_owned(),
        involved: (involved.0.to_owned(), involved.1.to_owned()),
        event_type: crate::EventType::Normal,
        reason: reason.to_owned(),
        message: String::new(),
        count: 1,
        first_seen: None,
        last_seen: secs
            .map(|s| std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(s)),
    }
}

#[test]
fn a_resources_events_include_what_it_owns_newest_first_five_then_more() {
    let rs = [owned(
        OwnedKind::ReplicaSet,
        "shop",
        "api-1",
        ("Deployment", "api"),
    )];
    let pods = [owned(
        OwnedKind::Pod,
        "shop",
        "api-1-a",
        ("ReplicaSet", "api-1"),
    )];
    let tree = owned_tree(
        &[declared("Deployment", "shop", "api")],
        "shop",
        &[
            (OwnedKind::ReplicaSet, KindRead::Rows(&rs)),
            (OwnedKind::Pod, KindRead::Rows(&pods)),
        ],
    );
    let events = [
        event(("Deployment", "api"), "shop", "ScalingReplicaSet", Some(10)),
        event(
            ("ReplicaSet", "api-1"),
            "shop",
            "SuccessfulCreate",
            Some(20),
        ),
        event(("Pod", "api-1-a"), "shop", "BackOff", Some(70)),
        event(("Pod", "api-1-a"), "shop", "Pulled", Some(60)),
        event(("Pod", "api-1-a"), "shop", "Started", Some(50)),
        event(("Pod", "api-1-a"), "shop", "Created", Some(40)),
        event(("Pod", "api-1-a"), "shop", "Scheduled", None),
        // Not this resource's: another object, another namespace.
        event(("Deployment", "web"), "shop", "ScalingReplicaSet", Some(90)),
        event(
            ("Deployment", "api"),
            "billing",
            "ScalingReplicaSet",
            Some(95),
        ),
    ];
    let got = resource_events(&events, ("Deployment", "shop", "api"), Some(&tree));
    let reasons: Vec<&str> = got.shown.iter().map(|e| e.reason.as_str()).collect();
    // By hand: 7 match; newest first 70, 60, 50, 40, 20; then 10 and the untimed one are left.
    assert_eq!(
        reasons,
        vec![
            "BackOff",
            "Pulled",
            "Started",
            "Created",
            "SuccessfulCreate"
        ]
    );
    assert_eq!(got.more, 2);
    // Without the walk, only the Deployment's own event.
    let alone = resource_events(&events, ("Deployment", "shop", "api"), None);
    assert_eq!(alone.shown.len(), 1);
    assert_eq!(alone.more, 0);
}
