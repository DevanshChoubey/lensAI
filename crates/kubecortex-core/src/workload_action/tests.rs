use super::*;
use crate::ContextId;
use std::time::SystemTime;

fn at(text: &str) -> SystemTime {
    SystemTime::try_from(text.parse::<jiff::Timestamp>().expect("a valid timestamp"))
        .expect("a system time")
}

fn target(kind: ResourceKind) -> GatedPatchTarget {
    crate::ObjectRef {
        context: ContextId("staging-eu".into()),
        namespace: kind.is_namespaced().then(|| "ledger-sync".to_owned()),
        kind,
        name: "ledger-export".into(),
    }
    .patch_target()
}

#[test]
fn the_job_name_is_the_cronjob_manual_and_the_utc_time_of_day() {
    // derived: Decisions 4 of docs/plans/2026-12-12-wave-40-gaps.md fixes the rule as
    // `<cronjob>-manual-HHMM`; the mock names it ledger-export-manual-1407 at 14:07. HHMM is
    // zero padded (two digits each), and read in UTC so the name does not depend on the machine.
    assert_eq!(
        manual_job_name("ledger-export", at("2026-12-12T14:07:30Z")).as_deref(),
        Ok("ledger-export-manual-1407")
    );
    assert_eq!(
        manual_job_name("ledger-export", at("2026-12-12T00:05:59Z")).as_deref(),
        Ok("ledger-export-manual-0005")
    );
}

#[test]
fn a_job_name_over_63_characters_is_an_error_not_a_shortened_name() {
    // derived: the Job controller copies the Job's name into the `job-name` label, and a label
    // value is at most 63 characters (Kubernetes docs, "Labels and Selectors"). The suffix
    // `-manual-HHMM` is 12 characters, so a 51 character CronJob name fits exactly (63) and the
    // 52 character maximum of a CronJob name (64) does not.
    let now = at("2026-12-12T14:07:00Z");
    let fits = "a".repeat(51);
    assert_eq!(manual_job_name(&fits, now).map(|n| n.len()), Ok(63));
    let long = "a".repeat(52);
    assert!(matches!(
        manual_job_name(&long, now),
        Err(JobNameError::TooLong { len: 64, .. })
    ));
}

fn cronjob() -> Value {
    json!({
        "apiVersion": "batch/v1", "kind": "CronJob",
        "metadata": {"name": "ledger-export", "namespace": "ledger-sync",
                     "uid": "0b1c2d3e-0000-4000-8000-000000000001", "resourceVersion": "9001"},
        "spec": {
            "schedule": "0 * * * *",
            "jobTemplate": {
                "metadata": {"labels": {"app": "ledger-export"},
                             "annotations": {"team": "ledger", INSTANTIATE_ANNOTATION: "scheduled"}},
                "spec": {"backoffLimit": 2, "template": {"spec": {
                    "restartPolicy": "Never",
                    "containers": [{"name": "export", "image": "registry.example.com/ledger-export:2.0.1"}]}}}
            }
        }
    })
}

#[test]
fn the_job_is_what_kubectl_create_job_from_builds() {
    // derived: kubectl `createJobFromCronJob` (pkg/cmd/create/create_job.go, read 2026-12-12):
    // Job name from the caller; annotations = {cronjob.kubernetes.io/instantiate: manual} plus the
    // template's; labels = jobTemplate labels; one ownerReference {apiVersion batch/v1, kind
    // CronJob, name, uid, controller true} and NO blockOwnerDeletion (it would need the
    // cronjobs/finalizers permission); spec = spec.jobTemplate.spec as it is. The Kubernetes
    // CronJob docs say a Job a CronJob creates has the CronJob's name as prefix; here the name
    // is the one fixed before the dry run. Namespace is the CronJob's.
    let job = job_from_cronjob(&cronjob(), "ledger-export-manual-1407").expect("a job");
    assert_eq!(
        job,
        json!({
            "apiVersion": "batch/v1", "kind": "Job",
            "metadata": {
                "name": "ledger-export-manual-1407",
                "namespace": "ledger-sync",
                "labels": {"app": "ledger-export"},
                // Deliberate difference from kubectl: the marker always reads `manual`, even
                // when the template carries the same key.
                "annotations": {"team": "ledger", INSTANTIATE_ANNOTATION: "manual"},
                "ownerReferences": [{
                    "apiVersion": "batch/v1", "kind": "CronJob", "name": "ledger-export",
                    "uid": "0b1c2d3e-0000-4000-8000-000000000001", "controller": true
                }]
            },
            "spec": {"backoffLimit": 2, "template": {"spec": {
                "restartPolicy": "Never",
                "containers": [{"name": "export", "image": "registry.example.com/ledger-export:2.0.1"}]}}}
        })
    );
    assert!(
        job.pointer("/metadata/ownerReferences/0/blockOwnerDeletion")
            .is_none()
    );
}

