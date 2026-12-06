//! Converter tests for the generic lists, from hand-written JSON with fictional names. Every
//! expected value is derived from the Kubernetes API reference field notes quoted per test,
//! never copied from this code's output.

use super::access_rows::{BindingFacts, bound_roles};
use super::network_rows::EndpointCounts;
use super::rows;
use super::watch::slice_counts;
use kubecortex_core::{Cell, KindList, KindRow, Tone};
use kubecortex_kube::k8s_openapi::api::apps::v1::{DaemonSet, StatefulSet};
use kubecortex_kube::k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use kubecortex_kube::k8s_openapi::api::batch::v1::{CronJob, Job};
use kubecortex_kube::k8s_openapi::api::core::v1::{
    ConfigMap, PersistentVolume, PersistentVolumeClaim, Service, ServiceAccount,
};
use kubecortex_kube::k8s_openapi::api::discovery::v1::EndpointSlice;
use kubecortex_kube::k8s_openapi::api::networking::v1::{Ingress, NetworkPolicy};
use kubecortex_kube::k8s_openapi::api::rbac::v1::{ClusterRoleBinding, RoleBinding};
use kubecortex_kube::k8s_openapi::api::storage::v1::StorageClass;
use kubecortex_kube::k8s_openapi::serde::de::DeserializeOwned;
use kubecortex_kube::k8s_openapi::serde_json;
use std::time::{Duration, UNIX_EPOCH};

/// 2026-11-01T10:00:00Z in seconds since the epoch (hand count: 20,758 days since 1970-01-01
/// times 86,400, plus 10 hours).
const CREATED_SECS: u64 = 1_793_527_200;

fn created() -> Cell {
    Cell::Time(UNIX_EPOCH + Duration::from_secs(CREATED_SECS))
}

fn meta(name: &str, namespaced: bool) -> String {
    let ns = if namespaced {
        r#""namespace":"shop","#
    } else {
        ""
    };
    format!(r#""metadata":{{"name":"{name}",{ns}"creationTimestamp":"2026-11-01T10:00:00Z"}}"#)
}

fn parse<K: DeserializeOwned>(json: &str) -> K {
    serde_json::from_str(json).expect("fixture parses")
}

fn ok(converted: super::super::raw_watch::Converted<KindRow>, list: KindList) -> KindRow {
    let row = converted.1.expect("converts");
    assert_eq!(
        row.cells.len(),
        list.columns().len(),
        "cells follow the columns"
    );
    row
}

fn text(s: &str) -> Cell {
    Cell::Text(s.to_owned())
}

fn count(have: u32, want: u32, tone: Tone) -> Cell {
    Cell::Count { have, want, tone }
}

fn status(tone: Tone, label: &str) -> Cell {
    Cell::Status {
        tone,
        label: label.to_owned(),
    }
}

#[test]
fn a_stateful_set_shows_ready_of_wanted_and_its_service() {
    // provenance: StatefulSet v1 reference: spec.replicas, status.readyReplicas, spec.serviceName.
    let json = format!(
        r#"{{{},"spec":{{"replicas":3,"serviceName":"db","selector":{{}},"template":{{}}}},
        "status":{{"replicas":3,"readyReplicas":2}}}}"#,
        meta("db", true)
    );
    let row = ok(
        rows::stateful_set(&parse::<StatefulSet>(&json)),
        KindList::StatefulSets,
    );
    assert_eq!(
        row.cells,
        [
            text("db"),
            text("shop"),
            // provenance: design/mock/index.html KINDS: any shortfall in Ready is red (fraud-score 1/2).
            count(2, 3, Tone::Bad),
            text("db"),
            created()
        ]
    );
    assert_eq!(
        row.created,
        Some(UNIX_EPOCH + Duration::from_secs(CREATED_SECS))
    );
}

