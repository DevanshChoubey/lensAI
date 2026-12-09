//! References: what an object points at and whether it is there.
//!
//! Provenance (all names fictional):
//! - K1, derived: which fields name a target, from the Kubernetes API reference for `PodSpec`
//!   (`spec.serviceAccountName`, `imagePullSecrets`, `volumes[].configMap|secret|projected`,
//!   `containers[].envFrom|env[].valueFrom`) and `Ingress` (`rules[].http.paths[].backend.service`,
//!   `defaultBackend`, `tls[].secretName`), read 2026-12-09:
//!   <https://kubernetes.io/docs/reference/kubernetes-api/workload-resources/pod-v1/> and
//!   <https://kubernetes.io/docs/reference/kubernetes-api/service-resources/ingress-v1/>.
//! - K2, derived: 404 is "does not exist", 403 is "not allowed" and says nothing about whether
//!   the object exists (<https://kubernetes.io/docs/reference/using-api/api-concepts/>, read
//!   2026-12-09). A Secret is asked for as `PartialObjectMetadata`, so the answer has no `data`.
//! - M, derived from `design/mock/NOTES.md` (Feature gaps, row 2): Found, Missing, Unknown.

use super::{RefUse, cluster_references, extract, pane_section};
use kubecortex_core::sre::{Presence, ReferenceKind as K};
use kubecortex_core::{
    ContextId, DetailsPart, DetailsValue, ObjectRef, QueryResult, ReadScope, ResourceKind,
    ResultScope,
};
use kubecortex_kube::client_cache::ClientCache;
use kubecortex_kube::k8s_openapi::serde_json::{Value, json};
use kubecortex_kube::test_support::{Seen, fake_api_raw};

fn refs(kind: ResourceKind, object: &Value) -> Vec<(K, String, String, bool)> {
    extract(kind, object)
        .into_iter()
        .map(
            |RefUse {
                 kind,
                 name,
                 used_as,
                 optional,
             }| (kind, name, used_as, optional),
        )
        .collect()
}

fn t(kind: K, name: &str, used: &str, optional: bool) -> (K, String, String, bool) {
    (kind, name.to_owned(), used.to_owned(), optional)
}

fn deployment_spec() -> Value {
    json!({"spec": {"template": {"spec": {
        "serviceAccountName": "cart-worker",
        "imagePullSecrets": [{"name": "regcred"}],
        "volumes": [
            {"name": "flags", "configMap": {"name": "checkout-flags"}},
            {"name": "sig", "secret": {"secretName": "signing"}},
            {"name": "bundle", "projected": {"sources": [
                {"configMap": {"name": "proj-cm", "optional": true}}]}},
            {"name": "scratch", "emptyDir": {}}
        ],
        "containers": [{"name": "app",
            "envFrom": [{"configMapRef": {"name": "cart-flags"}},
                        {"secretRef": {"name": "cart-worker-env"}}],
            "env": [
                {"name": "DB_HOST", "valueFrom": {"configMapKeyRef": {"name": "db-cm", "key": "host"}}},
                {"name": "PW", "valueFrom": {"secretKeyRef": {"name": "db-secret", "key": "pw", "optional": true}}},
                {"name": "TOKEN", "value": "literal-not-a-reference"}
            ]}]
    }}}})
}

#[test]
fn a_deployments_pod_template_names_its_targets() {
    // derived K1: every field above is in the PodSpec reference as one that names a ConfigMap,
    // Secret or ServiceAccount; `emptyDir` and a literal `value` name nothing.
    let mut expected = vec![
        t(K::ConfigMap, "cart-flags", "env from", false),
        t(K::ConfigMap, "checkout-flags", "volume flags", false),
        t(K::ConfigMap, "db-cm", "env DB_HOST", false),
        t(K::ConfigMap, "proj-cm", "volume bundle", true),
        t(K::Secret, "cart-worker-env", "env from", false),
        t(K::Secret, "db-secret", "env PW", true),
        t(K::Secret, "regcred", "image pull", false),
        t(K::Secret, "signing", "volume sig", false),
        t(
            K::ServiceAccount,
            "cart-worker",
            "pod service account",
            false,
        ),
    ];
    expected.sort();
    assert_eq!(refs(ResourceKind::Deployment, &deployment_spec()), expected);
}

#[test]
fn a_pod_names_its_targets_in_its_own_spec_and_a_cron_job_two_levels_down() {
    // derived K1: a Pod has `spec`; a CronJob has `spec.jobTemplate.spec.template.spec`.
    let spec = deployment_spec()["spec"]["template"]["spec"].clone();
    let pod = json!({"spec": spec});
    let cron = json!({"spec": {"jobTemplate": {"spec": {"template": {"spec": spec}}}}});
    let deployment = refs(ResourceKind::Deployment, &deployment_spec());
    assert_eq!(refs(ResourceKind::Pod, &pod), deployment);
    assert_eq!(refs(ResourceKind::CronJob, &cron), deployment);
}

