//! Wave 30: the health KubeCortex AI finds from an object's own status ([`found_health`]).
//!
//! provenance: derived. Each status below is hand-written in the shape the Kubernetes API
//! reference gives for the kind (apps/v1 `DeploymentStatus` with `replicas`,
//! `updatedReplicas`, `availableReplicas` and the `Progressing` condition whose reason
//! `ProgressDeadlineExceeded` marks a stuck rollout; batch/v1 `JobStatus` conditions `Complete`
//! and `Failed`; v1 `PodStatus` `phase` and `containerStatuses[].state.waiting.reason`), and each
//! expected value is what the rule in the module documentation says of it, worked by hand here.
//! The names are fictional.

use super::found_health::{Found, FoundHealth, found_health};
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn of(kind: &str, object: Value) -> Found {
    let fields: BTreeMap<String, Value> = match object {
        Value::Object(map) => map.into_iter().collect(),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) | Value::Array(_) => {
            BTreeMap::new()
        }
    };
    found_health(kind, &fields)
}

fn health(kind: &str, object: Value) -> FoundHealth {
    of(kind, object).health
}

#[test]
fn a_deployment_with_every_replica_updated_and_available_is_healthy() {
    // 3 wanted, 3 in total, 3 updated, 3 available: no check of `kubectl rollout status` waits.
    let d = json!({"spec": {"replicas": 3}, "status": {"replicas": 3, "updatedReplicas": 3, "availableReplicas": 3}});
    assert_eq!(health("Deployment", d), FoundHealth::Healthy);
}

#[test]
fn a_deployment_mid_rollout_is_progressing_and_says_how_far() {
    // 3 wanted, 1 updated: "1 of 3 replicas updated".
    let d = json!({"spec": {"replicas": 3}, "status": {"replicas": 4, "updatedReplicas": 1, "availableReplicas": 3}});
    let found = of("Deployment", d);
    assert_eq!(found.health, FoundHealth::Progressing);
    assert_eq!(found.why.as_deref(), Some("1 of 3 replicas updated"));
}

#[test]
fn a_deployment_past_its_progress_deadline_is_degraded() {
    let d = json!({"spec": {"replicas": 2}, "status": {"replicas": 2, "updatedReplicas": 1,
        "conditions": [{"type": "Progressing", "status": "False", "reason": "ProgressDeadlineExceeded"}]}});
    assert_eq!(health("Deployment", d), FoundHealth::Degraded);
}

#[test]
fn a_deployment_without_replicas_in_its_spec_wants_one() {
    // apps/v1: spec.replicas defaults to 1. Absent status counts are zero (omitempty).
    let d = json!({"spec": {}, "status": {}});
    let found = of("Deployment", d);
    assert_eq!(found.health, FoundHealth::Progressing);
    assert_eq!(found.why.as_deref(), Some("0 of 1 replicas updated"));
}

#[test]
fn a_replicaset_short_of_ready_pods_is_progressing() {
    let rs = json!({"spec": {"replicas": 2}, "status": {"replicas": 2, "readyReplicas": 1}});
    let found = of("ReplicaSet", rs);
    assert_eq!(found.health, FoundHealth::Progressing);
    assert_eq!(found.why.as_deref(), Some("1 of 2 pods ready"));
    let rs = json!({"spec": {"replicas": 0}, "status": {"replicas": 0}});
    assert_eq!(
        health("ReplicaSet", rs),
        FoundHealth::Healthy,
        "scaled to 0"
    );
}

#[test]
fn a_statefulset_and_a_daemonset_follow_their_counts() {
    let ss = json!({"spec": {"replicas": 2}, "status": {"readyReplicas": 2, "updatedReplicas": 2, "currentRevision": "db-7", "updateRevision": "db-7"}});
    assert_eq!(health("StatefulSet", ss), FoundHealth::Healthy);
    let ss = json!({"spec": {"replicas": 2}, "status": {"readyReplicas": 2, "updatedReplicas": 1, "currentRevision": "db-6", "updateRevision": "db-7"}});
    assert_eq!(health("StatefulSet", ss), FoundHealth::Progressing);
    let ds = json!({"status": {"desiredNumberScheduled": 3, "updatedNumberScheduled": 3, "numberAvailable": 2}});
    let found = of("DaemonSet", ds);
    assert_eq!(found.health, FoundHealth::Progressing);
    assert_eq!(found.why.as_deref(), Some("2 of 3 nodes available"));
}

