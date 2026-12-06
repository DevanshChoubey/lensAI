//! The scaling chain. Cases follow the approved mock's states (`design/mock/NOTES.md`,
//! "Scaling and Secret sync"); expected links are `derived` from the rules in wave-11.md: every
//! link comes from an owner reference, a selector or a status field, never a name guess.

use super::tests::{cond, empty_inputs, hpa, info, wl};
use super::*;
use crate::ManagedBy;
use serde_json::json;
use std::time::{Duration, UNIX_EPOCH};

fn orders() -> WorkloadRef {
    wl(ScalableKind::Deployment, "checkout", "orders-worker")
}

fn owner_so() -> OwnerLink {
    OwnerLink {
        api_version: "keda.sh/v1alpha1".into(),
        kind: "ScaledObject".into(),
        name: "orders-worker".into(),
        controller: true,
    }
}

fn so(hpa_name: Option<&str>) -> ScaledObject {
    let mut status = json!({});
    if let Some(n) = hpa_name {
        status = json!({"hpaName": n});
    }
    parse_scaled_object(&json!({
        "metadata": {"name": "orders-worker", "namespace": "checkout", "resourceVersion": "1"},
        "spec": {"scaleTargetRef": {"name": "orders-worker"}},
        "status": status
    }))
    .unwrap()
}

fn claim(name: &str, pool: &str, owner: Option<&str>) -> NodeClaim {
    let mut meta =
        json!({"name": name, "resourceVersion": "1", "labels": {"karpenter.sh/nodepool": pool}});
    if let Some(o) = owner {
        meta["ownerReferences"] = json!([{"apiVersion": "karpenter.sh/v1", "kind": "NodePool", "name": o, "controller": true}]);
    }
    parse_node_claim(&json!({"metadata": meta})).unwrap()
}

fn pool(name: &str) -> NodePool {
    parse_node_pool(&json!({"metadata": {"name": name, "resourceVersion": "1"}})).unwrap()
}

fn pod(name: &str, w: &WorkloadRef) -> PendingPod {
    PendingPod {
        namespace: w.namespace.clone(),
        name: name.to_owned(),
        controller: Some(w.clone()),
        controller_path: format!("Pod to ReplicaSet {}-6d5 to {}", w.name, w.kind.kind_name()),
        scheduled_reason: "Unschedulable".into(),
        scheduled_message: "0/4 nodes are available".into(),
    }
}

fn nominated(pod: &str, claim: &str) -> PodEvent {
    PodEvent {
        namespace: "checkout".into(),
        pod: pod.into(),
        reason: "Nominated".into(),
        message: format!("Pod should schedule on: nodeclaim/{claim}"),
        reporting: "karpenter".into(),
        at: Some(UNIX_EPOCH + Duration::from_secs(10)),
    }
}

fn full() -> ScalingInputs {
    let w = orders();
    let mut i = empty_inputs();
    i.workloads = vec![info(&w, 2, 5, ManagedBy::None)];
    let mut h = hpa(
        "checkout",
        "keda-hpa-orders-worker",
        ("Deployment", "orders-worker"),
        (1, 20),
        (2, 5),
    );
    h.owners = vec![owner_so()];
    i.hpas = ToolRead::Read(vec![h]);
    i.keda = ToolRead::Read(KedaInputs {
        scaled_objects: vec![so(Some("keda-hpa-orders-worker"))],
        auths: vec![],
    });
    i.pending = vec![pod("p1", &w), pod("p2", &w)];
    i.karpenter = ToolRead::Read(KarpenterInputs {
        pools: vec![pool("burst")],
        claims: vec![claim("burst-q9w4z", "burst", None)],
        nodes: vec![],
    });
    i.events = ToolRead::Read(vec![
        nominated("p1", "burst-q9w4z"),
        nominated("p2", "burst-q9w4z"),
    ]);
    i
}

fn fields(l: &LinkState) -> Vec<String> {
    match l {
        LinkState::Established {
            evidence: LinkEvidence::Fields(f),
            ..
        } => f.clone(),
        other @ (LinkState::Established { .. }
        | LinkState::NotEstablished { .. }
        | LinkState::NotApplicable { .. }) => {
            panic!("not a field link: {other:?}")
        }
    }
}

