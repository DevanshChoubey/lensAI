//! provenance: derived from the approved Wave 24 mock (`W24_DLG` in design/mock/index.html) for
//! the wording, and from the Kubernetes docs (read 2026-12-05) for what each delete, scale and
//! restart does: kubernetes.io/docs/concepts/workloads/controllers/statefulset (`OnDelete`,
//! partition, volume claim retention), .../architecture/garbage-collection (background
//! deletion), .../overview/working-with-objects/finalizers. All names are fictional.

use super::*;
use crate::{ContextId, ObjectRef};
use serde_json::json;

fn target(kind: ResourceKind) -> GatedPatchTarget {
    ObjectRef {
        context: ContextId("staging-eu".into()),
        namespace: kind.is_namespaced().then(|| "ledger-sync".to_owned()),
        kind,
        name: "ledger-cache".into(),
    }
    .patch_target()
}

fn custom(group: &str, kind: &str) -> GatedPatchTarget {
    GatedPatchTarget {
        group: group.into(),
        version: "v1".into(),
        kind: kind.into(),
        plural: format!("{}s", kind.to_lowercase()),
        ..target(ResourceKind::ConfigMap)
    }
}

fn delete(kind: ResourceKind, facts: &ObjectFacts) -> OpWords {
    op_words(ObjectOp::Delete, &target(kind), facts)
}

#[test]
fn nodes_and_custom_resource_definitions_have_no_delete() {
    // derived: owner decision 3 of Wave 24, approved 2026-12-05.
    for kind in ResourceKind::ALL {
        let refused = ObjectOp::Delete.refusal(&target(kind)).is_some();
        let expected = matches!(
            kind,
            ResourceKind::Node | ResourceKind::Pod | ResourceKind::Event
        );
        assert_eq!(refused, expected, "{kind}");
    }
    let crd = custom("apiextensions.k8s.io", "CustomResourceDefinition");
    assert!(ObjectOp::Delete.refusal(&crd).is_some());
    assert_eq!(
        ObjectOp::Delete.refusal(&custom("example.com", "Node")),
        None
    );
}

#[test]
fn scale_and_restart_are_for_the_kinds_that_have_them() {
    let scale = ObjectOp::Scale { replicas: 3 };
    assert_eq!(scale.refusal(&target(ResourceKind::StatefulSet)), None);
    assert!(scale.refusal(&target(ResourceKind::DaemonSet)).is_some());
    assert_eq!(
        ObjectOp::Restart.refusal(&target(ResourceKind::DaemonSet)),
        None
    );
    assert!(
        ObjectOp::Restart
            .refusal(&target(ResourceKind::Job))
            .is_some()
    );
    // derived: `spec.replicas` is an int32.
    let huge = ObjectOp::Scale { replicas: u32::MAX };
    assert!(huge.refusal(&target(ResourceKind::StatefulSet)).is_some());
}

#[test]
fn scale_to_zero_and_delete_are_destructive() {
    // derived: rule A4.
    assert_eq!(ObjectOp::Delete.risk(), ActionRisk::Destructive);
    assert_eq!(
        ObjectOp::Scale { replicas: 0 }.risk(),
        ActionRisk::Destructive
    );
    assert_eq!(ObjectOp::Scale { replicas: 1 }.risk(), ActionRisk::Write);
    assert_eq!(ObjectOp::Restart.risk(), ActionRisk::Write);
}

#[test]
fn a_statefulset_delete_says_what_happens_to_its_claims() {
    let plain = delete(ResourceKind::StatefulSet, &ObjectFacts::default());
    assert_eq!(
        plain.effect,
        "The StatefulSet and its pods are deleted. Nothing recreates them. Its volume claims and \
         their data stay."
    );
    assert_eq!(plain.notes, [""; 0]);
    let facts = ObjectFacts::read(&json!({
        "spec": {"persistentVolumeClaimRetentionPolicy": {"whenDeleted": "Delete"}}
    }));
    assert!(
        delete(ResourceKind::StatefulSet, &facts)
            .effect
            .ends_with("Its volume claims are deleted too, as its retention policy says.")
    );
}

