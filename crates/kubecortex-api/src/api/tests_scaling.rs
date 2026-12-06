//! Scaling through `Api` over the fixture backend (Wave 11): the one read, the replica history
//! it feeds, and the three confirmed actions bound to a resource version (rules A1, A4, A5).
//! The fixture's cluster behaviour is invented; every expectation carries its own derivation. The
//! controllers' effects (KEDA honouring a pause, Karpenter honouring do-not-disrupt) are `pending`.
#![cfg(feature = "fixtures")]

use super::test_support_free::{api_over, wait_ticket};
use crate::fixture_backend::context_info;
use crate::{Confirmation, FixtureBackend, ScalingScenario, Scenario, mock_scaling_inputs};
use kubecortex_core::{
    ActionOutcome, ActionRisk, ContextId, DryRun, GapReason, HistoryEntry, LinkState, NodePresence,
    ProtectKind, QueryResult, ScalableKind, ScalingInputs, ScalingTool, ToolRead, WorkloadRef,
    scaling_chain, scaling_home,
};
use std::sync::Arc;

fn ctx() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn setup(inputs: Option<ScalingInputs>) -> (super::Api, Arc<FixtureBackend>) {
    let scenario = Scenario {
        scaling: ScalingScenario { inputs },
        ..Scenario::default()
    };
    let backend = Arc::new(FixtureBackend::new(vec![(
        context_info("staging-eu", "/k", true),
        scenario,
    )]));
    (api_over(backend.clone()), backend)
}

fn read(api: &super::Api) -> ScalingInputs {
    match wait_ticket(api.scaling_inputs(&ctx())) {
        QueryResult::Value(s) => s.value,
        other @ (QueryResult::Unsupported { .. } | QueryResult::Error(_)) => panic!("{other:?}"),
    }
}

fn orders() -> WorkloadRef {
    WorkloadRef {
        kind: ScalableKind::Deployment,
        namespace: "checkout".into(),
        name: "orders-worker".into(),
    }
}

#[test]
fn no_script_is_unsupported_not_an_empty_scaling_home() {
    // derived: rule A1: a backend that cannot read scaling says so; it never answers "no scalers".
    let (api, _) = setup(None);
    assert!(matches!(
        wait_ticket(api.scaling_inputs(&ctx())),
        QueryResult::Unsupported { .. }
    ));
}

#[test]
fn the_mock_inputs_make_the_mock_chain_and_home() {
    // derived: design/mock NOTES.md "Scaling and Secret sync": orders-worker is scaled by a
    // paused ScaledObject through its HPA, with pending pods nominated to a NodeClaim of NodePool
    // burst; Karpenter and KEDA are installed.
    let (api, _) = setup(Some(mock_scaling_inputs()));
    let inputs = read(&api);
    let home = scaling_home(&inputs);
    assert!(home.rows.iter().any(|r| r.workload == orders()));
    assert!(home.tools.iter().any(|t| t.tool == ScalingTool::Keda));
    let chain = scaling_chain(&inputs, &orders());
    assert_eq!(chain.links.len(), 5);
    assert!(
        matches!(chain.links[3], LinkState::Established { .. }),
        "{:?}",
        chain.links[3]
    );
    assert!(matches!(
        chain.nodes[5].presence,
        NodePresence::Found { .. }
    ));
}

#[test]
fn replica_history_records_each_read_and_states_a_failed_read_as_a_gap() {
    // derived: wave-11.md "Replica history": observed while the app was open, never filled in;
    // a read that fails or a dropped context is an unknown period until the next reading.
    let (api, _) = setup(Some(mock_scaling_inputs()));
    let _ = read(&api);
    let _ = read(&api);
    let h = api.replica_history(&ctx(), &orders());
    assert_eq!(h.entries.len(), 2);
    assert!(h.entries.iter().all(|e| matches!(
        e,
        HistoryEntry::Sample {
            ready: 2,
            desired: Some(5),
            ..
        }
    )));
    api.mark_scaling_unobserved(&ctx(), &GapReason::WatchDropped);
    let _ = read(&api);
    let h = api.replica_history(&ctx(), &orders());
    assert!(
        matches!(
            h.entries[2],
            HistoryEntry::Gap {
                to: Some(_),
                reason: GapReason::WatchDropped,
                ..
            }
        ),
        "{:?}",
        h.entries
    );
    assert_eq!(h.entries.len(), 4);
    // another workload's history is its own, and a workload never read has none
    let other = WorkloadRef {
        name: "never".into(),
        ..orders()
    };
    assert_eq!(api.replica_history(&ctx(), &other).entries.len(), 0);
}