#[test]
fn an_ingress_names_its_services_and_its_tls_secret_and_not_its_class() {
    // derived K1: backend services of every rule path, the default backend, `tls[].secretName`.
    // `ingressClassName` is not a reference this wave checks (plan: IngressClass is not a
    // `ReferenceKind`).
    let ingress = json!({"spec": {
        "ingressClassName": "edge",
        "defaultBackend": {"service": {"name": "fallback", "port": {"number": 80}}},
        "rules": [{"host": "dash.example.com", "http": {"paths": [
            {"path": "/", "backend": {"service": {"name": "dash-web", "port": {"number": 80}}}},
            {"path": "/api", "backend": {"resource": {"kind": "Bucket", "name": "b"}}}]}}],
        "tls": [{"hosts": ["dash.example.com"], "secretName": "dash-tls"}, {"hosts": ["x.example.com"]}]
    }});
    assert_eq!(
        refs(ResourceKind::Ingress, &ingress),
        vec![
            t(K::Secret, "dash-tls", "TLS for dash.example.com", false),
            t(
                K::Service,
                "dash-web",
                "backend for dash.example.com /",
                false
            ),
            t(K::Service, "fallback", "default backend", false),
        ]
    );
}

#[test]
fn other_kinds_point_at_nothing_this_wave_checks() {
    // derived: the plan lists Pod, Deployment, StatefulSet, DaemonSet, Job, CronJob and Ingress.
    assert_eq!(refs(ResourceKind::Service, &deployment_spec()).len(), 0);
    assert_eq!(refs(ResourceKind::ConfigMap, &deployment_spec()).len(), 0);
}

fn status(code: u16, reason: &str) -> (u16, Value) {
    (
        code,
        json!({"apiVersion": "v1", "kind": "Status", "status": "Failure", "code": code,
            "reason": reason, "message": format!("{reason}: the test says so")}),
    )
}

fn meta(name: &str) -> (u16, Value) {
    (
        200,
        json!({"apiVersion": "meta.k8s.io/v1", "kind": "PartialObjectMetadata",
            "metadata": {"name": name, "namespace": "shop"}}),
    )
}

fn of(kind: ResourceKind, name: &str) -> ObjectRef {
    ObjectRef {
        context: ContextId("staging-eu".to_owned()),
        namespace: Some("shop".to_owned()),
        kind,
        name: name.to_owned(),
    }
}

fn rows_of(section: &kubecortex_core::DetailsSection) -> Vec<Vec<String>> {
    section
        .parts
        .iter()
        .find_map(|p| match p {
            DetailsPart::Table { rows, .. } => Some(rows),
            DetailsPart::Facts(_)
            | DetailsPart::Pairs(_)
            | DetailsPart::Share(_)
            | DetailsPart::Pods(_)
            | DetailsPart::Container(_)
            | DetailsPart::Missing(_)
            | DetailsPart::Note(_)
            | DetailsPart::Section(_) => None,
        })
        .map_or_else(Vec::new, |rows| {
            rows.iter()
                .map(|row| {
                    row.iter()
                        .map(|v| match v {
                            DetailsValue::Text(t) => t.clone(),
                            DetailsValue::Status { label, .. } => label.clone(),
                            DetailsValue::Time(_)
                            | DetailsValue::Ref { .. }
                            | DetailsValue::Withheld { .. }
                            | DetailsValue::Unset(_)
                            | DetailsValue::Unknown { .. } => String::new(),
                        })
                        .collect()
                })
                .collect()
        })
}

fn notes_of(section: &kubecortex_core::DetailsSection) -> Vec<String> {
    section
        .parts
        .iter()
        .filter_map(|p| match p {
            DetailsPart::Note(n) => Some(n.clone()),
            DetailsPart::Facts(_)
            | DetailsPart::Pairs(_)
            | DetailsPart::Share(_)
            | DetailsPart::Pods(_)
            | DetailsPart::Container(_)
            | DetailsPart::Missing(_)
            | DetailsPart::Table { .. }
            | DetailsPart::Section(_) => None,
        })
        .collect()
}

