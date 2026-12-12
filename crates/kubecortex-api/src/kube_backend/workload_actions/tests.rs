//! provenance: derived from the Kubernetes API concepts and reference (read 2026-12-12): a
//! server dry run is the query parameter `dryRun=All`, the writer is named by `fieldManager`;
//! a JSON merge patch is `application/merge-patch+json`, a strategic merge patch
//! `application/strategic-merge-patch+json` (containers merge by their `name` key only in the
//! latter); a create is `POST` to the collection; 409 with reason `AlreadyExists` is a taken name.
//! Answers come from a fake API server; how a real one words them is pending. Objects are
//! fictional.
use super::*;
use kubecortex_core::{ContextId, ImageChange, ObjectRef, QueryErrorKind, ResourceKind};
use kubecortex_kube::test_support::{Seen, fake_api_raw};
use serde_json::json;
use std::sync::Mutex;

fn target(kind: ResourceKind, name: &str) -> GatedPatchTarget {
    ObjectRef {
        context: ContextId("staging-eu".into()),
        namespace: Some("ledger-sync".into()),
        kind,
        name: name.into(),
    }
    .patch_target()
}

async fn cache_of(
    respond: impl Fn(&Seen) -> (u16, Value) + Send + Sync + 'static,
) -> (Arc<ClientCache>, Arc<Mutex<Vec<Seen>>>) {
    let (client, seen) = fake_api_raw(respond);
    let cache = ClientCache::new(std::path::PathBuf::from("/nonexistent/kubeconfig"));
    cache.preload("staging-eu", client).await;
    (cache, seen)
}

fn cronjob(version: &str, suspend: bool) -> Value {
    json!({"apiVersion": "batch/v1", "kind": "CronJob",
        "metadata": {"name": "ledger-export", "namespace": "ledger-sync", "uid": "uid-1",
                     "resourceVersion": version,
                     "annotations": {"meta.helm.sh/release-name": "ledger-sync"}},
        "spec": {"schedule": "0 * * * *", "suspend": suspend, "concurrencyPolicy": "Forbid",
            "jobTemplate": {"spec": {"template": {"spec": {"restartPolicy": "Never",
                "containers": [{"name": "export", "image": "registry.example.com/ledger-export:2.0.1"}]}}}}}})
}

fn deployment(images: &[(&str, &str)]) -> Value {
    let containers: Vec<Value> = images
        .iter()
        .map(|(n, i)| json!({"name": n, "image": i}))
        .collect();
    json!({"apiVersion": "apps/v1", "kind": "Deployment",
        "metadata": {"name": "checkout-api", "namespace": "ledger-sync", "resourceVersion": "77"},
        "spec": {"replicas": 3, "template": {"spec": {"containers": containers}}}})
}

fn status(code: u16, reason: &str) -> (u16, Value) {
    (
        code,
        json!({"apiVersion": "v1", "kind": "Status", "metadata": {}, "status": "Failure",
                  "message": "fictional", "reason": reason, "code": code}),
    )
}

fn body(seen: &Seen) -> Value {
    serde_json::from_str(&seen.body).unwrap()
}

fn calls(seen: &Mutex<Vec<Seen>>, method: &str) -> Vec<Seen> {
    seen.lock()
        .unwrap()
        .iter()
        .filter(|s| s.method == method)
        .cloned()
        .collect()
}

#[tokio::test]
async fn suspend_is_a_merge_patch_bound_to_the_version_with_a_dry_run_first() {
    let (cache, seen) = cache_of(|s| {
        // The server applies the patch: the dry run answer shows spec.suspend true.
        (200, cronjob("9001", s.method == "PATCH"))
    })
    .await;
    let t = target(ResourceKind::CronJob, "ledger-export");
    let preview = preview(&cache, &WorkloadAction::SuspendCronJob, &t)
        .await
        .unwrap();
    assert_eq!(preview.resource_version, "9001");
    assert!(matches!(preview.dry_run, DryRun::Accepted { .. }));
    assert!(
        !preview.facts.suspended,
        "the facts are the object before the change"
    );
    let patches = calls(&seen, "PATCH");
    assert_eq!(patches.len(), 1);
    let p = &patches[0];
    assert_eq!(
        p.path,
        "/apis/batch/v1/namespaces/ledger-sync/cronjobs/ledger-export"
    );
    assert!(
        p.query.contains("dryRun=All") && p.query.contains("fieldManager=kubecortex"),
        "{}",
        p.query
    );
    assert_eq!(p.content_type, "application/merge-patch+json");
    assert_eq!(
        body(p),
        json!({"metadata": {"resourceVersion": "9001"}, "spec": {"suspend": true}})
    );
}