#[test]
fn a_job_is_complete_failed_or_running_by_its_conditions() {
    let done = json!({"status": {"conditions": [{"type": "Complete", "status": "True"}]}});
    assert_eq!(health("Job", done), FoundHealth::Healthy);
    let failed = json!({"status": {"failed": 2, "conditions": [{"type": "Failed", "status": "True", "reason": "BackoffLimitExceeded"}]}});
    let found = of("Job", failed);
    assert_eq!(found.health, FoundHealth::Degraded);
    assert_eq!(found.why.as_deref(), Some("Failed: BackoffLimitExceeded"));
    let running = json!({"status": {"active": 1}});
    assert_eq!(health("Job", running), FoundHealth::Progressing);
}

#[test]
fn a_crash_looping_pod_is_degraded_with_its_restarts() {
    let pod = json!({"status": {"phase": "Running", "containerStatuses": [
        {"name": "api", "ready": false, "restartCount": 7, "state": {"waiting": {"reason": "CrashLoopBackOff"}}}]}});
    let found = of("Pod", pod);
    assert_eq!(found.health, FoundHealth::Degraded);
    assert_eq!(found.why.as_deref(), Some("CrashLoopBackOff, 7 restarts"));
}

#[test]
fn an_image_that_cannot_be_pulled_is_degraded() {
    let pod = json!({"status": {"phase": "Pending", "containerStatuses": [
        {"name": "api", "ready": false, "restartCount": 0, "state": {"waiting": {"reason": "ImagePullBackOff"}}}]}});
    let found = of("Pod", pod);
    assert_eq!(found.health, FoundHealth::Degraded);
    assert_eq!(found.why.as_deref(), Some("ImagePullBackOff"));
}

#[test]
fn a_pod_follows_its_phase_and_readiness() {
    let ready = json!({"status": {"phase": "Running", "containerStatuses": [{"name": "api", "ready": true, "restartCount": 0, "state": {"running": {}}}]}});
    assert_eq!(health("Pod", ready), FoundHealth::Healthy);
    let starting = json!({"status": {"phase": "Running", "containerStatuses": [{"name": "api", "ready": false, "restartCount": 0, "state": {"running": {}}}]}});
    assert_eq!(health("Pod", starting), FoundHealth::Progressing);
    assert_eq!(
        health("Pod", json!({"status": {"phase": "Pending"}})),
        FoundHealth::Progressing
    );
    assert_eq!(
        health("Pod", json!({"status": {"phase": "Succeeded"}})),
        FoundHealth::Healthy
    );
    assert_eq!(
        health("Pod", json!({"status": {"phase": "Failed"}})),
        FoundHealth::Degraded
    );
}

#[test]
fn a_kind_without_a_rule_or_without_a_status_is_unknown() {
    assert_eq!(
        health("ConfigMap", json!({"status": {}})),
        FoundHealth::Unknown
    );
    assert_eq!(
        health("Deployment", json!({"spec": {}})),
        FoundHealth::Unknown
    );
    assert_eq!(
        health("CronJob", json!({"status": {}})),
        FoundHealth::Unknown
    );
    assert_eq!(
        health("Pod", json!({"status": {"phase": "Weird"}})),
        FoundHealth::Unknown
    );
    assert_eq!(FoundHealth::Unknown.word(), "Unknown");
}

#[test]
fn a_cronjobs_last_run_is_its_job_with_the_largest_schedule_minute() {
    // Derived: the CronJob controller names Jobs `<cronjob>-<minutes since the epoch>`.
    // 29421900 > 29421840, and a Job named otherwise is not compared.
    let jobs = [
        "nightly-report-29421840",
        "nightly-report-29421900",
        "nightly-report-manual",
    ];
    assert_eq!(
        super::found_health::newest_job("nightly-report", jobs),
        Some("nightly-report-29421900")
    );
    assert_eq!(
        super::found_health::newest_job("nightly-report", ["other-1"]),
        None
    );
}