#[test]
fn a_full_chain_names_the_field_behind_every_link() {
    // derived: mock `scaling:orders-worker&pane=expanded`: ScaledObject -(status.hpaName and the
    // HPA's ownerReference)-> HPA -(spec.scaleTargetRef)-> Deployment -(ownerReferences)-> pending
    // pods -(Nominated event)-> NodeClaim -(label karpenter.sh/nodepool)-> NodePool.
    let c = scaling_chain(&full(), &orders());
    assert_eq!(c.nodes.len(), 6);
    assert_eq!(c.links.len(), 5);
    assert_eq!(
        fields(&c.links[0]),
        vec![
            "HPA metadata.ownerReferences (ScaledObject)".to_owned(),
            "ScaledObject status.hpaName".to_owned()
        ]
    );
    assert_eq!(
        fields(&c.links[1]),
        vec!["HPA spec.scaleTargetRef".to_owned()]
    );
    assert_eq!(
        fields(&c.links[2]),
        vec!["ownerReferences: Pod to ReplicaSet orders-worker-6d5 to Deployment".to_owned()]
    );
    // the pod-to-NodeClaim link is an event, and says so
    match &c.links[3] {
        LinkState::Established {
            evidence:
                LinkEvidence::Event {
                    reason,
                    reporting,
                    at,
                },
            unlinked,
        } => {
            assert_eq!(
                (reason.as_str(), reporting.as_str()),
                ("Nominated", "karpenter")
            );
            assert!(at.is_some() && unlinked.is_empty());
        }
        other @ (LinkState::Established { .. }
        | LinkState::NotEstablished { .. }
        | LinkState::NotApplicable { .. }) => {
            panic!("{other:?}")
        }
    }
    assert_eq!(
        fields(&c.links[4]),
        vec!["NodeClaim label karpenter.sh/nodepool".to_owned()]
    );
    let names = |n: &ChainNode| match &n.presence {
        NodePresence::Found { items } => items.iter().map(|i| i.name.clone()).collect::<Vec<_>>(),
        other @ (NodePresence::NotReadable { .. }
        | NodePresence::NotInstalled { .. }
        | NodePresence::Nothing { .. }) => {
            panic!("{other:?}")
        }
    };
    assert_eq!(names(&c.nodes[0]), vec!["orders-worker"]);
    assert_eq!(names(&c.nodes[1]), vec!["keda-hpa-orders-worker"]);
    assert_eq!(names(&c.nodes[3]), vec!["p1", "p2"]);
    assert_eq!(names(&c.nodes[4]), vec!["burst-q9w4z"]);
    assert_eq!(names(&c.nodes[5]), vec!["burst"]);
}

#[test]
fn look_alike_names_are_not_a_link() {
    // derived: mock `chain=broken`: "The ScaledObject reports no status.hpaName, and HPA
    // keda-hpa-orders-worker has no ownerReference to it. Their names look alike; KubeCortex AI does
    // not link objects by name." The SO->HPA link is not established; the HPA is still found
    // through its own spec.scaleTargetRef.
    let mut i = full();
    if let ToolRead::Read(h) = &mut i.hpas {
        h[0].owners.clear();
    }
    i.keda = ToolRead::Read(KedaInputs {
        scaled_objects: vec![so(None)],
        auths: vec![],
    });
    let c = scaling_chain(&i, &orders());
    assert!(
        matches!(&c.links[0], LinkState::NotEstablished { reason } if reason.contains("not used to link"))
    );
    assert_eq!(
        fields(&c.links[1]),
        vec!["HPA spec.scaleTargetRef".to_owned()]
    );
}

#[test]
fn no_nominated_event_means_no_nodeclaim_link_and_says_why() {
    // derived: mock `chain=broken`: "No Nominated event was found on the pending pods (events are
    // kept about an hour), and no NodeClaim field names them." Later stages are not reached.
    let mut i = full();
    i.events = ToolRead::Read(vec![]);
    let c = scaling_chain(&i, &orders());
    assert!(
        matches!(&c.links[3], LinkState::NotEstablished { reason } if reason.contains("Nominated"))
    );
    assert!(matches!(c.nodes[4].presence, NodePresence::Nothing { .. }));
    assert!(matches!(c.links[4], LinkState::NotApplicable { .. }));
}