#[test]
fn a_stateful_set_defaults_to_one_replica_and_reports_none_ready_as_bad() {
    // provenance: StatefulSet v1 reference: spec.replicas "Defaults to 1"; readyReplicas omitted
    // when zero. Nothing ready of one wanted is the red state.
    let json = format!(
        r#"{{{},"spec":{{"serviceName":"","selector":{{}},"template":{{}}}},"status":{{"replicas":0}}}}"#,
        meta("solo", true)
    );
    let row = ok(
        rows::stateful_set(&parse::<StatefulSet>(&json)),
        KindList::StatefulSets,
    );
    assert_eq!(row.cells.get(2), Some(&count(0, 1, Tone::Bad)));
    assert_eq!(row.cells.get(3), Some(&Cell::None));
}

#[test]
fn a_stateful_set_without_status_is_unknown_not_zero() {
    // provenance: rule A1: nothing reported means nothing is known.
    let json = format!(
        r#"{{{},"spec":{{"replicas":2,"selector":{{}},"template":{{}}}}}}"#,
        meta("new", true)
    );
    let row = ok(
        rows::stateful_set(&parse::<StatefulSet>(&json)),
        KindList::StatefulSets,
    );
    assert!(matches!(row.cells.get(2), Some(Cell::Unknown { .. })));
}

#[test]
fn a_negative_count_fails_the_row() {
    // provenance: the API's counts are never negative; a negative one is a corrupt object and
    // must not be shown as a number.
    let json = format!(
        r#"{{{},"spec":{{"replicas":-1,"selector":{{}},"template":{{}}}},"status":{{"replicas":0}}}}"#,
        meta("bad", true)
    );
    let converted = rows::stateful_set(&parse::<StatefulSet>(&json));
    let error = converted.1.expect_err("must fail");
    assert!(error.to_string().contains("shop/bad"), "{error}");
}

#[test]
fn a_daemon_set_shows_desired_ready_and_the_node_selector() {
    // provenance: DaemonSet v1 reference: status.desiredNumberScheduled, status.numberReady,
    // spec.template.spec.nodeSelector; no selector means every node.
    let json = format!(
        r#"{{{},"spec":{{"selector":{{}},"template":{{"spec":{{"containers":[],
        "nodeSelector":{{"disk":"ssd"}}}}}}}},
        "status":{{"currentNumberScheduled":4,"numberMisscheduled":0,"desiredNumberScheduled":4,
        "numberReady":4}}}}"#,
        meta("agent", true)
    );
    let row = ok(
        rows::daemon_set(&parse::<DaemonSet>(&json)),
        KindList::DaemonSets,
    );
    assert_eq!(
        row.cells,
        [
            text("agent"),
            text("shop"),
            Cell::Number(4),
            count(4, 4, Tone::Ok),
            text("disk=ssd"),
            created()
        ]
    );
}

fn job_json(extra_status: &str, spec: &str) -> String {
    format!(
        r#"{{{},"spec":{{{spec}"template":{{}}}},"status":{{{extra_status}}}}}"#,
        meta("migrate", true)
    )
}

#[test]
fn a_completed_job_has_a_duration_from_start_to_completion() {
    // provenance: Job v1 reference: status.startTime, status.completionTime, conditions.
    // 10:00:00Z to 10:00:42Z is 42 seconds.
    let json = job_json(
        r#""succeeded":1,"startTime":"2026-11-01T10:00:00Z","completionTime":"2026-11-01T10:00:42Z",
        "conditions":[{"type":"Complete","status":"True"}]"#,
        r#""completions":1,"#,
    );
    let row = ok(rows::job(&parse::<Job>(&json)), KindList::Jobs);
    assert_eq!(row.cells.get(2), Some(&count(1, 1, Tone::Ok)));
    assert_eq!(
        row.cells.get(3),
        Some(&Cell::Duration(Duration::from_secs(42)))
    );
    assert_eq!(row.cells.get(4), Some(&status(Tone::Ok, "Complete")));
}