#[test]
fn something_that_may_recreate_it_is_named_and_never_denied() {
    let facts = ObjectFacts::read(&json!({"metadata": {
        "annotations": {"argocd.argoproj.io/tracking-id": "pay:apps/Deployment:pay/api"},
        "ownerReferences": [
            {"kind": "Other", "name": "x"},
            {"kind": "Rollout", "name": "api", "controller": true}
        ]
    }}));
    let words = delete(ResourceKind::Deployment, &facts);
    assert_eq!(words.effect, "The Deployment and its pods are deleted.");
    assert_eq!(
        words.notes,
        [
            "Argo CD manages this object and may create it again. To remove it for good, remove \
             it from Git.",
            "Rollout api owns this object and may create it again.",
        ]
    );
}

#[test]
fn finalizers_and_a_delete_under_way_are_named() {
    let facts = ObjectFacts::read(&json!({"metadata": {
        "finalizers": ["kubernetes.io/pvc-protection"],
        "deletionTimestamp": "2026-12-05T10:00:00Z"
    }}));
    assert_eq!(
        delete(ResourceKind::PersistentVolumeClaim, &facts).notes,
        [
            "It is already being deleted.",
            "It stays as Terminating until these finalizers are removed: \
             kubernetes.io/pvc-protection.",
        ]
    );
}

#[test]
fn a_namespace_delete_says_everything_goes() {
    let words = delete(ResourceKind::Namespace, &ObjectFacts::default());
    assert!(
        words
            .effect
            .starts_with("Everything in the namespace is deleted")
    );
    assert!(words.effect.ends_with("This cannot be undone."));
}

#[test]
fn a_custom_kind_is_not_taken_for_a_built_in_one() {
    let words = op_words(
        ObjectOp::Delete,
        &custom("serving.example.com", "Service"),
        &ObjectFacts::default(),
    );
    assert_eq!(
        words.effect,
        "The Service is deleted. What its controller created for it may be deleted too."
    );
}

#[test]
fn a_restart_says_which_pods_change() {
    let set = target(ResourceKind::StatefulSet);
    let restart = |spec: Value| {
        op_words(
            ObjectOp::Restart,
            &set,
            &ObjectFacts::read(&json!({"spec": spec})),
        )
        .effect
    };
    assert_eq!(
        restart(
            json!({"updateStrategy": {"type": "RollingUpdate", "rollingUpdate": {"partition": 0}}})
        ),
        "Every pod is replaced, following the StatefulSet's update strategy."
    );
    assert!(
        restart(json!({"updateStrategy": {"type": "OnDelete"}})).contains("no pod is replaced now")
    );
    assert!(
        restart(json!({"updateStrategy": {"rollingUpdate": {"partition": 2}}}))
            .starts_with("Only pods numbered 2 and up are replaced")
    );
}

#[test]
fn a_scale_says_from_what_to_what_and_what_stays() {
    let set = target(ResourceKind::StatefulSet);
    let scale = |now: Option<i64>, replicas| {
        let facts = ObjectFacts {
            replicas: now,
            ..ObjectFacts::default()
        };
        op_words(ObjectOp::Scale { replicas }, &set, &facts).effect
    };
    assert_eq!(scale(Some(2), 3), "Changes the replicas from 2 to 3.");
    assert_eq!(
        scale(Some(3), 2),
        "Changes the replicas from 3 to 2. The volume claims of removed pods stay."
    );
    assert!(scale(Some(3), 0).contains("All its pods are deleted"));
    // Unknown now: nothing is claimed about the old count.
    assert!(scale(None, 2).starts_with("Sets the replicas to 2."));
}

#[test]
fn every_kind_has_the_plural_its_url_uses() {
    // derived: the Kubernetes API reference's resource paths, read 2026-12-05.
    let got: Vec<&str> = ResourceKind::ALL.iter().map(|k| k.plural()).collect();
    assert_eq!(
        got,
        [
            "pods",
            "namespaces",
            "events",
            "deployments",
            "nodes",
            "statefulsets",
            "daemonsets",
            "jobs",
            "cronjobs",
            "services",
            "ingresses",
            "networkpolicies",
            "configmaps",
            "secrets",
            "horizontalpodautoscalers",
            "persistentvolumeclaims",
            "persistentvolumes",
            "storageclasses",
            "serviceaccounts",
            "rolebindings",
            "clusterrolebindings",
        ]
    );
    let set = target(ResourceKind::StatefulSet);
    assert_eq!((set.group.as_str(), set.version.as_str()), ("apps", "v1"));
    let map = target(ResourceKind::ConfigMap);
    assert_eq!((map.group.as_str(), map.version.as_str()), ("", "v1"));
}