#[test]
fn only_karpenters_own_nominated_event_counts_and_only_for_that_pod() {
    // derived: the nomination is Karpenter's event: the same words from another component, or
    // about another pod, are not evidence.
    let mut i = full();
    let mut other_source = nominated("p1", "burst-q9w4z");
    other_source.reporting = "default-scheduler".into();
    i.events = ToolRead::Read(vec![other_source, nominated("someone-else", "burst-q9w4z")]);
    let c = scaling_chain(&i, &orders());
    assert!(matches!(c.links[3], LinkState::NotEstablished { .. }));
}

#[test]
fn a_nominated_event_for_some_pods_lists_the_rest_as_unlinked() {
    // derived: the link covers the pods the evidence reaches; it never claims the others.
    let mut i = full();
    i.events = ToolRead::Read(vec![nominated("p1", "burst-q9w4z")]);
    match &scaling_chain(&i, &orders()).links[3] {
        LinkState::Established { unlinked, .. } => {
            assert_eq!(unlinked, &vec!["checkout/p2".to_owned()]);
        }
        other @ (LinkState::NotEstablished { .. } | LinkState::NotApplicable { .. }) => {
            panic!("{other:?}")
        }
    }
}

#[test]
fn a_nominated_claim_that_does_not_exist_is_not_linked() {
    // derived: an event naming a NodeClaim that was not read is not evidence of a NodeClaim.
    let mut i = full();
    i.events = ToolRead::Read(vec![
        nominated("p1", "gone-claim"),
        nominated("p2", "gone-claim"),
    ]);
    assert!(matches!(
        scaling_chain(&i, &orders()).links[3],
        LinkState::NotEstablished { .. }
    ));
}

#[test]
fn nodeclaim_to_nodepool_prefers_owner_references_and_refuses_a_conflict() {
    // derived: Karpenter NodeClaims carry the label karpenter.sh/nodepool and an ownerReference
    // to the NodePool; when the two disagree the app does not choose.
    let mut i = full();
    i.karpenter = ToolRead::Read(KarpenterInputs {
        pools: vec![pool("burst"), pool("general")],
        claims: vec![claim("burst-q9w4z", "burst", Some("burst"))],
        nodes: vec![],
    });
    let c = scaling_chain(&i, &orders());
    assert_eq!(
        fields(&c.links[4]),
        vec!["NodeClaim metadata.ownerReferences (NodePool)".to_owned()]
    );
    i.karpenter = ToolRead::Read(KarpenterInputs {
        pools: vec![pool("burst"), pool("general")],
        claims: vec![claim("burst-q9w4z", "burst", Some("general"))],
        nodes: vec![],
    });
    assert!(matches!(
        scaling_chain(&i, &orders()).links[4],
        LinkState::NotEstablished { .. }
    ));
}

#[test]
fn keda_not_installed_with_an_hpa_that_names_a_scaled_object() {
    // derived: mock `scl=nokeda` chain: "KEDA is not installed (scaledobjects.keda.sh is not
    // served). The HPA's ownerReference names a ScaledObject that cannot be read."
    let mut i = full();
    i.keda = ToolRead::NotInstalled {
        crd: "scaledobjects.keda.sh".into(),
    };
    let c = scaling_chain(&i, &orders());
    assert!(matches!(
        c.nodes[0].presence,
        NodePresence::NotInstalled { .. }
    ));
    assert!(
        matches!(&c.links[0], LinkState::NotEstablished { reason } if reason.contains("ownerReference"))
    );
    // without such an owner there is simply nothing to link
    if let ToolRead::Read(h) = &mut i.hpas {
        h[0].owners.clear();
    }
    assert!(matches!(
        scaling_chain(&i, &orders()).links[0],
        LinkState::NotApplicable { .. }
    ));
}

#[test]
fn karpenter_not_installed_ends_the_chain_with_that_reason() {
    // derived: mock `scl=nokarp` chain: "Karpenter is not installed ... no node is being
    // provisioned for them that KubeCortex AI can see."
    let mut i = full();
    i.karpenter = ToolRead::NotInstalled {
        crd: "nodepools.karpenter.sh".into(),
    };
    let c = scaling_chain(&i, &orders());
    assert!(matches!(
        c.nodes[4].presence,
        NodePresence::NotInstalled { .. }
    ));
    assert!(
        matches!(&c.links[3], LinkState::NotApplicable { reason } if reason.contains("not installed"))
    );
}