#[test]
fn a_failed_job_is_bad_and_a_running_one_has_no_duration_yet() {
    // provenance: Job v1 reference: a Failed condition with status True means the job failed;
    // a job that is running has no completionTime and no terminal condition.
    let failed = job_json(
        r#""failed":1,"startTime":"2026-11-01T10:00:00Z",
        "conditions":[{"type":"Failed","status":"True","lastTransitionTime":"2026-11-01T10:01:00Z"}]"#,
        r#""completions":1,"#,
    );
    let row = ok(rows::job(&parse::<Job>(&failed)), KindList::Jobs);
    assert_eq!(row.cells.get(2), Some(&count(0, 1, Tone::Bad)));
    assert_eq!(
        row.cells.get(3),
        Some(&Cell::Duration(Duration::from_secs(60)))
    );
    assert_eq!(row.cells.get(4), Some(&status(Tone::Bad, "Failed")));
    let running = job_json(
        r#""active":1,"startTime":"2026-11-01T10:00:00Z""#,
        r#""completions":1,"#,
    );
    let row = ok(rows::job(&parse::<Job>(&running)), KindList::Jobs);
    // provenance: derived: a running job that has not finished is a warning, not a failure.
    assert_eq!(row.cells.get(2), Some(&count(0, 1, Tone::Warn)));
    assert_eq!(row.cells.get(3), Some(&Cell::None));
    assert_eq!(row.cells.get(4), Some(&status(Tone::Ok, "Running")));
}

#[test]
fn a_job_without_a_fixed_completion_count_says_what_it_knows() {
    // provenance: Job v1 reference: spec.completions "unset" means a work-queue job; only the
    // succeeded count so far is true.
    let json = job_json(r#""succeeded":3"#, "");
    let row = ok(rows::job(&parse::<Job>(&json)), KindList::Jobs);
    assert_eq!(row.cells.get(2), Some(&text("3 succeeded")));
}

#[test]
fn a_cron_job_shows_suspension_and_never_guesses_the_next_run() {
    // provenance: CronJob v1 reference: spec.schedule, spec.suspend, status.lastScheduleTime.
    // No cron evaluator exists in this build, so the next run of a live job is Unknown.
    let live = format!(
        r#"{{{},"spec":{{"schedule":"*/5 * * * *","jobTemplate":{{}}}},
        "status":{{"lastScheduleTime":"2026-11-01T10:00:00Z"}}}}"#,
        meta("nightly", true)
    );
    let row = ok(rows::cron_job(&parse::<CronJob>(&live)), KindList::CronJobs);
    assert_eq!(row.cells.get(2), Some(&text("*/5 * * * *")));
    assert_eq!(row.cells.get(3), Some(&text("No")));
    assert_eq!(row.cells.get(4), Some(&created()));
    assert!(matches!(row.cells.get(5), Some(Cell::Unknown { .. })));
    let paused = format!(
        r#"{{{},"spec":{{"schedule":"0 3 * * *","suspend":true,"jobTemplate":{{}}}}}}"#,
        meta("paused", true)
    );
    let row = ok(
        rows::cron_job(&parse::<CronJob>(&paused)),
        KindList::CronJobs,
    );
    assert_eq!(row.cells.get(3), Some(&text("Yes")));
    assert_eq!(row.cells.get(4), Some(&Cell::None));
    assert_eq!(row.cells.get(5), Some(&text("suspended")));
}

