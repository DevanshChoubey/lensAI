//! The reads behind the Problems detectors, against a fake API server.

#![allow(
    clippy::doc_markdown,
    reason = "provenance text quotes Kubernetes type and field names"
)]
//!
//! Provenance: **K** cases are `derived` from the Kubernetes API reference, read 2026-12-09:
//! `metadata.deletionTimestamp` and `metadata.finalizers` (ObjectMeta), `status.loadBalancer.ingress`
//! (ServiceStatus), PV and PVC `status.phase` (Pending, Available, Bound, Released, Failed, Lost),
//! `ownerReferences[].controller` and a Deployment owning its `ReplicaSet`s
//! (<https://kubernetes.io/docs/concepts/workloads/controllers/deployment/>). A PodDisruptionBudget's
//! `status.disruptionsAllowed` is in the policy/v1 reference; the condition type
//! `DisruptionAllowed` and the cert-manager, Flux and Gateway API condition types are `pending`
//! (not found in a page read this session; the tests say so). 404 is "not installed", 403 is
//! "not allowed" (<https://kubernetes.io/docs/reference/using-api/api-concepts/>). All names are
//! fictional.

use kubecortex_core::sre::{OperatorKind, VolumePhase};
use kubecortex_core::{
    ContextId, ObjectRef, QueryResult, ReadScope, ResourceKind as K, ResultScope, Snapshot,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::serde_json::{Value, json};
use kubecortex_kube::test_support::{Seen, fake_api_raw};
use std::time::{Duration, UNIX_EPOCH};

fn list(items: &[Value]) -> (u16, Value) {
    (
        200,
        json!({"apiVersion": "v1", "kind": "List", "metadata": {}, "items": items}),
    )
}

fn status(code: u16, reason: &str) -> (u16, Value) {
    (
        code,
        json!({"apiVersion": "v1", "kind": "Status", "status": "Failure", "code": code,
            "reason": reason, "message": format!("{reason}: the test says so")}),
    )
}

async fn cache(
    answer: impl Fn(&Seen) -> (u16, Value) + Send + Sync + 'static,
) -> std::sync::Arc<ClientCache> {
    let (client, _) = fake_api_raw(answer);
    let cache = ClientCache::new(std::path::PathBuf::from("/nonexistent/kubeconfig"));
    cache.preload("staging-eu", client).await;
    cache
}

fn ctx() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn value<T: std::fmt::Debug>(r: QueryResult<Vec<T>>) -> Snapshot<Vec<T>> {
    match r {
        QueryResult::Value(s) => s,
        other @ (QueryResult::Unsupported { .. } | QueryResult::Error(_)) => {
            panic!("not a value: {other:?}")
        }
    }
}

fn at(secs: u64) -> String {
    // 2020-01-01T00:00:00Z is 1_577_836_800 s after the epoch; every test stays within that day.
    format!(
        "2020-01-01T{:02}:{:02}:{:02}Z",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

fn parsed(secs: u64) -> std::time::SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_577_836_800 + secs)
}

fn meta(kind: &str, ns: Option<&str>, name: &str, extra: Value) -> Value {
    let mut metadata = json!({"name": name});
    if let Some(ns) = ns {
        metadata["namespace"] = json!(ns);
    }
    if let (Some(to), Value::Object(from)) = (metadata.as_object_mut(), extra) {
        to.extend(from);
    }
    json!({"apiVersion": "v1", "kind": kind, "metadata": metadata})
}

#[tokio::test]
async fn an_object_with_a_deletion_time_is_listed_with_its_finalizers_and_the_others_are_not() {
    // derived K: only `deletionTimestamp` marks an object as being deleted; finalizers are listed as written.
    let c = cache(|seen| match seen.path.as_str() {
        "/api/v1/persistentvolumeclaims" => list(&[
            meta(
                "PersistentVolumeClaim",
                Some("ledger"),
                "old-exports",
                json!({
                "deletionTimestamp": at(100), "finalizers": ["kubernetes.io/pvc-protection"]}),
            ),
            meta("PersistentVolumeClaim", Some("ledger"), "live", json!({})),
        ]),
        "/api/v1/pods" => status(403, "Forbidden"),
        _ => list(&[]),
    })
    .await;
    let r = super::deleting(c, ctx(), ReadScope::All).await;
    let s = value(r);
    assert_eq!(s.value.len(), 1);
    assert_eq!(s.value[0].object.name, "old-exports");
    assert_eq!(s.value[0].object.kind, K::PersistentVolumeClaim);
    assert_eq!(s.value[0].deletion_requested, parsed(100));
    assert_eq!(
        s.value[0].finalizers,
        vec!["kubernetes.io/pvc-protection".to_owned()]
    );
    // Pods could not be listed: partial, named, never an all-clear.
    let ResultScope::Partial { missing } = s.scope else {
        panic!("complete")
    };
    assert_eq!(missing.len(), 1);
    assert!(missing[0].starts_with("Pods: "), "{missing:?}");
}

#[tokio::test]
async fn a_load_balancer_has_an_address_only_when_status_says_so() {
    // derived K: ServiceStatus.loadBalancer.ingress holds the addresses; ClusterIP services are not load balancers.
    let lb = |name: &str, ingress: Value| {
        let mut o = meta(
            "Service",
            Some("ingress"),
            name,
            json!({"creationTimestamp": at(0)}),
        );
        o["spec"] = json!({"type": "LoadBalancer"});
        o["status"] = json!({"loadBalancer": ingress});
        o
    };
    let c = cache(move |seen| match seen.path.as_str() {
        "/api/v1/services" => list(&[
            lb("edge-proxy-public", json!({})),
            lb(
                "edge-proxy-internal",
                json!({"ingress": [{"ip": "10.0.0.7"}]}),
            ),
            {
                let mut o = meta(
                    "Service",
                    Some("ingress"),
                    "plain",
                    json!({"creationTimestamp": at(0)}),
                );
                o["spec"] = json!({"type": "ClusterIP"});
                o
            },
        ]),
        _ => status(404, "NotFound"),
    })
    .await;
    let s = value(super::load_balancers(c, ctx(), ReadScope::All).await);
    let got: Vec<(&str, bool)> = s
        .value
        .iter()
        .map(|l| (l.service.name.as_str(), l.has_address))
        .collect();
    assert_eq!(
        got,
        vec![("edge-proxy-internal", true), ("edge-proxy-public", false)]
    );
    assert_eq!(s.value[0].created, parsed(0));
}

#[tokio::test]
async fn volume_phases_are_read_as_kubernetes_words_and_an_unknown_word_is_kept() {
    // derived K: the phases named in the PV and PVC references; anything else is kept as `Other`.
    let vol = |kind: &str, ns: Option<&str>, name: &str, phase: &str| {
        let mut o = meta(kind, ns, name, json!({}));
        o["status"] = json!({"phase": phase});
        o
    };
    let c = cache(move |seen| match seen.path.as_str() {
        "/api/v1/persistentvolumes" => list(&[vol("PersistentVolume", None, "pvc-9a7c", "Failed")]),
        "/api/v1/persistentvolumeclaims" => list(&[
            vol(
                "PersistentVolumeClaim",
                Some("ledger"),
                "reports-archive",
                "Lost",
            ),
            vol("PersistentVolumeClaim", Some("ledger"), "odd", "Frozen"),
        ]),
        _ => status(404, "NotFound"),
    })
    .await;
    let s = value(super::volumes(c, ctx(), ReadScope::All).await);
    let got: Vec<(K, &str, VolumePhase)> = s
        .value
        .iter()
        .map(|v| (v.object.kind, v.object.name.as_str(), v.phase.clone()))
        .collect();
    // Sorted as `ObjectRef` is: a cluster-scoped object (no namespace) first.
    assert_eq!(
        got,
        vec![
            (K::PersistentVolume, "pvc-9a7c", VolumePhase::Failed),
            (
                K::PersistentVolumeClaim,
                "odd",
                VolumePhase::Other("Frozen".to_owned())
            ),
            (
                K::PersistentVolumeClaim,
                "reports-archive",
                VolumePhase::Lost
            ),
        ]
    );
}

#[tokio::test]
async fn a_budget_that_allows_none_says_since_when_from_its_condition() {
    // derived K for `disruptionsAllowed`; `pending` for the condition type `DisruptionAllowed`
    // and its transition time (not found in a page read this session).
    let pdb = |name: &str, allowed: i32, cond: Value| {
        let mut o = meta("PodDisruptionBudget", Some("ledger-sync"), name, json!({}));
        o["apiVersion"] = json!("policy/v1");
        o["status"] = json!({"disruptionsAllowed": allowed, "currentHealthy": 3, "desiredHealthy": 3,
            "expectedPods": 3, "conditions": cond});
        o
    };
    let c = cache(move |seen| match seen.path.as_str() {
        "/apis/policy/v1/poddisruptionbudgets" => list(&[
            pdb(
                "ledger-cache",
                0,
                json!([{"type": "DisruptionAllowed", "status": "False",
                "lastTransitionTime": at(50), "reason": "InsufficientPods", "message": ""}]),
            ),
            pdb("other", 1, json!([])),
        ]),
        _ => status(404, "NotFound"),
    })
    .await;
    let s = value(super::budgets(c, ctx(), ReadScope::All).await);
    assert_eq!(s.value.len(), 2);
    assert_eq!(
        (s.value[0].budget.as_str(), s.value[0].disruptions_allowed),
        ("ledger-cache", 0)
    );
    assert_eq!(s.value[0].blocked_since, Some(parsed(50)));
    assert_eq!(
        (s.value[1].budget.as_str(), s.value[1].blocked_since),
        ("other", None)
    );
}

#[tokio::test]
async fn a_pod_is_owned_by_the_deployment_its_replica_set_names_by_uid_and_never_by_its_name() {
    // derived K: owner references with `controller: true`. `api-abc` belongs to a ReplicaSet whose
    // own controller is Deployment `api`; `lookalike` has a ReplicaSet owned by nobody (a name that
    // looks like `api-...` proves nothing); `db-0` is a StatefulSet's; `bare` has no owner.
    let owner = |kind: &str, name: &str, uid: &str| json!({"apiVersion": "apps/v1", "kind": kind, "name": name, "uid": uid, "controller": true});
    let c = cache(move |seen| match seen.path.as_str() {
        "/api/v1/pods" => list(&[
            meta(
                "Pod",
                Some("shop"),
                "api-abc",
                json!({"ownerReferences": [owner("ReplicaSet", "api-7d9", "rs-api")]}),
            ),
            meta(
                "Pod",
                Some("shop"),
                "lookalike-1",
                json!({"ownerReferences": [owner("ReplicaSet", "api-zzz", "rs-other")]}),
            ),
            meta(
                "Pod",
                Some("shop"),
                "db-0",
                json!({"ownerReferences": [owner("StatefulSet", "db", "ss")]}),
            ),
            meta("Pod", Some("shop"), "bare", json!({})),
        ]),
        "/apis/apps/v1/replicasets" => list(&[
            meta(
                "ReplicaSet",
                Some("shop"),
                "api-7d9",
                json!({"uid": "rs-api", "ownerReferences": [owner("Deployment", "api", "dep")]}),
            ),
            meta(
                "ReplicaSet",
                Some("shop"),
                "api-zzz",
                json!({"uid": "rs-other"}),
            ),
        ]),
        _ => status(404, "NotFound"),
    })
    .await;
    let s = value(super::pod_controllers(c, ctx(), ReadScope::All).await);
    let got: Vec<(&str, Option<(K, &str)>)> = s
        .value
        .iter()
        .map(|p| {
            (
                p.pod.name.as_str(),
                p.workload
                    .as_ref()
                    .map(|w: &ObjectRef| (w.kind, w.name.as_str())),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            ("api-abc", Some((K::Deployment, "api"))),
            ("bare", None),
            ("db-0", Some((K::StatefulSet, "db"))),
            ("lookalike-1", None),
        ]
    );
}

#[tokio::test]
async fn a_false_condition_is_listed_a_missing_definition_is_skipped_and_a_refusal_is_named() {
    // `pending` for the condition types (`Ready` on cert-manager and Flux, `Programmed` on
    // Gateway): the plan does not have a page read for them. 404 on Kustomizations means Flux is
    // not installed (skipped, not partial); 403 on Gateways is named.
    let cert = |name: &str, ready: &str| {
        let mut o = meta("Certificate", Some("monitoring"), name, json!({}));
        o["status"] = json!({"conditions": [{"type": "Ready", "status": ready,
            "reason": "IssuerNotFound", "lastTransitionTime": at(70)}]});
        o
    };
    let c = cache(move |seen| match seen.path.as_str() {
        "/apis/cert-manager.io/v1/certificates" => {
            list(&[cert("dash-tls", "False"), cert("fine", "True")])
        }
        "/apis/gateway.networking.k8s.io/v1/gateways" => status(403, "Forbidden"),
        _ => status(404, "NotFound"),
    })
    .await;
    let s = value(super::operator_conditions(c, ctx(), ReadScope::All).await);
    assert_eq!(s.value.len(), 1);
    assert_eq!(s.value[0].operator, OperatorKind::CertManager);
    assert_eq!(s.value[0].subject, "Certificate/dash-tls");
    assert_eq!(s.value[0].reason, "IssuerNotFound");
    assert_eq!(s.value[0].false_since, parsed(70));
    let ResultScope::Partial { missing } = s.scope else {
        panic!("complete")
    };
    assert_eq!(missing.len(), 1);
    assert!(missing[0].starts_with("Gateway: "), "{missing:?}");
}

#[tokio::test]
async fn with_no_operator_installed_it_says_so_and_is_not_an_empty_list() {
    let c = cache(|_| status(404, "NotFound")).await;
    let r = super::operator_conditions(c, ctx(), ReadScope::All).await;
    assert!(matches!(r, QueryResult::Unsupported { .. }));
}

#[tokio::test]
async fn an_apiservice_that_is_not_available_is_listed_with_its_backing_service() {
    // derived from the Kubernetes API reference (`apiregistration.k8s.io/v1`): `spec.service`
    // names the backing Service, `status.conditions` has type `Available`; an APIService with no
    // `spec.service` is served locally and is not listed.
    let svc = |name: &str, available: &str, with_service: bool| {
        let mut o = meta("APIService", None, name, json!({}));
        o["spec"] = if with_service {
            json!({"service": {"namespace": "monitoring", "name": "metrics-adapter"}})
        } else {
            json!({})
        };
        o["status"] = json!({"conditions": [{"type": "Available", "status": available,
            "reason": "MissingEndpoints", "message": "no ready endpoints",
            "lastTransitionTime": at(70)}]});
        o
    };
    let c = cache(move |seen| match seen.path.as_str() {
        "/apis/apiregistration.k8s.io/v1/apiservices" => list(&[
            svc("v1beta1.metrics.example.com", "False", true),
            svc("v1.up.example.com", "True", true),
            svc("v1.local", "False", false),
        ]),
        _ => status(404, "NotFound"),
    })
    .await;
    let s = value(super::api_services(c, ctx()).await);
    assert_eq!(s.value.len(), 1);
    assert_eq!(s.value[0].name, "v1beta1.metrics.example.com");
    assert_eq!(s.value[0].backing.name, "metrics-adapter");
    assert_eq!(s.value[0].backing.namespace.as_deref(), Some("monitoring"));
    assert_eq!(s.value[0].message, "no ready endpoints");
    assert_eq!(s.value[0].false_since, parsed(70));
}
