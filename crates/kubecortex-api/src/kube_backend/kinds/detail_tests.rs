//! Detail section tests, from hand-written objects with fictional names. Expected values are
//! derived from the API reference notes quoted in each test.

use super::detail::{facts_of, failure_reason, scope_of};
use super::detail_sections as s;
use crate::kube_backend::kube_error::CallError;
use kubecortex_core::{
    Cell, ContextId, DetailSection, KindRow, ObjectLink, ResourceKind, ResultScope, SectionBody,
    Tone,
};
use kubecortex_kube::k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use kubecortex_kube::k8s_openapi::api::batch::v1::{CronJob, Job};
use kubecortex_kube::k8s_openapi::api::core::v1::{
    ConfigMap, PersistentVolume, PersistentVolumeClaim, Pod,
};
use kubecortex_kube::k8s_openapi::api::discovery::v1::EndpointSlice;
use kubecortex_kube::k8s_openapi::api::networking::v1::{Ingress, NetworkPolicy};
use kubecortex_kube::k8s_openapi::api::rbac::v1::{ClusterRoleBinding, RoleBinding};
use kubecortex_kube::k8s_openapi::api::storage::v1::StorageClass;
use kubecortex_kube::k8s_openapi::serde::de::DeserializeOwned;
use kubecortex_kube::k8s_openapi::serde_json;
use kubecortex_kube::kube;
use kubecortex_kube::kube::core::Status;

fn parse<K: DeserializeOwned>(json: &str) -> K {
    serde_json::from_str(json).expect("fixture parses")
}

fn cx() -> ContextId {
    ContextId("ctx-a".to_owned())
}

fn links(section: &DetailSection) -> Vec<(&str, Option<Tone>, ResourceKind)> {
    let SectionBody::Links(items) = &section.body else {
        panic!("expected links in {:?}", section.title);
    };
    items
        .iter()
        .map(|l: &ObjectLink| (l.label.as_str(), l.tone, l.target.kind))
        .collect()
}

fn rows(section: &DetailSection) -> &Vec<Vec<Cell>> {
    let SectionBody::Rows { rows, .. } = &section.body else {
        panic!("expected rows in {:?}", section.title);
    };
    rows
}

fn text(s: &str) -> Cell {
    Cell::Text(s.to_owned())
}

fn pod(name: &str, phase: &str, ready: bool) -> Pod {
    parse(&format!(
        r#"{{"metadata":{{"name":"{name}","namespace":"shop"}},"status":{{"phase":"{phase}",
        "conditions":[{{"type":"Ready","status":"{}"}}]}}}}"#,
        if ready { "True" } else { "False" }
    ))
}

#[test]
fn pods_are_links_sorted_by_name_with_a_tone_from_their_phase() {
    // provenance: Pod v1 reference: status.phase is Pending, Running, Succeeded, Failed or
    // Unknown; a Running pod is green only when its Ready condition is True.
    let section = s::pods_section(
        &cx(),
        "shop",
        &[
            pod("db-1", "Running", false),
            pod("db-0", "Running", true),
            pod("db-2", "Failed", false),
            pod("db-3", "Pending", false),
            pod("db-4", "Unknown", false),
        ],
    );
    assert_eq!(section.title, "Pods");
    assert_eq!(
        links(&section),
        [
            ("db-0", Some(Tone::Ok), ResourceKind::Pod),
            ("db-1", Some(Tone::Warn), ResourceKind::Pod),
            ("db-2", Some(Tone::Bad), ResourceKind::Pod),
            ("db-3", Some(Tone::Warn), ResourceKind::Pod),
            ("db-4", None, ResourceKind::Pod),
        ]
    );
}

#[test]
fn no_matching_pod_is_said_in_words() {
    let section = s::pods_section(&cx(), "shop", &[]);
    assert!(matches!(section.body, SectionBody::Note(_)));
}