fn service(spec: &str) -> Service {
    parse(&format!(r#"{{{},"spec":{{{spec}}}}}"#, meta("api", true)))
}

#[test]
fn a_service_shows_type_address_ports_and_the_endpoint_count() {
    // provenance: Service v1 reference: spec.type, spec.clusterIP, spec.ports[].port/protocol
    // (protocol defaults to TCP). The caller supplies the Endpoints cell.
    let s = service(
        r#""type":"ClusterIP","clusterIP":"10.96.0.12",
        "ports":[{"port":80},{"port":443,"protocol":"TCP"}]"#,
    );
    let row = ok(
        rows::service_with(&s, count(2, 3, Tone::Warn)),
        KindList::Services,
    );
    assert_eq!(
        row.cells,
        [
            text("api"),
            text("shop"),
            text("ClusterIP"),
            text("10.96.0.12"),
            text("80/TCP, 443/TCP"),
            count(2, 3, Tone::Warn)
        ]
    );
}

#[test]
fn a_headless_service_is_shown_as_headless() {
    // provenance: Service v1 reference: clusterIP "None" makes a service headless; the mock
    // writes the type of such a service as Headless.
    let s = service(r#""clusterIP":"None","ports":[{"port":5432}]"#);
    let row = ok(rows::service_with(&s, Cell::None), KindList::Services);
    assert_eq!(row.cells.get(2), Some(&text("Headless")));
}

#[test]
fn endpoints_are_counted_from_slices_and_a_missing_ready_means_ready() {
    // provenance: EndpointSlice v1 reference: EndpointConditions.ready "A nil value should be
    // interpreted as true". Three endpoints, one explicitly not ready: 2 of 3.
    let slice: EndpointSlice = parse(
        r#"{"metadata":{"name":"api-abc","namespace":"shop"},"addressType":"IPv4",
        "endpoints":[{"addresses":["10.0.0.1"]},{"addresses":["10.0.0.2"],"conditions":{"ready":true}},
        {"addresses":["10.0.0.3"],"conditions":{"ready":false}}]}"#,
    );
    assert_eq!(
        slice_counts(&slice),
        Ok(EndpointCounts { ready: 2, total: 3 })
    );
}

#[test]
fn service_rows_use_unknown_while_the_slices_are_loading() {
    // provenance: rule A1: a join that has not loaded is Unknown, not zero endpoints.
    use super::join::Aux;
    let rows =
        rows::service_rows(&[service(r#""clusterIP":"10.0.0.1""#)], &[Aux::Loading]).expect("rows");
    assert!(matches!(rows[0].cells.get(5), Some(Cell::Unknown { .. })));
    let rows = rows::service_rows(
        &[service(r#""clusterIP":"10.0.0.1""#)],
        &[Aux::Unavailable("forbidden".to_owned())],
    )
    .expect("rows");
    let Some(Cell::Unknown { reason }) = rows[0].cells.get(5) else {
        panic!("a forbidden helper must give Unknown");
    };
    assert!(reason.contains("forbidden"), "{reason}");
    let rows = rows::service_rows(
        &[service(r#""clusterIP":"10.0.0.1""#)],
        &[Aux::Ready(vec![])],
    )
    .expect("rows");
    assert_eq!(rows[0].cells.get(5), Some(&count(0, 0, Tone::Idle)));
}

#[test]
fn an_ingress_lists_hosts_and_warns_until_it_has_an_address() {
    // provenance: Ingress v1 reference: spec.ingressClassName, spec.rules[].host,
    // status.loadBalancer.ingress[].ip/hostname.
    let waiting = format!(
        r#"{{{},"spec":{{"ingressClassName":"edge","rules":[{{"host":"shop.example.test"}},
        {{"host":"api.example.test"}}]}}}}"#,
        meta("web", true)
    );
    let row = ok(
        rows::ingress(&parse::<Ingress>(&waiting)),
        KindList::Ingresses,
    );
    assert_eq!(row.cells.get(2), Some(&text("edge")));
    assert_eq!(
        row.cells.get(3),
        Some(&text("shop.example.test, api.example.test"))
    );
    assert_eq!(
        row.cells.get(4),
        Some(&status(Tone::Warn, "No address yet"))
    );
    let served = format!(
        r#"{{{},"spec":{{"rules":[]}},"status":{{"loadBalancer":{{"ingress":[{{"ip":"203.0.113.9"}}]}}}}}}"#,
        meta("web", true)
    );
    let row = ok(
        rows::ingress(&parse::<Ingress>(&served)),
        KindList::Ingresses,
    );
    assert_eq!(row.cells.get(3), Some(&Cell::None));
    assert_eq!(row.cells.get(4), Some(&text("203.0.113.9")));
}

#[test]
fn a_network_policy_defaults_its_types_from_its_rules() {
    // provenance: NetworkPolicy v1 reference: policyTypes "If this field is not specified, it
    // will default based on the existence of Ingress or Egress rules"; Ingress is always set.
    let plain = format!(
        r#"{{{},"spec":{{"podSelector":{{"matchLabels":{{"app":"db"}}}}}}}}"#,
        meta("deny", true)
    );
    let row = ok(
        rows::network_policy(&parse::<NetworkPolicy>(&plain)),
        KindList::NetworkPolicies,
    );
    assert_eq!(row.cells.get(2), Some(&text("app=db")));
    assert_eq!(row.cells.get(3), Some(&text("Ingress")));
    let both = format!(
        r#"{{{},"spec":{{"podSelector":{{}},"egress":[{{}}]}}}}"#,
        meta("out", true)
    );
    let row = ok(
        rows::network_policy(&parse::<NetworkPolicy>(&both)),
        KindList::NetworkPolicies,
    );
    assert_eq!(row.cells.get(2), Some(&text("all pods")));
    assert_eq!(row.cells.get(3), Some(&text("Ingress, Egress")));
}

#[test]
fn a_config_map_counts_data_and_binary_keys() {
    // provenance: ConfigMap v1 reference: data and binaryData keys must not overlap, so the key
    // count is the sum: 2 + 1.
    let json = format!(
        r#"{{{},"data":{{"a":"1","b":"2"}},"binaryData":{{"c":"AAE="}}}}"#,
        meta("settings", true)
    );
    let row = ok(
        rows::config_map(&parse::<ConfigMap>(&json)),
        KindList::ConfigMaps,
    );
    assert_eq!(row.cells.get(2), Some(&Cell::Number(3)));
}

#[test]
fn an_autoscaler_shows_its_target_bounds_replicas_and_cpu() {
    // provenance: HorizontalPodAutoscaler v2 reference: scaleTargetRef, minReplicas (defaults
    // to 1), maxReplicas, status.currentReplicas, a Resource metric named cpu with a
    // Utilization target and status.currentMetrics[].resource.current.averageUtilization.
    let json = format!(
        r#"{{{},"spec":{{"scaleTargetRef":{{"kind":"Deployment","name":"api"}},"maxReplicas":6,
        "metrics":[{{"type":"Resource","resource":{{"name":"cpu","target":{{"type":"Utilization",
        "averageUtilization":70}}}}}}]}},
        "status":{{"currentReplicas":3,"desiredReplicas":3,"currentMetrics":[{{"type":"Resource",
        "resource":{{"name":"cpu","current":{{"averageUtilization":41}}}}}}]}}}}"#,
        meta("api", true)
    );
    let row = ok(
        rows::hpa(&parse::<HorizontalPodAutoscaler>(&json)),
        KindList::Autoscalers,
    );
    assert_eq!(
        row.cells,
        [
            text("api"),
            text("shop"),
            text("Deployment/api"),
            text("1 / 6"),
            Cell::Number(3),
            status(Tone::Ok, "41% / 70%")
        ]
    );
}

