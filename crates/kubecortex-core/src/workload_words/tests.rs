use super::*;
use crate::ContextId;
use serde_json::json;

fn target(kind: ResourceKind, name: &str, ns: &str) -> GatedPatchTarget {
    crate::ObjectRef {
        context: ContextId("staging-eu".into()),
        namespace: Some(ns.into()),
        kind,
        name: name.into(),
    }
    .patch_target()
}

fn cron_facts(helm: bool) -> ActionFacts {
    let mut annotations = json!({});
    if helm {
        annotations = json!({"meta.helm.sh/release-name": "ledger-sync"});
    }
    ActionFacts::read(&json!({
        "metadata": {"name": "ledger-export", "annotations": annotations},
        "spec": {"schedule": "0 * * * *", "concurrencyPolicy": "Forbid", "suspend": false,
                 "jobTemplate": {"spec": {"template": {"spec": {"containers": [
                    {"name": "export", "image": "registry.example.com/ledger-export:2.0.1"}]}}}}}
    }))
}

#[test]
fn trigger_says_what_the_mock_says_and_nothing_it_cannot_know() {
    // derived: design/mock/NOTES.md, "Trigger now" (name fixed before the dry run; a suspended
    // CronJob stays suspended; concurrencyPolicy applies to scheduled runs only; the Job is
    // created outside Git and owned by the CronJob) and the Kubernetes CronJob docs
    // (concurrencyPolicy, suspend: "does not apply to already started executions").
    let t = target(ResourceKind::CronJob, "ledger-export", "ledger-sync");
    let a = WorkloadAction::TriggerCronJob {
        job_name: "ledger-export-manual-1407".into(),
    };
    let w = workload_words(&a, &t, &cron_facts(true));
    assert!(w.effect.starts_with(
        "Creates Job ledger-sync/ledger-export-manual-1407 from spec.jobTemplate of CronJob \
         ledger-export, the template its schedule (0 * * * *) uses."
    ));
    assert!(
        w.effect
            .contains("cronjob.kubernetes.io/instantiate: manual")
    );
    assert_eq!(
        w.view.rows,
        [
            (
                "Creates".to_owned(),
                "Job ledger-sync/ledger-export-manual-1407".to_owned()
            ),
            (
                "Runs".to_owned(),
                "registry.example.com/ledger-export:2.0.1".to_owned()
            ),
        ]
    );
    // The mock draws the concurrency line as a muted line under the table and "Created outside
    // Git" as a plain notice, not as warnings.
    let muted = w.view.muted.as_deref().unwrap_or_default();
    assert!(muted.contains("concurrencyPolicy Forbid applies to scheduled runs"));
    assert!(!muted.contains("suspended"));
    assert_eq!(w.notes, Vec::<String>::new());
    assert!(
        w.view.notes[0].starts_with(
            "Created outside Git: the Job is not in Helm release ledger-sync's manifest"
        )
    );
    // An unowned, suspended CronJob: the suspended sentence, no Git sentence.
    let mut facts = cron_facts(false);
    facts.suspended = true;
    let w = workload_words(&a, &t, &facts);
    assert!(
        w.view
            .muted
            .as_deref()
            .unwrap_or_default()
            .starts_with("This CronJob is suspended.")
    );
    assert_eq!(w.view.notes, Vec::<String>::new());
}

#[test]
fn resume_names_the_missed_run_only_without_a_starting_deadline() {
    // derived: Kubernetes CronJob docs: with no startingDeadlineSeconds a missed run may still
    // start late (the controller checks missed schedules since the last one); the mock's Resume
    // text says so. With a deadline the sentence changes, since the deadline bounds it.
    let t = target(ResourceKind::CronJob, "cart-cleanup", "cart");
    let mut facts = cron_facts(false);
    let w = workload_words(&WorkloadAction::ResumeCronJob, &t, &facts);
    assert!(w.effect.contains("no startingDeadlineSeconds"));
    facts.starting_deadline = Some(300);
    let w = workload_words(&WorkloadAction::ResumeCronJob, &t, &facts);
    assert!(!w.effect.contains("no startingDeadlineSeconds"));
    assert!(
        w.effect
            .contains("counted against its startingDeadlineSeconds")
    );
}