#[tokio::test]
async fn the_pane_section_says_found_missing_and_unknown_and_never_reads_secret_data() {
    // derived K2 and M: cart-flags answers 404 (Missing), the Secret answers 403 (Unknown, not
    // Missing), the rest 200 (Found). A Secret is asked for as metadata only.
    let (client, seen) = fake_api_raw(|seen: &Seen| {
        let name = seen.path.rsplit('/').next().unwrap_or("");
        match (seen.path.as_str(), name) {
            (p, "cart-flags") if p.contains("/configmaps/") => status(404, "NotFound"),
            (p, _) if p.contains("/secrets/") => status(403, "Forbidden"),
            _ => meta(name),
        }
    });
    let object = json!({"spec": {"template": {"spec": {
        "serviceAccountName": "cart-worker",
        "volumes": [{"name": "flags", "configMap": {"name": "checkout-flags"}}],
        "containers": [{"name": "app",
            "envFrom": [{"configMapRef": {"name": "cart-flags"}}, {"secretRef": {"name": "cart-worker-env"}}]}]
    }}}});
    let section = pane_section(
        &client,
        &of(ResourceKind::Deployment, "cart-worker"),
        &object,
    )
    .await
    .expect("a section");
    assert_eq!(section.title, "References");
    assert_eq!(section.gist, "1 missing");
    assert_eq!(
        rows_of(&section),
        vec![
            vec!["ConfigMap", "cart-flags", "env from", "Missing"],
            vec!["ConfigMap", "checkout-flags", "volume flags", "Found"],
            vec!["Secret", "cart-worker-env", "env from", "Unknown"],
            vec![
                "ServiceAccount",
                "cart-worker",
                "pod service account",
                "Found"
            ],
        ]
    );
    let notes = notes_of(&section);
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("Secrets: 1 could not be checked (forbidden (403))")),
        "{notes:?}"
    );
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("ConfigMap cart-flags does not exist"))
    );
    let seen = seen.lock().expect("seen");
    let secret = seen
        .iter()
        .find(|s| s.path.contains("/secrets/"))
        .expect("a secret request");
    assert_eq!(
        secret.path,
        "/api/v1/namespaces/shop/secrets/cart-worker-env"
    );
    assert!(
        secret.accept.contains("PartialObjectMetadata"),
        "{}",
        secret.accept
    );
    // Every request was a plain get by name: no list of Secrets, no `data` asked for.
    assert!(seen.iter().all(|s| s.query.is_empty()));
}

#[tokio::test]
async fn a_refusal_is_never_missing_whatever_the_kind() {
    // derived K2: every answer is 403, so every row is Unknown and the gist says unknown.
    let (client, _) = fake_api_raw(|_| status(403, "Forbidden"));
    let object = deployment_spec();
    let section = pane_section(
        &client,
        &of(ResourceKind::Deployment, "cart-worker"),
        &object,
    )
    .await
    .expect("a section");
    assert_eq!(section.gist, "9 unknown");
    assert!(rows_of(&section).iter().all(|row| row[3] == "Unknown"));
}

#[tokio::test]
async fn a_missing_optional_target_is_not_broken() {
    // derived (K1): `optional: true` means the pod starts without it. The row says so; the gist
    // does not count it as missing.
    let (client, _) = fake_api_raw(|_| status(404, "NotFound"));
    let object = json!({"spec": {"containers": [{"name": "app",
        "envFrom": [{"configMapRef": {"name": "maybe", "optional": true}}]}]}});
    let section = pane_section(&client, &of(ResourceKind::Pod, "p"), &object)
        .await
        .expect("a section");
    assert_eq!(section.gist, "1 optional missing");
    assert_eq!(
        rows_of(&section),
        vec![vec![
            "ConfigMap",
            "maybe",
            "env from, optional",
            "Missing, optional"
        ]]
    );
}

#[tokio::test]
async fn an_object_that_points_at_nothing_has_no_section() {
    let (client, seen) = fake_api_raw(|_| status(500, "boom"));
    let none = pane_section(
        &client,
        &of(ResourceKind::Pod, "p"),
        &json!({"spec": {"containers": []}}),
    )
    .await;
    assert!(none.is_none());
    assert!(seen.lock().expect("seen").is_empty());
}

fn list(items: &[Value]) -> (u16, Value) {
    (
        200,
        json!({"apiVersion": "v1", "kind": "List", "metadata": {}, "items": items}),
    )
}

fn named(kind: &str, ns: &str, name: &str) -> Value {
    json!({"apiVersion": "v1", "kind": kind, "metadata": {"namespace": ns, "name": name}})
}

fn deployment(ns: &str, name: &str, spec: &Value) -> Value {
    json!({"apiVersion": "apps/v1", "kind": "Deployment", "metadata": {"namespace": ns, "name": name},
        "spec": {"template": {"spec": spec}}})
}

