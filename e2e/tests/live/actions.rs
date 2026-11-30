use lensai_api::Confirmation;
use lensai_core::{Action, ActionOutcome, DryRun, ObjectRef, ResourceKind};
use lensai_e2e::scenario::PAYMENTS;
use lensai_e2e::{Harness, WAIT, await_ticket, eventually, text_of};

fn pod_ref(h: &Harness, name: &str) -> ObjectRef {
    ObjectRef {
        context: h.context.clone(),
        namespace: Some(PAYMENTS.to_owned()),
        kind: ResourceKind::Pod,
        name: name.to_owned(),
    }
}

fn kubectl_version(h: &Harness, pod: &str) -> String {
    let out = h.kubectl(&[
        "-n",
        PAYMENTS,
        "get",
        "pod",
        pod,
        "-o",
        "jsonpath={.metadata.resourceVersion}",
    ]);
    assert!(out.status.success(), "{}", text_of(&out));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn pod_exists(h: &Harness, pod: &str) -> bool {
    h.kubectl(&["-n", PAYMENTS, "get", "pod", pod, "-o", "name"])
        .status
        .success()
}

#[test]
fn a_delete_plan_is_bound_to_the_resource_version_the_server_holds_and_says_nothing_recreates_it() {
    // derived: scratch-reader is a bare pod (no ownerReferences), so the effect text for an
    // unowned pod applies (lensai-core Action::effect_with, PodOwner::Unowned). The plan's version
    // must equal the metadata.resourceVersion the API server returns (Kubernetes API concepts,
    // "Resource versions"). Preparing deletes nothing.
    let h = Harness::connect();
    let plan = await_ticket(
        h.api
            .prepare(Action::DeletePod, pod_ref(&h, "scratch-reader")),
    )
    .expect("plan");
    assert_eq!(
        plan.resource_version(),
        kubectl_version(&h, "scratch-reader")
    );
    assert!(
        matches!(plan.dry_run(), DryRun::Accepted { .. }),
        "{:?}",
        plan.dry_run()
    );
    assert!(
        plan.effect().contains("Nothing owns it"),
        "{}",
        plan.effect()
    );
    assert!(pod_exists(&h, "scratch-reader"), "prepare must not delete");
}

#[test]
fn a_plan_made_before_the_pod_changed_is_a_conflict_and_deletes_nothing() {
    // derived: rule A5. Labelling the pod bumps its resourceVersion after the plan was bound; the
    // delete carries the old version as a precondition, so the server refuses (HTTP 409) and the
    // pod must still be there.
    let h = Harness::connect();
    let plan = await_ticket(
        h.api
            .prepare(Action::DeletePod, pod_ref(&h, "scratch-stale")),
    )
    .expect("plan");
    let bound = plan.resource_version().to_owned();
    let label = h.kubectl(&[
        "-n",
        PAYMENTS,
        "label",
        "pod",
        "scratch-stale",
        "e2e/touched=yes",
        "--overwrite",
    ]);
    assert!(label.status.success(), "{}", text_of(&label));
    assert_ne!(kubectl_version(&h, "scratch-stale"), bound);
    match await_ticket(h.api.confirm(plan, Confirmation::default())) {
        ActionOutcome::Conflict { .. } => {}
        other => panic!("a stale plan must be a Conflict: {other:?}"),
    }
    assert!(
        pod_exists(&h, "scratch-stale"),
        "a conflict must not delete the pod"
    );
}

#[test]
fn a_protected_context_refuses_a_wrong_typed_name_then_deletes_with_the_right_one() {
    // derived: rules A4/A5. On a protected context the confirmation must carry the target's exact
    // name; a refusal is Cancelled and does not reach the cluster. With the name, the delete runs
    // and (grace period 0 in the manifest) the pod is gone.
    let h = Harness::connect();
    h.api
        .set_protected(&h.context, true)
        .expect("marking production");
    let plan = await_ticket(
        h.api
            .prepare(Action::DeletePod, pod_ref(&h, "scratch-victim")),
    )
    .expect("plan");
    assert!(plan.needs_typed_name());
    let none = await_ticket(h.api.confirm(plan, Confirmation::default()));
    assert!(matches!(none, ActionOutcome::Cancelled { .. }), "{none:?}");
    assert!(
        pod_exists(&h, "scratch-victim"),
        "a refused confirmation must not delete"
    );

    let plan = await_ticket(
        h.api
            .prepare(Action::DeletePod, pod_ref(&h, "scratch-victim")),
    )
    .expect("plan");
    let wrong = await_ticket(h.api.confirm(
        plan,
        Confirmation {
            typed_name: Some("scratch".to_owned()),
        },
    ));
    assert!(
        matches!(wrong, ActionOutcome::Cancelled { .. }),
        "{wrong:?}"
    );
    assert!(pod_exists(&h, "scratch-victim"));

    let plan = await_ticket(
        h.api
            .prepare(Action::DeletePod, pod_ref(&h, "scratch-victim")),
    )
    .expect("plan");
    match await_ticket(h.api.confirm(
        plan,
        Confirmation {
            typed_name: Some("scratch-victim".to_owned()),
        },
    )) {
        ActionOutcome::Done { .. } => {}
        other => panic!("delete: {other:?}"),
    }
    eventually("the pod to be gone", WAIT, || {
        if pod_exists(&h, "scratch-victim") {
            Err("still there".to_owned())
        } else {
            Ok(())
        }
    });
}

#[test]
fn cancel_pending_refuses_plans_prepared_before_it() {
    // derived: rule A5 (epoch): plans prepared before cancel_pending are refused at confirm.
    let h = Harness::connect();
    let plan = await_ticket(
        h.api
            .prepare(Action::DeletePod, pod_ref(&h, "scratch-reader")),
    )
    .expect("plan");
    h.api.cancel_pending(&h.context);
    let out = await_ticket(h.api.confirm(plan, Confirmation::default()));
    assert!(matches!(out, ActionOutcome::Cancelled { .. }), "{out:?}");
    assert!(pod_exists(&h, "scratch-reader"));
}