#[tokio::test]
async fn the_real_suspend_has_no_dry_run_and_a_moved_cronjob_is_a_conflict() {
    let (cache, seen) = cache_of(|_| (200, cronjob("9002", true))).await;
    let t = target(ResourceKind::CronJob, "ledger-export");
    let done = execute(
        cache,
        WorkloadAction::SuspendCronJob,
        t.clone(),
        "9001".into(),
    )
    .await;
    assert!(matches!(done, ActionOutcome::Done { .. }), "{done:?}");
    let p = &calls(&seen, "PATCH")[0];
    assert!(!p.query.contains("dryRun"), "{}", p.query);
    assert!(p.query.contains("fieldManager=kubecortex"));
    assert_eq!(body(p)["metadata"]["resourceVersion"], "9001");
    let (cache, _) = cache_of(|_| status(409, "Conflict")).await;
    let moved = execute(cache, WorkloadAction::ResumeCronJob, t, "9001".into()).await;
    assert!(
        matches!(moved, ActionOutcome::Conflict { confirmed_version, .. } if confirmed_version == "9001")
    );
}

fn change(container: &str, from: &str, to: &str) -> ImageChange {
    ImageChange {
        container: container.into(),
        from: from.into(),
        to: to.into(),
    }
}

#[tokio::test]
async fn set_image_is_a_strategic_patch_holding_only_the_changed_containers() {
    // The server's dry run answer: the `api` container has the new image.
    let (cache, seen) = cache_of(|s| {
        let api = if s.method == "PATCH" {
            "r.example.com/api:2"
        } else {
            "r.example.com/api:1"
        };
        (
            200,
            deployment(&[("api", api), ("envoy", "r.example.com/envoy:1")]),
        )
    })
    .await;
    let t = target(ResourceKind::Deployment, "checkout-api");
    let action = WorkloadAction::SetImage {
        changes: vec![change("api", "r.example.com/api:1", "r.example.com/api:2")],
    };
    let preview = preview(&cache, &action, &t).await.unwrap();
    assert!(
        matches!(preview.dry_run, DryRun::Accepted { .. }),
        "{:?}",
        preview.dry_run
    );
    let p = &calls(&seen, "PATCH")[0];
    assert_eq!(p.content_type, "application/strategic-merge-patch+json");
    assert!(p.query.contains("dryRun=All") && p.query.contains("fieldManager=kubecortex"));
    assert_eq!(
        body(p),
        json!({"metadata": {"resourceVersion": "77"},
               "spec": {"template": {"spec": {"containers": [{"name": "api", "image": "r.example.com/api:2"}]}}}})
    );
}

#[tokio::test]
async fn a_dry_run_answer_that_does_not_show_the_new_image_is_not_accepted() {
    // derived: rule A4 fails closed. The server answers with the old image, so the preview
    // cannot claim the change would apply.
    let (cache, _) = cache_of(|_| (200, deployment(&[("api", "r.example.com/api:1")]))).await;
    let t = target(ResourceKind::Deployment, "checkout-api");
    let action = WorkloadAction::SetImage {
        changes: vec![change("api", "r.example.com/api:1", "r.example.com/api:2")],
    };
    let preview = preview(&cache, &action, &t).await.unwrap();
    assert!(matches!(preview.dry_run, DryRun::NotOffered { .. }));
}

#[tokio::test]
async fn a_refused_dry_run_is_rejected_with_the_servers_words() {
    let (cache, _) = cache_of(|s| {
        if s.method == "PATCH" {
            status(403, "Forbidden")
        } else {
            (200, cronjob("1", false))
        }
    })
    .await;
    let t = target(ResourceKind::CronJob, "ledger-export");
    let p = preview(&cache, &WorkloadAction::SuspendCronJob, &t)
        .await
        .unwrap();
    assert!(matches!(p.dry_run, DryRun::Rejected(ref e) if e.kind == QueryErrorKind::Forbidden));
}