#[test]
fn an_autoscaler_without_a_reading_says_so() {
    // provenance: rule A1: a CPU metric with no current reading is Unknown, not 0%.
    let json = format!(
        r#"{{{},"spec":{{"scaleTargetRef":{{"kind":"Deployment","name":"api"}},"minReplicas":2,
        "maxReplicas":4,"metrics":[{{"type":"Resource","resource":{{"name":"cpu",
        "target":{{"type":"Utilization","averageUtilization":70}}}}}}]}},"status":{{"desiredReplicas":2}}}}"#,
        meta("api", true)
    );
    let row = ok(
        rows::hpa(&parse::<HorizontalPodAutoscaler>(&json)),
        KindList::Autoscalers,
    );
    assert!(matches!(row.cells.get(4), Some(Cell::Unknown { .. })));
    assert!(matches!(row.cells.get(5), Some(Cell::Unknown { .. })));
    assert_eq!(row.cells.get(3), Some(&text("2 / 4")));
}

#[test]
fn a_volume_claim_and_its_volume_show_phase_capacity_and_binding() {
    // provenance: PersistentVolumeClaim / PersistentVolume v1 reference: status.phase (Bound,
    // Pending, ...), status.capacity.storage, spec.volumeName, spec.claimRef, accessModes.
    let pvc = format!(
        r#"{{{},"spec":{{"volumeName":"pv-1","storageClassName":"fast"}},
        "status":{{"phase":"Bound","capacity":{{"storage":"10Gi"}}}}}}"#,
        meta("data", true)
    );
    let row = ok(
        rows::pvc(&parse::<PersistentVolumeClaim>(&pvc)),
        KindList::VolumeClaims,
    );
    assert_eq!(
        row.cells,
        [
            text("data"),
            text("shop"),
            status(Tone::Ok, "Bound"),
            text("pv-1"),
            text("10Gi"),
            text("fast")
        ]
    );
    let pending = format!(
        r#"{{{},"spec":{{}},"status":{{"phase":"Pending"}}}}"#,
        meta("new", true)
    );
    let row = ok(
        rows::pvc(&parse::<PersistentVolumeClaim>(&pending)),
        KindList::VolumeClaims,
    );
    assert_eq!(row.cells.get(2), Some(&status(Tone::Warn, "Pending")));
    assert_eq!(row.cells.get(3), Some(&Cell::None));
    let pv = format!(
        r#"{{{},"spec":{{"capacity":{{"storage":"10Gi"}},"accessModes":["ReadWriteOnce","ReadOnlyMany"],
        "persistentVolumeReclaimPolicy":"Retain","claimRef":{{"namespace":"shop","name":"data"}}}},
        "status":{{"phase":"Bound"}}}}"#,
        meta("pv-1", false)
    );
    let row = ok(rows::pv(&parse::<PersistentVolume>(&pv)), KindList::Volumes);
    assert_eq!(
        row.cells,
        [
            text("pv-1"),
            text("10Gi"),
            text("RWO, ROX"),
            text("Retain"),
            status(Tone::Ok, "Bound"),
            text("shop/data")
        ]
    );
}