#[test]
fn pin_replicas_names_who_overrides_it_and_binds_to_the_shown_version() {
    // derived: wave-11.md "Pin replicas": the confirmation names the HPA (and the ScaledObject
    // that owns it); the patch is bound to the Deployment's shown resource version (rule A5).
    let (api, backend) = setup(Some(mock_scaling_inputs()));
    let inputs = read(&api);
    let plan = wait_ticket(api.prepare_pin_replicas(&ctx(), &inputs, &orders(), 4)).unwrap();
    assert!(matches!(plan.dry_run(), DryRun::Accepted { .. }));
    assert_eq!(plan.resource_version(), "6100");
    assert_eq!(plan.risk(), ActionRisk::Write);
    assert!(
        plan.effect()
            .contains("HPA keda-hpa-orders-worker, owned by ScaledObject orders-worker"),
        "{}",
        plan.effect()
    );
    assert_eq!(backend.applied_patches().len(), 0);
    let outcome = wait_ticket(api.confirm_merge_patch(plan, Confirmation::default()));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    let applied = backend.applied_patches();
    assert_eq!(
        applied[0].patch,
        serde_json::json!({"spec": {"replicas": 4}})
    );
    assert_eq!(
        (
            applied[0].target.group.as_str(),
            applied[0].target.plural.as_str()
        ),
        ("apps", "deployments")
    );
}

#[test]
fn a_pin_after_the_deployment_moved_is_a_conflict_and_never_retried() {
    // derived: rule A5: the object changed after it was shown.
    let (api, backend) = setup(Some(mock_scaling_inputs()));
    let inputs = read(&api);
    let plan = wait_ticket(api.prepare_pin_replicas(&ctx(), &inputs, &orders(), 4)).unwrap();
    backend.move_object(plan.target(), "6199");
    let outcome = wait_ticket(api.confirm_merge_patch(plan, Confirmation::default()));
    assert!(
        matches!(outcome, ActionOutcome::Conflict { .. }),
        "{outcome:?}"
    );
    assert_eq!(backend.applied_patches().len(), 0);
}

#[test]
fn pause_resume_and_protect_patch_the_right_objects() {
    // derived: KEDA docs: annotation autoscaling.keda.sh/paused; Karpenter docs: annotation
    // karpenter.sh/do-not-disrupt. Each is bound to the version shown for that object.
    let (api, backend) = setup(Some(mock_scaling_inputs()));
    let inputs = read(&api);
    let plan = wait_ticket(api.prepare_pause_scaled_object(
        &ctx(),
        &inputs,
        "checkout",
        "orders-worker",
        false,
    ))
    .unwrap();
    assert_eq!(plan.resource_version(), "7301");
    assert_eq!(plan.target().plural, "scaledobjects");
    let done = wait_ticket(api.confirm_merge_patch(plan, Confirmation::default()));
    assert!(matches!(done, ActionOutcome::Done { .. }));
    let node = "ip-10-4-1-21.example.internal";
    let plan =
        wait_ticket(api.prepare_protect(&ctx(), &inputs, ProtectKind::Node, node, false)).unwrap();
    assert_eq!(plan.resource_version(), "3300");
    let done = wait_ticket(api.confirm_merge_patch(plan, Confirmation::default()));
    assert!(matches!(done, ActionOutcome::Done { .. }));
    assert_eq!(backend.applied_patches().len(), 2);
}

#[test]
fn an_object_that_was_not_shown_cannot_be_patched() {
    // derived: rule A5: without a shown version nothing is sent.
    let (api, _) = setup(Some(mock_scaling_inputs()));
    let inputs = read(&api);
    let ghost = WorkloadRef {
        name: "ghost".into(),
        ..orders()
    };
    assert!(wait_ticket(api.prepare_pin_replicas(&ctx(), &inputs, &ghost, 1)).is_err());
    assert!(
        wait_ticket(api.prepare_pause_scaled_object(&ctx(), &inputs, "checkout", "ghost", true))
            .is_err()
    );
    assert!(
        wait_ticket(api.prepare_protect(&ctx(), &inputs, ProtectKind::NodeClaim, "ghost", true))
            .is_err()
    );
    let mut none = inputs;
    none.keda = ToolRead::NotInstalled {
        crd: "scaledobjects.keda.sh".into(),
    };
    assert!(
        wait_ticket(api.prepare_pause_scaled_object(
            &ctx(),
            &none,
            "checkout",
            "orders-worker",
            true
        ))
        .is_err()
    );
}