#[tokio::test]
async fn trigger_dry_runs_the_create_of_the_job_the_way_kubectl_shapes_it() {
    let (cache, seen) = cache_of(|s| match s.method.as_str() {
        "POST" => (
            201,
            json!({"apiVersion": "batch/v1", "kind": "Job",
            "metadata": {"name": "ledger-export-manual-1407", "namespace": "ledger-sync"}}),
        ),
        _ => (200, cronjob("9001", false)),
    })
    .await;
    let t = target(ResourceKind::CronJob, "ledger-export");
    let action = WorkloadAction::TriggerCronJob {
        job_name: "ledger-export-manual-1407".into(),
    };
    let preview = preview(&cache, &action, &t).await.unwrap();
    assert!(matches!(preview.dry_run, DryRun::Accepted { .. }));
    let posts = calls(&seen, "POST");
    assert_eq!(posts.len(), 1);
    let p = &posts[0];
    assert_eq!(p.path, "/apis/batch/v1/namespaces/ledger-sync/jobs");
    assert!(
        p.query.contains("dryRun=All") && p.query.contains("fieldManager=kubecortex"),
        "{}",
        p.query
    );
    let job = body(p);
    assert_eq!(job["metadata"]["name"], "ledger-export-manual-1407");
    assert_eq!(
        job["metadata"]["annotations"]["cronjob.kubernetes.io/instantiate"],
        "manual"
    );
    assert_eq!(job["metadata"]["ownerReferences"][0]["uid"], "uid-1");
    assert_eq!(job["metadata"]["ownerReferences"][0]["controller"], true);
    assert_eq!(
        job["spec"]["template"]["spec"]["containers"][0]["name"],
        "export"
    );
}

#[tokio::test]
async fn the_real_trigger_creates_without_a_dry_run_only_if_the_cronjob_did_not_move() {
    let t = target(ResourceKind::CronJob, "ledger-export");
    let action = WorkloadAction::TriggerCronJob {
        job_name: "ledger-export-manual-1407".into(),
    };
    let (cache, seen) = cache_of(|s| match s.method.as_str() {
        "POST" => (
            201,
            json!({"metadata": {"name": "ledger-export-manual-1407"}}),
        ),
        _ => (200, cronjob("9001", false)),
    })
    .await;
    let done = execute(cache, action.clone(), t.clone(), "9001".into()).await;
    assert!(matches!(done, ActionOutcome::Done { .. }), "{done:?}");
    let p = &calls(&seen, "POST")[0];
    assert!(!p.query.contains("dryRun") && p.query.contains("fieldManager=kubecortex"));
    // The CronJob is at another version now: nothing is created (rule A5).
    let (cache, seen) = cache_of(|_| (200, cronjob("9005", false))).await;
    let moved = execute(cache, action.clone(), t.clone(), "9001".into()).await;
    assert!(matches!(moved, ActionOutcome::Conflict { .. }), "{moved:?}");
    assert_eq!(calls(&seen, "POST").len(), 0);
}

#[tokio::test]
async fn a_taken_job_name_is_a_typed_failure_not_a_conflict() {
    // derived: Decisions 4 of the wave plan: AlreadyExists is a typed error. A create has no
    // resourceVersion to conflict on, so rule A5's Conflict does not apply.
    let t = target(ResourceKind::CronJob, "ledger-export");
    let action = WorkloadAction::TriggerCronJob {
        job_name: "ledger-export-manual-1407".into(),
    };
    let (cache, _) = cache_of(|s| {
        if s.method == "POST" {
            status(409, "AlreadyExists")
        } else {
            (200, cronjob("9001", false))
        }
    })
    .await;
    let ActionOutcome::Failed(error) = execute(cache, action, t, "9001".into()).await else {
        panic!("a taken name fails");
    };
    assert!(
        error
            .message
            .contains("Job ledger-sync/ledger-export-manual-1407 already exists")
    );
}

#[tokio::test]
async fn nothing_is_sent_without_a_confirmed_version() {
    let (cache, seen) = cache_of(|_| (200, cronjob("1", false))).await;
    let t = target(ResourceKind::CronJob, "ledger-export");
    let out = execute(cache, WorkloadAction::SuspendCronJob, t, String::new()).await;
    assert!(matches!(out, ActionOutcome::Failed(_)));
    assert!(seen.lock().unwrap().is_empty());
}