mod in_the_tree {
    //! provenance: derived. The walk reads the declared workload kinds too (to find their health)
    //! and gives each owned node the health found from its own status; a `CronJob`'s is its
    //! newest Job's (by the controller's naming), said as its last run.
    use super::super::json::tests::object;
    use super::super::*;
    use crate::operators::OwnerMark;
    use serde_json::{Value, json};

    fn obj(kind: OwnedKind, name: &str, owner: Option<(&str, &str)>, fields: Value) -> OwnedObject {
        let mut o = object("shop", name, "1", fields);
        if let Some((k, n)) = owner {
            o.lifecycle.owners = vec![OwnerMark {
                kind: k.to_owned(),
                name: n.to_owned(),
            }];
        }
        OwnedObject::from_object(kind, &o)
    }

    fn declared(kind: &str, name: &str) -> ArgoResource {
        ArgoAppDetail::from_object(&object(
            "argocd",
            "a",
            "1",
            json!({"status": {"resources": [{"kind": kind, "namespace": "shop", "name": name,
                                             "version": "v1", "status": "Synced"}]}}),
        ))
        .resources
        .into_iter()
        .next()
        .expect("one declared resource")
    }

    #[test]
    fn a_declared_deployment_gets_the_health_found_from_its_status() {
        // 2 wanted, 2 updated, 0 available: "0 of 2 updated replicas available", Progressing.
        let deps = [obj(
            OwnedKind::Deployment,
            "api",
            None,
            json!({"spec": {"replicas": 2}, "status": {"replicas": 2, "updatedReplicas": 2}}),
        )];
        let pods = [obj(
            OwnedKind::Pod,
            "api-1",
            Some(("Deployment", "api")),
            json!({"status": {"phase": "Running", "containerStatuses": [{"name": "a", "ready": false,
                "restartCount": 3, "state": {"waiting": {"reason": "CrashLoopBackOff"}}}]}}),
        )];
        let tree = owned_tree(
            &[declared("Deployment", "api")],
            "shop",
            &[
                (OwnedKind::Deployment, KindRead::Rows(&deps)),
                (OwnedKind::Pod, KindRead::Rows(&pods)),
            ],
        );
        let found = tree.found_of("Deployment/shop/api").expect("found");
        assert_eq!(found.health, FoundHealth::Progressing);
        assert_eq!(
            found.why.as_deref(),
            Some("0 of 2 updated replicas available")
        );
        let pod = tree.nodes.first().expect("the pod");
        assert_eq!(pod.found.health, FoundHealth::Degraded);
        assert_eq!(
            pod.found.why.as_deref(),
            Some("CrashLoopBackOff, 3 restarts")
        );
    }

    #[test]
    fn a_declared_cronjob_gets_its_last_runs_health() {
        let failed = json!({"status": {"conditions": [{"type": "Failed", "status": "True", "reason": "BackoffLimitExceeded"}]}});
        let done = json!({"status": {"conditions": [{"type": "Complete", "status": "True"}]}});
        let jobs = [
            obj(
                OwnedKind::Job,
                "nightly-29421840",
                Some(("CronJob", "nightly")),
                done,
            ),
            obj(
                OwnedKind::Job,
                "nightly-29421900",
                Some(("CronJob", "nightly")),
                failed,
            ),
        ];
        let tree = owned_tree(
            &[declared("CronJob", "nightly")],
            "shop",
            &[(OwnedKind::Job, KindRead::Rows(&jobs))],
        );
        let found = tree.found_of("CronJob/shop/nightly").expect("found");
        assert_eq!(found.health, FoundHealth::Degraded);
        assert_eq!(
            found.why.as_deref(),
            Some("Last run nightly-29421900: Failed: BackoffLimitExceeded")
        );
    }

    #[test]
    fn a_declared_kind_without_a_rule_or_not_read_has_nothing_found() {
        let tree = owned_tree(
            &[declared("Service", "api"), declared("Deployment", "web")],
            "shop",
            &[],
        );
        assert!(tree.found_of("Service/shop/api").is_none());
        assert!(
            tree.found_of("Deployment/shop/web").is_none(),
            "Deployments not read"
        );
    }
}