#[test]
fn a_template_without_labels_or_annotations_gets_only_the_marker() {
    // derived: kubectl copies nil labels as nil (no `labels` key) and starts the annotation map
    // with the marker.
    let mut cj = cronjob();
    cj["spec"]["jobTemplate"]["metadata"] = json!({});
    let job = job_from_cronjob(&cj, "x-manual-0000").expect("a job");
    assert!(job.pointer("/metadata/labels").is_none());
    assert_eq!(
        job.pointer("/metadata/annotations"),
        Some(&json!({INSTANTIATE_ANNOTATION: "manual"}))
    );
}

#[test]
fn a_cronjob_without_a_uid_or_template_is_an_error() {
    // derived: an owner reference needs the uid (Kubernetes API: OwnerReference.uid is required),
    // and the spec comes from the template, so neither may be guessed.
    let mut cj = cronjob();
    cj["metadata"]
        .as_object_mut()
        .expect("object")
        .remove("uid");
    assert_eq!(
        job_from_cronjob(&cj, "j"),
        Err(JobShapeError::Missing("uid"))
    );
    let mut cj = cronjob();
    cj["spec"]
        .as_object_mut()
        .expect("object")
        .remove("jobTemplate");
    assert_eq!(
        job_from_cronjob(&cj, "j"),
        Err(JobShapeError::Missing("spec.jobTemplate.spec"))
    );
}

#[test]
fn each_action_is_offered_only_for_its_kinds() {
    // derived: Wave 40 plan, area 4: Trigger, Suspend and Resume are for CronJobs; Set image is
    // for Deployments, StatefulSets and DaemonSets (mock NOTES.md, "Set image").
    let change = ImageChange {
        container: "api".into(),
        from: "r.example.com/a:1".into(),
        to: "r.example.com/a:2".into(),
    };
    let set = WorkloadAction::SetImage {
        changes: vec![change],
    };
    let trigger = WorkloadAction::TriggerCronJob {
        job_name: "x-manual-1407".into(),
    };
    assert_eq!(trigger.refusal(&target(ResourceKind::CronJob)), None);
    assert_eq!(
        WorkloadAction::SuspendCronJob.refusal(&target(ResourceKind::CronJob)),
        None
    );
    assert_eq!(
        WorkloadAction::ResumeCronJob.refusal(&target(ResourceKind::CronJob)),
        None
    );
    assert!(
        WorkloadAction::SuspendCronJob
            .refusal(&target(ResourceKind::Deployment))
            .is_some()
    );
    assert!(trigger.refusal(&target(ResourceKind::Job)).is_some());
    for kind in [
        ResourceKind::Deployment,
        ResourceKind::StatefulSet,
        ResourceKind::DaemonSet,
    ] {
        assert_eq!(set.refusal(&target(kind)), None, "{kind}");
    }
    assert!(set.refusal(&target(ResourceKind::CronJob)).is_some());
}

#[test]
fn set_image_refuses_what_the_mock_refuses() {
    // derived: the mock's Next button toasts "No image was changed" when nothing differs and "An
    // image reference has no spaces"; the same container twice would make one change ambiguous.
    let c = |name: &str, to: &str| ImageChange {
        container: name.into(),
        from: "r.example.com/a:1".into(),
        to: to.into(),
    };
    let d = target(ResourceKind::Deployment);
    let refusal = |changes| WorkloadAction::SetImage { changes }.refusal(&d);
    assert!(refusal(vec![]).is_some_and(|m| m.contains("No image was changed")));
    assert!(refusal(vec![c("api", "r.example.com/a:1")]).is_some());
    assert!(refusal(vec![c("api", "r.example.com/a 2")]).is_some());
    assert!(refusal(vec![c("api", "")]).is_some());
    assert!(
        refusal(vec![
            c("api", "r.example.com/a:2"),
            c("api", "r.example.com/a:3")
        ])
        .is_some()
    );
    assert_eq!(refusal(vec![c("api", "r.example.com/a:2")]), None);
}

#[test]
fn a_job_name_that_is_not_a_dns_label_is_refused() {
    // derived: Job names become label values: lower case alphanumerics and '-', not starting or
    // ending with '-'.
    let t = target(ResourceKind::CronJob);
    for bad in ["", "Upper-manual-1407", "x_y", "-x", "x-"] {
        let a = WorkloadAction::TriggerCronJob {
            job_name: bad.into(),
        };
        assert!(a.refusal(&t).is_some(), "{bad:?}");
    }
}