#[test]
fn service_endpoints_are_pod_links_coloured_by_readiness() {
    // provenance: EndpointSlice v1 reference: endpoints[].targetRef points at the pod and
    // conditions.ready "A nil value should be interpreted as true"; an endpoint with no pod
    // target is counted in a sentence, not dropped.
    let slice: EndpointSlice = parse(
        r#"{"metadata":{"name":"api-x","namespace":"shop"},"addressType":"IPv4","endpoints":[
        {"addresses":["10.0.0.1"],"targetRef":{"kind":"Pod","name":"api-b"}},
        {"addresses":["10.0.0.2"],"conditions":{"ready":false},"targetRef":{"kind":"Pod","name":"api-a"}},
        {"addresses":["10.0.0.3"]}]}"#,
    );
    let sections = s::endpoints_sections(&cx(), "shop", &[slice]);
    assert_eq!(sections.len(), 2);
    assert_eq!(
        links(&sections[0]),
        [
            ("api-a", Some(Tone::Bad), ResourceKind::Pod),
            ("api-b", Some(Tone::Ok), ResourceKind::Pod)
        ]
    );
    assert!(matches!(&sections[1].body, SectionBody::Note(n) if n.starts_with("1 endpoints")));
    let none = s::endpoints_sections(&cx(), "shop", &[]);
    assert!(matches!(none[0].body, SectionBody::Note(_)));
}

fn job(name: &str, owner: Option<&str>, created: &str, condition: &str) -> Job {
    let owners = owner.map_or_else(String::new, |o| {
        format!(r#","ownerReferences":[{{"apiVersion":"batch/v1","kind":"CronJob","name":"{o}","uid":"u"}}]"#)
    });
    parse(&format!(
        r#"{{"metadata":{{"name":"{name}","namespace":"shop","creationTimestamp":"{created}"{owners}}},
        "spec":{{"template":{{}}}},
        "status":{{"conditions":[{{"type":"{condition}","status":"True"}}]}}}}"#
    ))
}

#[test]
fn recent_jobs_are_this_cron_jobs_own_newest_first_and_limited() {
    // provenance: Job v1 reference: metadata.ownerReferences names the CronJob that created
    // it; the newest run is first (rule A7 gives a stable order).
    let cron: CronJob = parse(
        r#"{"metadata":{"name":"nightly","namespace":"shop"},"spec":{"schedule":"* * * * *","jobTemplate":{}}}"#,
    );
    let jobs = [
        job(
            "nightly-1",
            Some("nightly"),
            "2026-11-01T10:00:00Z",
            "Complete",
        ),
        job(
            "nightly-3",
            Some("nightly"),
            "2026-11-03T10:00:00Z",
            "Failed",
        ),
        job("other-9", Some("other"), "2026-11-09T10:00:00Z", "Complete"),
        job("manual", None, "2026-11-08T10:00:00Z", "Complete"),
        job(
            "nightly-2",
            Some("nightly"),
            "2026-11-02T10:00:00Z",
            "Complete",
        ),
    ];
    let section = s::recent_jobs(&cron, &jobs, 2);
    let names: Vec<&Cell> = rows(&section).iter().map(|r| &r[0]).collect();
    assert_eq!(names, [&text("nightly-3"), &text("nightly-2")]);
    assert!(
        matches!(&rows(&section)[0][2], Cell::Status { tone: Tone::Bad, label } if label == "Failed")
    );
    let empty = s::recent_jobs(&cron, &jobs[3..4], 5);
    assert!(matches!(empty.body, SectionBody::Note(_)));
}

#[test]
fn a_failed_job_says_why_in_the_servers_words() {
    // provenance: Job v1 reference: a condition of type Failed with status True carries a
    // reason and message.
    let failed: Job = parse(
        r#"{"metadata":{"name":"j"},"spec":{"template":{}},"status":{"conditions":[
        {"type":"Failed","status":"True","reason":"BackoffLimitExceeded","message":"Job has reached the specified backoff limit"}]}}"#,
    );
    let section = s::job_failure(&failed).expect("a failure section");
    assert_eq!(
        section.body,
        SectionBody::Note(
            "BackoffLimitExceeded: Job has reached the specified backoff limit".to_owned()
        )
    );
    let fine = job("ok", None, "2026-11-01T10:00:00Z", "Complete");
    assert!(s::job_failure(&fine).is_none());
}