#[test]
fn an_unlistable_hpa_kind_does_not_become_no_hpa() {
    // derived: mock `scl=forbid`: "HPAs cannot be listed, so no HPA can be linked to the
    // Deployment." (rule A1: forbidden is not empty).
    let mut i = full();
    i.hpas = ToolRead::NotReadable {
        reason: "forbidden".into(),
    };
    let c = scaling_chain(&i, &orders());
    assert!(matches!(
        c.nodes[1].presence,
        NodePresence::NotReadable { .. }
    ));
    assert!(matches!(c.links[1], LinkState::NotEstablished { .. }));
}

#[test]
fn a_vpa_workload_with_a_pool_at_its_limit_has_no_nodeclaim() {
    // derived: mock `scaling:fraud-score&pane=expanded`: StatefulSet targeted by a VPA, pod
    // pending, no NodeClaim; Karpenter's FailedScheduling event says every instance type exceeds
    // the limits of NodePool general, which is at its memory limit (64Gi of 64Gi).
    let w = wl(ScalableKind::StatefulSet, "payments", "fraud-score");
    let mut i = empty_inputs();
    i.workloads = vec![info(&w, 1, 2, ManagedBy::None)];
    i.vpas = ToolRead::Read(vec![parse_vpa(&json!({
        "metadata": {"name": "fraud-score", "namespace": "payments", "resourceVersion": "1"},
        "spec": {"targetRef": {"apiVersion": "apps/v1", "kind": "StatefulSet", "name": "fraud-score"}}
    }))
    .unwrap()]);
    let mut p = pod("fraud-score-1", &w);
    p.controller_path = "Pod to StatefulSet".into();
    i.pending = vec![p];
    let general = parse_node_pool(&json!({
        "metadata": {"name": "general", "resourceVersion": "1"},
        "spec": {"limits": {"memory": "64Gi"}}, "status": {"resources": {"memory": "64Gi"}}
    }))
    .unwrap();
    i.karpenter = ToolRead::Read(KarpenterInputs {
        pools: vec![general],
        ..Default::default()
    });
    i.events = ToolRead::Read(vec![PodEvent {
        namespace: "payments".into(),
        pod: "fraud-score-1".into(),
        reason: "FailedScheduling".into(),
        message: "all available instance types exceed limits for nodepool: \"general\"".into(),
        reporting: "karpenter".into(),
        at: None,
    }]);
    let c = scaling_chain(&i, &w);
    assert!(matches!(c.vpas, NodePresence::Found { .. }));
    assert!(
        matches!(&c.links[3], LinkState::NotEstablished { reason } if reason.contains("exceed limits for nodepool"))
    );
    assert_eq!(
        c.pools_at_limit,
        vec!["general: memory 64Gi of 64Gi".to_owned()]
    );
}

#[test]
fn pods_of_another_workload_are_not_on_this_chain() {
    // derived: only pods whose owner chain ends at the workload belong to it; an unresolved
    // chain (controller None) belongs to none, whatever its name looks like.
    let mut i = full();
    i.pending[0].controller = None;
    i.pending[1].controller = Some(wl(ScalableKind::Deployment, "checkout", "other"));
    let c = scaling_chain(&i, &orders());
    assert!(matches!(c.nodes[3].presence, NodePresence::Nothing { .. }));
}

#[test]
fn the_nominated_message_is_read_as_a_nodeclaim_name() {
    // pending: the message format `Pod should schedule on: nodeclaim/<name>` is recalled from
    // Karpenter's nomination event, not yet checked against output observed on a real cluster.
    use super::chain::nodeclaim_in;
    assert_eq!(
        nodeclaim_in("Pod should schedule on: nodeclaim/burst-q9w4z").as_deref(),
        Some("burst-q9w4z")
    );
    assert_eq!(
        nodeclaim_in("Pod should schedule on: node/ip-10-0-0-1, nodeclaim/general-v7n3t")
            .as_deref(),
        Some("general-v7n3t")
    );
    assert_eq!(
        nodeclaim_in("Pod should schedule on: node/ip-10-0-0-1"),
        None
    );
    assert_eq!(nodeclaim_in("something else nodeclaim/x"), None);
    let _ = cond; // shared helper used by sibling tests
}