#[test]
fn a_storage_class_defaults_its_reclaim_policy_and_binding_mode() {
    // provenance: StorageClass v1 reference: reclaimPolicy "Defaults to Delete",
    // volumeBindingMode "If not set, VolumeBindingImmediate is used"; the default-class
    // annotation is storageclass.kubernetes.io/is-default-class.
    let json = r#"{"metadata":{"name":"fast","creationTimestamp":"2026-11-01T10:00:00Z",
        "annotations":{"storageclass.kubernetes.io/is-default-class":"true"}},
        "provisioner":"csi.example.test"}"#;
    let row = ok(
        rows::storage_class(&parse::<StorageClass>(json)),
        KindList::StorageClasses,
    );
    assert_eq!(
        row.cells,
        [
            text("fast"),
            text("csi.example.test"),
            text("Delete"),
            text("Immediate"),
            text("Yes")
        ]
    );
}

#[test]
fn role_bindings_list_their_subjects_in_words() {
    // provenance: RoleBinding / ClusterRoleBinding v1 reference: roleRef, subjects[] with kind
    // User, Group or ServiceAccount (the last with a namespace); the mock writes
    // "group x", "sa ns/name", "user x".
    let rb = format!(
        r#"{{{},"roleRef":{{"apiGroup":"rbac.authorization.k8s.io","kind":"Role","name":"editor"}},
        "subjects":[{{"kind":"Group","name":"payments-oncall"}},
        {{"kind":"ServiceAccount","name":"deploy-bot","namespace":"kube-system"}},{{"kind":"User","name":"dana"}}]}}"#,
        meta("editors", true)
    );
    let row = ok(
        rows::role_binding(&parse::<RoleBinding>(&rb)),
        KindList::Roles,
    );
    assert_eq!(
        row.cells,
        [
            text("editors"),
            text("RoleBinding"),
            text("shop"),
            text("editor"),
            text("group payments-oncall, sa kube-system/deploy-bot, user dana")
        ]
    );
    let crb = format!(
        r#"{{{},"roleRef":{{"apiGroup":"rbac.authorization.k8s.io","kind":"ClusterRole","name":"view"}}}}"#,
        meta("viewers", false)
    );
    let row = ok(
        rows::cluster_role_binding(&parse::<ClusterRoleBinding>(&crb)),
        KindList::Roles,
    );
    assert_eq!(row.cells.get(1), Some(&text("ClusterRoleBinding")));
    assert_eq!(row.cells.get(2), Some(&Cell::None));
    assert_eq!(row.cells.get(4), Some(&Cell::None));
}