async fn run(
    answer: impl Fn(&Seen) -> (u16, Value) + Send + Sync + 'static,
) -> QueryResult<Vec<kubecortex_core::sre::ReferenceCheck>> {
    let (client, _) = fake_api_raw(answer);
    let cache = ClientCache::new(std::path::PathBuf::from("/nonexistent/kubeconfig"));
    cache.preload("staging-eu", client).await;
    cluster_references(cache, ContextId("staging-eu".to_owned()), ReadScope::All).await
}

#[tokio::test]
async fn the_cluster_read_finds_a_missing_config_map_and_skips_pods_a_controller_owns() {
    // Rows are ordered by referrer (`ObjectRef` order: the Pod kind sorts before Deployment).
    // derived K1 and K2 (hand-written cluster): cart-worker in shop points at cart-flags, which
    // is not among the ConfigMaps; checkout-flags in shop exists; a pod owned by a ReplicaSet is
    // not a referrer (its Deployment is); a bare pod is.
    let result = run(|seen| match seen.path.as_str() {
        "/apis/apps/v1/deployments" => list(&[deployment("shop", "cart-worker", &json!({
            "containers": [{"name": "a", "envFrom": [{"configMapRef": {"name": "cart-flags"}},
                {"configMapRef": {"name": "checkout-flags"}},
                {"configMapRef": {"name": "maybe", "optional": true}}]}]}))]),
        "/apis/apps/v1/statefulsets" | "/apis/apps/v1/daemonsets"
        | "/apis/networking.k8s.io/v1/ingresses" | "/api/v1/secrets" | "/api/v1/serviceaccounts"
        | "/api/v1/services" => list(&[]),
        "/api/v1/pods" => list(&[
            json!({"apiVersion": "v1", "kind": "Pod", "metadata": {"namespace": "shop", "name": "cart-worker-abc",
                "ownerReferences": [{"apiVersion": "apps/v1", "kind": "ReplicaSet", "name": "x", "uid": "u"}]},
                "spec": {"serviceAccountName": "ghost"}}),
            json!({"apiVersion": "v1", "kind": "Pod", "metadata": {"namespace": "shop", "name": "debug"},
                "spec": {"serviceAccountName": "ghost"}}),
        ]),
        "/api/v1/configmaps" => list(&[named("ConfigMap", "shop", "checkout-flags"), named("ConfigMap", "other", "cart-flags")]),
        other => status(404, other),
    })
    .await;
    let QueryResult::Value(snapshot) = result else {
        panic!("{result:?}")
    };
    assert_eq!(snapshot.scope, ResultScope::Complete);
    let got: Vec<(String, K, String, Presence)> = snapshot
        .value
        .iter()
        .map(|c| {
            (
                c.from.name.clone(),
                c.to_kind,
                c.to_name.clone(),
                c.presence.clone(),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            (
                "debug".to_owned(),
                K::ServiceAccount,
                "ghost".to_owned(),
                Presence::Missing
            ),
            (
                "cart-worker".to_owned(),
                K::ConfigMap,
                "cart-flags".to_owned(),
                Presence::Missing
            ),
            (
                "cart-worker".to_owned(),
                K::ConfigMap,
                "checkout-flags".to_owned(),
                Presence::Found
            ),
        ]
    );
}

#[tokio::test]
async fn a_refused_target_list_makes_its_references_unknown_and_a_refused_referrer_list_is_named() {
    // derived K2: Secrets cannot be listed (403), so the Secret reference is Unknown, not Missing;
    // Ingresses cannot be listed, so the result is partial and names them.
    let result = run(|seen| match seen.path.as_str() {
        "/apis/apps/v1/deployments" => list(&[deployment(
            "shop",
            "api",
            &json!({
            "containers": [{"name": "a", "envFrom": [{"secretRef": {"name": "api-env"}}]}]}),
        )]),
        "/apis/networking.k8s.io/v1/ingresses" | "/api/v1/secrets" => status(403, "Forbidden"),
        _ => list(&[]),
    })
    .await;
    let QueryResult::Value(snapshot) = result else {
        panic!("{result:?}")
    };
    let ResultScope::Partial { missing } = &snapshot.scope else {
        panic!("{:?}", snapshot.scope)
    };
    assert_eq!(missing.len(), 1);
    assert!(missing[0].starts_with("Ingresses: "), "{missing:?}");
    assert_eq!(snapshot.value.len(), 1);
    assert!(matches!(
        snapshot.value[0].presence,
        Presence::Unknown { .. }
    ));
}

#[tokio::test]
async fn when_no_referrer_can_be_listed_it_is_unsupported_not_an_empty_list() {
    let result = run(|_| status(403, "Forbidden")).await;
    assert!(
        matches!(result, QueryResult::Unsupported { .. }),
        "{result:?}"
    );
}
