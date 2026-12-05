use kubecortex_api::Confirmation;
use kubecortex_core::{ApplyOutcome, ObjectRef, QueryResult, ResourceKind};
use kubecortex_e2e::scenario::PAYMENTS;
use kubecortex_e2e::{Harness, await_ticket, text_of};

fn config_map(h: &Harness, name: &str) -> ObjectRef {
    ObjectRef {
        context: h.context.clone(),
        namespace: Some(PAYMENTS.to_owned()),
        kind: ResourceKind::ConfigMap,
        name: name.to_owned(),
    }
}

fn yaml_of(h: &Harness, target: &ObjectRef) -> String {
    match await_ticket(h.api.get_yaml(target)) {
        QueryResult::Value(snapshot) => snapshot.value,
        other => panic!("get_yaml: {other:?}"),
    }
}

fn mode(h: &Harness, name: &str) -> String {
    let out = h.kubectl(&[
        "-n",
        PAYMENTS,
        "get",
        "configmap",
        name,
        "-o",
        "jsonpath={.data.mode}",
    ]);
    assert!(out.status.success(), "{}", text_of(&out));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn an_edited_config_map_is_dry_run_diffed_then_replaced() {
    // derived: 10-payments.yaml: payments-edit has data.mode "blue". Editing the YAML text to
    // "green" must show exactly that one field change in the plan, change nothing on prepare, and
    // after confirmation the server holds "green" (read back with kubectl).
    let h = Harness::connect();
    let target = config_map(&h, "payments-edit");
    let text = yaml_of(&h, &target);
    assert!(text.contains("mode: blue"), "{text}");
    let edited = text.replace("mode: blue", "mode: green");
    let plan = await_ticket(h.api.prepare_apply(target, edited)).expect("plan");
    assert_eq!(plan.blocked(), None);
    assert!(
        plan.changes().iter().any(|c| c.path.contains("mode")
            && c.before.as_deref().is_some_and(|b| b.contains("blue"))
            && c.after.as_deref().is_some_and(|a| a.contains("green"))),
        "{:?}",
        plan.changes()
    );
    assert_eq!(
        mode(&h, "payments-edit"),
        "blue",
        "prepare must change nothing"
    );
    match await_ticket(h.api.apply(plan, Confirmation::default())) {
        ApplyOutcome::Done { .. } => {}
        other => panic!("apply: {other:?}"),
    }
    assert_eq!(mode(&h, "payments-edit"), "green");
}

#[test]
fn an_edit_opened_before_the_object_changed_is_a_conflict_and_changes_nothing() {
    // derived: rule A5. The text carries the resourceVersion it was opened at; an annotation
    // added afterwards moves the version, so the replace's precondition fails (HTTP 409) and the
    // value must stay "blue".
    let h = Harness::connect();
    let target = config_map(&h, "payments-edit-stale");
    let edited = yaml_of(&h, &target).replace("mode: blue", "mode: green");
    let plan = await_ticket(h.api.prepare_apply(target, edited)).expect("plan");
    let touched = h.kubectl(&[
        "-n",
        PAYMENTS,
        "annotate",
        "configmap",
        "payments-edit-stale",
        "e2e/touched=yes",
        "--overwrite",
    ]);
    assert!(touched.status.success(), "{}", text_of(&touched));
    match await_ticket(h.api.apply(plan, Confirmation::default())) {
        ApplyOutcome::Conflict(_) => {}
        other => panic!("a stale edit must be a Conflict: {other:?}"),
    }
    assert_eq!(mode(&h, "payments-edit-stale"), "blue");
}

#[test]
fn a_secret_cannot_be_opened_for_editing() {
    // derived: rule D7 (wave-5 plan): a Secret's values must not pass through the editor, so
    // prepare_apply refuses a Secret outright.
    let h = Harness::connect();
    let target = ObjectRef {
        kind: ResourceKind::Secret,
        ..config_map(&h, "payments-db-credentials")
    };
    let got = await_ticket(
        h.api
            .prepare_apply(target, "apiVersion: v1\nkind: Secret\n".to_owned()),
    );
    assert!(got.is_err(), "{got:?}");
}