#[test]
fn suspend_warns_per_owner() {
    // derived: the mock's w40OwnWarn: Helm merges the chart's old and new manifests into the live
    // object; Flux and Argo CD may revert. Wording of the GitOps warning is
    // ManagedByReading::warning_for's.
    let t = target(ResourceKind::CronJob, "ledger-export", "ledger-sync");
    let helm = workload_words(&WorkloadAction::SuspendCronJob, &t, &cron_facts(true));
    assert!(
        helm.effect
            .starts_with("Sets spec.suspend to true on CronJob ledger-sync/ledger-export.")
    );
    assert!(helm.notes[0].contains("Installed by Helm release ledger-sync"));
    assert!(helm.notes[0].contains("helm upgrade merges"));
    let mut flux = cron_facts(false);
    flux.object.managed_by = Some(ManagedBy::Flux {
        kind: crate::FluxKind::Kustomization,
        name: "checkout".into(),
    });
    let w = workload_words(&WorkloadAction::SuspendCronJob, &t, &flux);
    assert!(w.notes[0].contains("Managed by Flux Kustomization checkout"));
    assert!(!w.notes[0].contains("helm upgrade"));
    let none = workload_words(&WorkloadAction::SuspendCronJob, &t, &cron_facts(false));
    assert_eq!(none.notes, Vec::<String>::new());
}

fn deployment_facts() -> ActionFacts {
    let object = json!({
        "metadata": {"name": "checkout-api", "annotations": {"deployment.kubernetes.io/revision": "12"}},
        "spec": {"replicas": 3,
                 "strategy": {"type": "RollingUpdate", "rollingUpdate": {"maxUnavailable": "25%", "maxSurge": 1}},
                 "template": {"spec": {"containers": [
                     {"name": "api", "image": "registry.example.com/checkout-api:4.12.0"},
                     {"name": "envoy", "image": "registry.example.com/envoy-sidecar:1.31.2"}]}}}
    });
    ActionFacts::read(&object)
}

fn change() -> WorkloadAction {
    WorkloadAction::SetImage {
        changes: vec![ImageChange {
            container: "api".into(),
            from: "registry.example.com/checkout-api:4.12.0".into(),
            to: "registry.example.com/checkout-api:4.12.1".into(),
        }],
    }
}

#[test]
fn set_image_lists_every_container_and_changes_only_the_named_one() {
    // derived: mock NOTES.md "Set image": a table of every container with its current image and
    // the new one ("unchanged" for the rest); the effect names the one container.
    let t = target(ResourceKind::Deployment, "checkout-api", "checkout");
    let w = workload_words(&change(), &t, &deployment_facts());
    assert_eq!(
        w.effect,
        "Changes the image of container api in the pod template of Deployment checkout/checkout-api. \
         The pod template changes, so the controller starts a rollout. Nothing else in the spec changes."
    );
    assert_eq!(
        w.view.images,
        [
            ImageRow {
                container: "api".into(),
                current: "registry.example.com/checkout-api:4.12.0".into(),
                new: Some("registry.example.com/checkout-api:4.12.1".into()),
            },
            ImageRow {
                container: "envoy".into(),
                current: "registry.example.com/envoy-sidecar:1.31.2".into(),
                new: None,
            },
        ]
    );
}

#[test]
fn a_deployment_rollout_states_the_revision_only_when_it_was_read() {
    // derived: Kubernetes Deployment docs: a template change creates a new ReplicaSet and
    // `deployment.kubernetes.io/revision` counts them, so the next is one higher; defaults of
    // maxUnavailable and maxSurge are 25% (docs, "Rolling Update Deployment"); Recreate stops
    // every old pod first, so "the old ones keep serving" would be false there.
    let t = target(ResourceKind::Deployment, "checkout-api", "checkout");
    let r = workload_words(&change(), &t, &deployment_facts())
        .view
        .rollout
        .unwrap_or_default();
    assert!(r.starts_with("A new ReplicaSet (revision 13) is created and the 3 pods are replaced"));
    assert!(r.contains("maxUnavailable 25%, maxSurge 1"));
    assert!(r.contains("The old ReplicaSet (revision 12) stays, so Roll back works."));
    assert!(r.contains("ImagePullBackOff on the new pods while the old ones keep serving"));
    let mut facts = deployment_facts();
    facts.revision = None;
    let r = workload_words(&change(), &t, &facts)
        .view
        .rollout
        .unwrap_or_default();
    assert!(r.starts_with("A new ReplicaSet is created"));
    assert!(!r.contains("revision"));
    let mut recreate = deployment_facts();
    recreate.strategy_type = Some("Recreate".into());
    let r = workload_words(&change(), &t, &recreate)
        .view
        .rollout
        .unwrap_or_default();
    assert!(r.contains("Recreate") && !r.contains("keep serving"));
}