#[test]
fn an_ingress_shows_its_rules_and_the_secrets_of_its_tls_entries() {
    // provenance: Ingress v1 reference: rules[].host, http.paths[].path/pathType/backend.service
    // (name and port.number or port.name), tls[].secretName/hosts. Only the secret's name is
    // linked: nothing is read from it.
    let ingress: Ingress = parse(
        r#"{"metadata":{"name":"web","namespace":"shop"},"spec":{
        "rules":[{"host":"shop.example.test","http":{"paths":[
        {"path":"/api","pathType":"Prefix","backend":{"service":{"name":"api","port":{"number":8080}}}},
        {"path":"/","pathType":"Prefix","backend":{"service":{"name":"web","port":{"name":"http"}}}}]}}],
        "tls":[{"hosts":["shop.example.test"],"secretName":"shop-tls"}]}}"#,
    );
    let sections = s::ingress_sections(&cx(), &ingress);
    assert_eq!(sections[0].title, "Rules");
    assert_eq!(
        rows(&sections[0]),
        &vec![
            vec![
                text("shop.example.test"),
                text("/api"),
                text("Prefix"),
                text("api:8080")
            ],
            vec![
                text("shop.example.test"),
                text("/"),
                text("Prefix"),
                text("web:http")
            ],
        ]
    );
    assert_eq!(sections[1].title, "TLS");
    assert_eq!(
        links(&sections[1]),
        [("shop-tls (shop.example.test)", None, ResourceKind::Secret)]
    );
}

#[test]
fn an_autoscaler_links_its_target_and_shows_metric_targets_and_conditions() {
    // provenance: HorizontalPodAutoscaler v2 reference: scaleTargetRef, metrics[].resource
    // (name, target.averageUtilization), status.conditions (AbleToScale, ScalingActive,
    // ScalingLimited; for ScalingLimited a True status is the warning).
    let hpa: HorizontalPodAutoscaler = parse(
        r#"{"metadata":{"name":"api","namespace":"shop"},"spec":{
        "scaleTargetRef":{"kind":"Deployment","name":"api"},"maxReplicas":5,
        "metrics":[{"type":"Resource","resource":{"name":"cpu","target":{"type":"Utilization","averageUtilization":70}}}]},
        "status":{"desiredReplicas":5,"conditions":[
        {"type":"AbleToScale","status":"True","reason":"ReadyForNewScale","lastTransitionTime":"2026-11-01T10:00:00Z"},
        {"type":"ScalingActive","status":"False","reason":"FailedGetResourceMetric","lastTransitionTime":"2026-11-01T10:00:00Z"},
        {"type":"ScalingLimited","status":"True","reason":"TooManyReplicas","lastTransitionTime":"2026-11-01T10:00:00Z"}]}}"#,
    );
    let sections = s::hpa_sections(&cx(), &hpa);
    assert_eq!(
        links(&sections[0]),
        [("api", None, ResourceKind::Deployment)]
    );
    assert_eq!(
        rows(&sections[1]),
        &vec![vec![text("Resource"), text("cpu"), text("70% average")]]
    );
    assert_eq!(
        sections[2].body,
        SectionBody::Pills(vec![
            (Tone::Ok, "AbleToScale: ReadyForNewScale".to_owned()),
            (
                Tone::Bad,
                "ScalingActive: FailedGetResourceMetric".to_owned()
            ),
            (Tone::Warn, "ScalingLimited: TooManyReplicas".to_owned()),
        ])
    );
    let odd: HorizontalPodAutoscaler = parse(
        r#"{"metadata":{"name":"x","namespace":"shop"},"spec":{"scaleTargetRef":{"kind":"Rollout","name":"r"},"maxReplicas":2}}"#,
    );
    assert!(matches!(
        s::hpa_sections(&cx(), &odd)[0].body,
        SectionBody::Note(_)
    ));
}