#[test]
fn a_service_account_counts_the_distinct_roles_bound_to_it() {
    // provenance: derived: two bindings grant ClusterRole/view (one by a RoleBinding, one by a
    // ClusterRoleBinding) and one grants Role/edit to the same account: two distinct roles. A
    // binding for another account does not count.
    let facts = |role: &str, who: &[(&str, &str)]| BindingFacts {
        role: role.to_owned(),
        service_accounts: who
            .iter()
            .map(|(n, s)| ((*n).to_owned(), (*s).to_owned()))
            .collect(),
    };
    let all = [
        facts("ClusterRole/view", &[("shop", "bot")]),
        facts("ClusterRole/view", &[("shop", "bot"), ("shop", "other")]),
        facts("Role/edit", &[("shop", "bot")]),
        facts("Role/admin", &[("shop", "other")]),
    ];
    assert_eq!(bound_roles("shop", "bot", &all), 2);
    assert_eq!(bound_roles("shop", "ghost", &all), 0);
    assert_eq!(bound_roles("other-ns", "bot", &all), 0);
    let sa: ServiceAccount = parse(&format!(r"{{{}}}", meta("bot", true)));
    let row = ok(
        rows::service_account_with(&sa, Cell::Number(2)),
        KindList::ServiceAccounts,
    );
    assert_eq!(
        row.cells,
        [text("bot"), text("shop"), Cell::Number(2), created()]
    );
}

#[test]
fn service_account_rows_are_unknown_when_a_binding_list_is_missing() {
    // provenance: rule A1: with one binding list missing, a count would be too low.
    use super::join::Aux;
    let sa: ServiceAccount = parse(&format!(r"{{{}}}", meta("bot", true)));
    let rows = rows::service_account_rows(
        &[sa],
        &[Aux::Ready(vec![]), Aux::Unavailable("forbidden".to_owned())],
    )
    .expect("rows");
    assert!(matches!(rows[0].cells.get(2), Some(Cell::Unknown { .. })));
}

#[test]
fn a_row_with_a_different_number_of_cells_than_columns_is_refused() {
    // provenance: the converter guard: a shifted row must never reach the screen.
    use super::common::converted;
    use kubecortex_core::ResourceKind;
    let meta: kubecortex_kube::k8s_openapi::apimachinery::pkg::apis::meta::v1::ObjectMeta =
        serde_json::from_str(r#"{"name":"x","namespace":"n"}"#).expect("meta");
    let result = converted(ResourceKind::ConfigMap, 4, &meta, |_| Ok(vec![Cell::None]));
    assert!(result.1.is_err());
}

#[test]
fn an_autoscaler_over_its_target_is_a_warning() {
    // provenance: HorizontalPodAutoscaler v2 reference: above the utilisation target the
    // controller adds replicas. Worth a look, not a failure: 85% of a 70% target is `Warn`; 70%
    // of 70% is on target and `Ok`.
    let row_at = |now: u32| {
        let json = format!(
            r#"{{{},"spec":{{"scaleTargetRef":{{"kind":"Deployment","name":"api"}},"maxReplicas":6,
            "metrics":[{{"type":"Resource","resource":{{"name":"cpu","target":{{"type":"Utilization",
            "averageUtilization":70}}}}}}]}},
            "status":{{"currentReplicas":3,"desiredReplicas":3,"currentMetrics":[{{"type":"Resource",
            "resource":{{"name":"cpu","current":{{"averageUtilization":{now}}}}}}}]}}}}"#,
            meta("api", true)
        );
        ok(
            rows::hpa(&parse::<HorizontalPodAutoscaler>(&json)),
            KindList::Autoscalers,
        )
        .cells[5]
            .clone()
    };
    assert_eq!(row_at(85), status(Tone::Warn, "85% / 70%"));
    assert_eq!(row_at(70), status(Tone::Ok, "70% / 70%"));
}