#[test]
fn an_on_delete_workload_starts_no_rollout() {
    // derived: Kubernetes StatefulSet and DaemonSet docs: with updateStrategy OnDelete the
    // controller does not replace pods after a template change; each is replaced when deleted.
    let facts = ActionFacts::read(&json!({
        "metadata": {"name": "fraud-score"},
        "spec": {"updateStrategy": {"type": "OnDelete"},
                 "template": {"spec": {"containers": [{"name": "fraud-score", "image": "r.example.com/f:2.1.0"}]}}}
    }));
    for kind in [ResourceKind::StatefulSet, ResourceKind::DaemonSet] {
        let t = target(kind, "fraud-score", "payments");
        let r = workload_words(&change(), &t, &facts)
            .view
            .rollout
            .unwrap_or_default();
        assert!(r.contains("no pod is replaced now"), "{kind}");
    }
}

#[test]
fn a_statefulset_with_a_partition_replaces_only_the_pods_above_it() {
    // derived: StatefulSet docs, "Partitions": pods with an ordinal >= partition get the new
    // template; the others keep the old one.
    let facts = ActionFacts::read(&json!({
        "metadata": {"name": "fraud-score"},
        "spec": {"updateStrategy": {"type": "RollingUpdate", "rollingUpdate": {"partition": 1}},
                 "template": {"spec": {"containers": [{"name": "fraud-score", "image": "r.example.com/f:2.1.0"}]}}}
    }));
    let t = target(ResourceKind::StatefulSet, "fraud-score", "payments");
    let r = workload_words(&change(), &t, &facts)
        .view
        .rollout
        .unwrap_or_default();
    assert!(r.starts_with("Only pods numbered 1 and up are replaced"));
}

#[test]
fn a_helm_owned_image_change_says_what_helm_does() {
    // derived: the mock's Helm warning for Set image: the image comes from the chart's values; the
    // next helm upgrade that changes it replaces yours, and helm rollback restores the stored
    // revision's image.
    let mut facts = deployment_facts();
    facts.object.managed_by = Some(ManagedBy::Helm {
        release: "edge-proxy".into(),
    });
    let t = target(ResourceKind::Deployment, "edge-proxy", "edge");
    let w = workload_words(&change(), &t, &facts);
    assert!(w.notes[0].starts_with("The image you set here is a live change"));
    assert!(w.notes[0].contains("helm rollback restores the stored revision's image"));
}

#[test]
fn an_argo_application_of_a_helm_chart_gets_both_owner_notes() {
    // derived: design/mock/NOTES.md, "Set image, owned by ... Argo CD and Helm
    // (payments-gateway)", and `w40OwnWarn` in design/mock/index.html, which writes one note per
    // owner. Argo CD's tracking-id annotation names the owner; Helm's release-name annotation
    // stays on an object an Argo CD Application installed from a chart, and a helm upgrade still
    // merges into it.
    let t = target(ResourceKind::Deployment, "payments-gateway", "payments");
    let facts = ActionFacts::read(&json!({
        "metadata": {"name": "payments-gateway", "annotations": {
            "argocd.argoproj.io/tracking-id": "payments-gateway:apps/Deployment:payments/payments-gateway",
            "meta.helm.sh/release-name": "payments-gateway"}},
        "spec": {"template": {"spec": {"containers": [
            {"name": "gateway", "image": "registry.example.com/payments-gateway:7.0.0"}]}}}
    }));
    let change = WorkloadAction::SetImage {
        changes: vec![ImageChange {
            container: "gateway".into(),
            from: "registry.example.com/payments-gateway:7.0.0".into(),
            to: "registry.example.com/payments-gateway:7.0.1".into(),
        }],
    };
    let w = workload_words(&change, &t, &facts);
    assert_eq!(w.notes.len(), 2);
    assert!(w.notes[0].contains("Managed by Argo CD application payments-gateway."));
    assert!(w.notes[1].starts_with("Installed by Helm release payments-gateway."));
    assert!(w.notes[1].contains("helm upgrade merges the chart's old and new manifests"));
    // Helm alone: one note, with the merge sentence.
    let helm_only = ActionFacts::read(&json!({
        "metadata": {"annotations": {"meta.helm.sh/release-name": "edge-proxy"}},
        "spec": {"template": {"spec": {"containers": [
            {"name": "gateway", "image": "registry.example.com/payments-gateway:7.0.0"}]}}}
    }));
    let w = workload_words(&change, &t, &helm_only);
    assert_eq!(w.notes.len(), 1);
    assert!(w.notes[0].contains("Installed by Helm release edge-proxy."));
}