#[test]
fn claims_and_volumes_link_to_each_other_or_say_they_are_unbound() {
    // provenance: PersistentVolumeClaim v1 reference: spec.volumeName; PersistentVolume v1
    // reference: spec.claimRef (namespace and name).
    let pvc: PersistentVolumeClaim =
        parse(r#"{"metadata":{"name":"data","namespace":"shop"},"spec":{"volumeName":"pv-1"}}"#);
    assert_eq!(
        links(&s::pvc_sections(&cx(), &pvc)[0]),
        [("pv-1", None, ResourceKind::PersistentVolume)]
    );
    let unbound: PersistentVolumeClaim =
        parse(r#"{"metadata":{"name":"data","namespace":"shop"},"spec":{}}"#);
    assert!(matches!(
        s::pvc_sections(&cx(), &unbound)[0].body,
        SectionBody::Note(_)
    ));
    let pv: PersistentVolume = parse(
        r#"{"metadata":{"name":"pv-1"},"spec":{"claimRef":{"namespace":"shop","name":"data"}}}"#,
    );
    let sections = s::pv_sections(&cx(), &pv);
    let SectionBody::Links(list) = &sections[0].body else {
        panic!("a link to the claim");
    };
    assert_eq!(list[0].target.namespace.as_deref(), Some("shop"));
    assert_eq!(list[0].target.kind, ResourceKind::PersistentVolumeClaim);
}

#[test]
fn a_storage_class_lists_its_parameters_sorted_by_key() {
    // provenance: StorageClass v1 reference: parameters is a string map.
    let class: StorageClass = parse(
        r#"{"metadata":{"name":"fast"},"provisioner":"csi.example.test","parameters":{"type":"ssd","iops":"3000"}}"#,
    );
    assert_eq!(
        rows(&s::storage_class_sections(&class)[0]),
        &vec![
            vec![text("iops"), text("3000")],
            vec![text("type"), text("ssd")]
        ]
    );
}

#[test]
fn a_config_map_shows_key_sizes_and_never_a_value() {
    // provenance: ConfigMap v1 reference: data is text (size = its UTF-8 byte length), binaryData
    // is decoded bytes ("AAEC" is 3 bytes). Rule D7's spirit: a value is not shown here.
    let map: ConfigMap = parse(
        r#"{"metadata":{"name":"settings","namespace":"shop"},
        "data":{"greeting":"hello-sentinel-value","empty":""},"binaryData":{"blob":"AAEC"}}"#,
    );
    let sections = s::config_map_sections(&map);
    assert_eq!(
        rows(&sections[0]),
        &vec![
            vec![text("blob"), Cell::Number(3)],
            vec![text("empty"), Cell::Number(0)],
            vec![text("greeting"), Cell::Number(20)],
        ]
    );
    assert!(!format!("{sections:?}").contains("hello-sentinel-value"));
}

#[test]
fn a_network_policy_explains_its_effect() {
    // provenance: NetworkPolicy v1 reference: a policy that selects pods and lists the Ingress
    // type with no ingress rules denies all ingress to them; rules allow only what they match.
    let deny: NetworkPolicy =
        parse(r#"{"metadata":{"name":"deny","namespace":"shop"},"spec":{"podSelector":{}}}"#);
    assert_eq!(
        s::network_policy_sections(&deny)[0].body,
        SectionBody::Note(
            "For the selected pods the policy denies all ingress traffic to the selected pods."
                .to_owned()
        )
    );
    let allow: NetworkPolicy = parse(
        r#"{"metadata":{"name":"web","namespace":"shop"},"spec":{"podSelector":{},
        "policyTypes":["Ingress","Egress"],"ingress":[{}],"egress":[]}}"#,
    );
    let SectionBody::Note(text) = &s::network_policy_sections(&allow)[0].body else {
        panic!("a note");
    };
    assert!(
        text.contains("allows ingress traffic matching 1 rule(s)"),
        "{text}"
    );
    assert!(text.contains("denies all egress"), "{text}");
}

#[test]
fn subjects_and_bound_roles_are_listed_from_the_bindings() {
    // provenance: RBAC v1 reference: subjects[] (kind, name, namespace), roleRef (kind, name).
    // The account is named by one RoleBinding (Role/edit) and one ClusterRoleBinding
    // (ClusterRole/view): two roles; a binding to another account is left out.
    let rb: RoleBinding = parse(
        r#"{"metadata":{"name":"edit-bot","namespace":"shop"},"roleRef":{"apiGroup":"rbac.authorization.k8s.io","kind":"Role","name":"edit"},
        "subjects":[{"kind":"ServiceAccount","name":"bot","namespace":"shop"}]}"#,
    );
    let other: RoleBinding = parse(
        r#"{"metadata":{"name":"edit-other","namespace":"shop"},"roleRef":{"apiGroup":"rbac.authorization.k8s.io","kind":"Role","name":"admin"},
        "subjects":[{"kind":"ServiceAccount","name":"other","namespace":"shop"}]}"#,
    );
    let crb: ClusterRoleBinding = parse(
        r#"{"metadata":{"name":"view-all"},"roleRef":{"apiGroup":"rbac.authorization.k8s.io","kind":"ClusterRole","name":"view"},
        "subjects":[{"kind":"ServiceAccount","name":"bot","namespace":"shop"},{"kind":"User","name":"dana"}]}"#,
    );
    let (section, count) = s::bound_role_rows(
        "shop",
        "bot",
        &[rb.clone(), other],
        std::slice::from_ref(&crb),
    );
    assert_eq!(count, Cell::Number(2));
    assert_eq!(
        rows(&section),
        &vec![
            vec![
                text("ClusterRole/view"),
                text("ClusterRoleBinding view-all")
            ],
            vec![text("Role/edit"), text("RoleBinding shop/edit-bot")],
        ]
    );
    let (none, zero) = s::bound_role_rows("shop", "ghost", &[rb], std::slice::from_ref(&crb));
    assert_eq!(zero, Cell::Number(0));
    assert!(matches!(none.body, SectionBody::Note(_)));
    let subjects = s::subjects_section(crb.subjects.as_ref());
    assert_eq!(
        rows(&subjects),
        &vec![
            vec![text("ServiceAccount"), text("bot"), text("shop")],
            vec![text("User"), text("dana"), Cell::None],
        ]
    );
    assert!(matches!(
        s::subjects_section(None).body,
        SectionBody::Note(_)
    ));
}

fn api_error(code: u16) -> CallError {
    CallError::Kube(kube::Error::Api(Box::new(
        Status::failure("denied", "Forbidden").with_code(code),
    )))
}

#[test]
fn a_failed_secondary_read_is_named_not_hidden() {
    // provenance: rule A1: a 403 is "forbidden" and makes the scope Partial, naming the read.
    assert_eq!(failure_reason(&api_error(403)), "forbidden");
    assert_eq!(failure_reason(&api_error(500)), "HTTP 500");
    assert_eq!(
        failure_reason(&CallError::TimedOut),
        "the cluster did not answer"
    );
    assert_eq!(scope_of(Vec::new()), ResultScope::Complete);
    assert_eq!(
        scope_of(vec!["Pods: forbidden".to_owned()]),
        ResultScope::Partial {
            missing: vec!["Pods: forbidden".to_owned()]
        }
    );
}

#[test]
fn the_facts_are_the_columns_after_the_name() {
    // provenance: the mock's detail panel shows each column under the title; Name is the title.
    let row = KindRow {
        kind: Some(ResourceKind::ConfigMap),
        name: "settings".to_owned(),
        namespace: Some("shop".to_owned()),
        created: None,
        cells: vec![text("settings"), text("shop"), Cell::Number(3), Cell::None],
    };
    assert_eq!(
        facts_of(&row),
        [
            ("Namespace".to_owned(), text("shop")),
            ("Keys".to_owned(), Cell::Number(3)),
            ("Age".to_owned(), Cell::None),
        ]
    );
}

fn details(section: &DetailSection) -> Vec<Option<&str>> {
    let SectionBody::Links(items) = &section.body else {
        panic!("expected links in {:?}", section.title);
    };
    items.iter().map(|l| l.detail.as_deref()).collect()
}

#[test]
fn an_endpoint_link_carries_the_address_the_slice_gave() {
    // provenance: EndpointSlice v1 reference: endpoints[].addresses holds at least one address
    // of the slice's addressType; the first is the one shown, as the API gave it. The mock's
    // `kindDetail` for services shows the endpoint's IP after its ready word.
    let slice: EndpointSlice = parse(
        r#"{"metadata":{"name":"api-x","namespace":"shop"},"addressType":"IPv4","endpoints":[
        {"addresses":["10.0.0.2","10.0.0.9"],"targetRef":{"kind":"Pod","name":"api-a"}},
        {"addresses":["10.0.0.1"],"targetRef":{"kind":"Pod","name":"api-b"}}]}"#,
    );
    let sections = s::endpoints_sections(&cx(), "shop", &[slice]);
    assert_eq!(details(&sections[0]), [Some("10.0.0.2"), Some("10.0.0.1")]);
}

#[test]
fn a_tls_link_has_no_expiry_because_the_secrets_metadata_has_none() {
    // provenance: rule A1 and D7. A TLS secret's expiry is in its certificate (`tls.crt`), which
    // is a secret value this backend never parses; the Secret's metadata carries no exact expiry
    // (cert-manager's annotations name the issuer and certificate, not a date). So the link says
    // nothing about expiry rather than guess one.
    let ingress: Ingress = parse(
        r#"{"metadata":{"name":"web","namespace":"shop"},"spec":{
        "tls":[{"hosts":["shop.example.test"],"secretName":"shop-tls"}]}}"#,
    );
    let sections = s::ingress_sections(&cx(), &ingress);
    let tls = sections.iter().find(|s| s.title == "TLS");
    assert_eq!(tls.map(details), Some(vec![None]));
}
