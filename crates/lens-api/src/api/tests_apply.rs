//! Edit YAML's engine through `Api` over the fixture backend (rules A4, A5, A9, D7).
//!
//! Provenance for every expectation: observed in `design/mock/index.html` (`SCREENS.yaml`,
//! `yamlCode`, `CONFIRMS.apply`; the versions 884213 and 884297, replicas 3 and 4, the images
//! 7.0.0, 7.0.1 and 6.4.2, the webhook text and "Line 9") or derived from rules A4 and A5 in
//! docs/engineering-rules.md and the step 0 text in docs/plans/wave-5.md. The fixture's cluster
//! behaviour is invented; only the mock's words and numbers are copied.
#![cfg(feature = "fixtures")]

use super::test_support::{api_over_fixture, gateway_ref, secret_ref};
use super::test_support_free::wait_ticket;
use crate::{ApplyBehavior, Confirmation, FixtureBackend};
use lens_core::{
    ApplyCheck, ApplyOutcome, Compared, DryRun, FieldChange, OwnerKind, QueryErrorKind,
};
use std::sync::atomic::Ordering;

const OPENED: &str = "884213";
const NOW: &str = "884297";

/// The mock's document at the version the editor opened, with the image edited to 6.4.2.
fn edited() -> String {
    crate::fixture_backend::payments_gateway_yaml_for_tests(OPENED, 3, "6.4.2")
}

fn image(tag: &str) -> String {
    format!("registry.example.com/payments-gateway:{tag}")
}

fn change(path: &str, before: &str, after: &str) -> FieldChange {
    FieldChange {
        path: path.to_owned(),
        before: Some(before.to_owned()),
        after: Some(after.to_owned()),
    }
}

const IMAGE_PATH: &str = "spec.template.spec.containers[gateway].image";

#[test]
fn an_accepted_edit_shows_its_checks_and_one_change_then_applies() {
    let (api, spy) = api_over_fixture(FixtureBackend::demo());
    let plan = wait_ticket(api.prepare_apply(gateway_ref(), edited())).unwrap();

    // The mock's passing state: schema valid, up to date at 884213, owned by Helm.
    assert_eq!(
        plan.checks(),
        [
            ApplyCheck::SchemaValid,
            ApplyCheck::UpToDate {
                resource_version: OPENED.to_owned()
            },
            ApplyCheck::OwnedBy {
                kind: OwnerKind::Helm,
                name: "payments-gateway".to_owned()
            },
        ]
    );
    assert!(matches!(plan.dry_run(), DryRun::Accepted { .. }));
    assert_eq!(plan.compared(), Compared::ServerResult);
    assert_eq!(
        plan.changes(),
        [change(IMAGE_PATH, &image("7.0.0"), &image("6.4.2"))]
    );
    assert!(plan.diff().iter().any(|l| l.text.contains("6.4.2")));
    assert_eq!(plan.blocked(), None);
    assert_eq!(plan.risk(), lens_core::ActionRisk::Write);
    // The mock's sentence, with the count in the plain form the engine computes.
    assert!(
        plan.effect().ends_with(
            "The object is replaced as you edited it, as field manager lens-oss, only if it is \
             still at resourceVersion 884213."
        ),
        "{}",
        plan.effect()
    );

    let outcome = wait_ticket(api.apply(plan, Confirmation::default()));
    assert!(matches!(outcome, ApplyOutcome::Done { .. }), "{outcome:?}");
    assert_eq!(spy.wave5.replaces.load(Ordering::SeqCst), 1);
}

#[test]
fn the_webhooks_refusal_blocks_the_apply_and_the_cluster_is_not_touched() {
    let apply = ApplyBehavior::Reject(FixtureBackend::MOCK_WEBHOOK_REJECTION.to_owned());
    let (api, spy) = api_over_fixture(FixtureBackend::demo_with_apply(&apply));
    let plan = wait_ticket(api.prepare_apply(gateway_ref(), edited())).unwrap();
    let DryRun::Rejected(error) = plan.dry_run() else {
        panic!("expected a rejected dry run, got {:?}", plan.dry_run());
    };
    assert!(error.message.contains("images.policy.example.com"));
    // No server result to compare with, so the diff is against the user's text and says so.
    assert_eq!(plan.compared(), Compared::YourEdit);
    assert!(!plan.checks().contains(&ApplyCheck::SchemaValid));
    assert!(plan.blocked().is_some());
    let outcome = wait_ticket(api.apply(plan, Confirmation::default()));
    assert!(
        matches!(outcome, ApplyOutcome::Cancelled { .. }),
        "{outcome:?}"
    );
    assert_eq!(spy.wave5.replaces.load(Ordering::SeqCst), 0);
}

#[test]
fn an_object_that_moved_before_prepare_is_out_of_date_with_the_mocks_columns() {
    let (api, spy) = api_over_fixture(FixtureBackend::demo_with_apply(
        &ApplyBehavior::MovedBeforePrepare,
    ));
    let plan = wait_ticket(api.prepare_apply(gateway_ref(), edited())).unwrap();
    assert!(plan.checks().contains(&ApplyCheck::OutOfDate {
        opened: OPENED.to_owned(),
        now: NOW.to_owned()
    }));
    let conflict = plan
        .conflict()
        .expect("a moved object carries the conflict");
    assert_eq!(conflict.now_version, NOW);
    // Cluster now (4 replicas, image 7.0.1) against your edit (3 replicas, image 6.4.2).
    assert_eq!(
        conflict.changes_now,
        [
            change("spec.replicas", "4", "3"),
            change(IMAGE_PATH, &image("7.0.1"), &image("6.4.2")),
        ]
    );
    let outcome = wait_ticket(api.apply(plan, Confirmation::default()));
    assert!(
        matches!(outcome, ApplyOutcome::Cancelled { .. }),
        "{outcome:?}"
    );
    assert_eq!(spy.wave5.replaces.load(Ordering::SeqCst), 0);
}

#[test]
fn an_object_that_moves_after_prepare_is_a_conflict_not_a_retry() {
    let (api, spy) = api_over_fixture(FixtureBackend::demo_with_apply(
        &ApplyBehavior::MovedAfterPrepare,
    ));
    let plan = wait_ticket(api.prepare_apply(gateway_ref(), edited())).unwrap();
    assert_eq!(plan.blocked(), None);
    let outcome = wait_ticket(api.apply(plan, Confirmation::default()));
    let ApplyOutcome::Conflict(conflict) = outcome else {
        panic!("expected a conflict, got {outcome:?}");
    };
    assert_eq!(conflict.now_version, NOW);
    assert_eq!(
        conflict.changes_now,
        [
            change("spec.replicas", "4", "3"),
            change(IMAGE_PATH, &image("7.0.1"), &image("6.4.2")),
        ]
    );
    // One call, with the version the editor opened; never a second one with the newer version.
    assert_eq!(spy.wave5.replaces.load(Ordering::SeqCst), 1);
}

#[test]
fn text_that_is_not_yaml_is_invalid_on_the_mocks_line_and_nothing_is_sent() {
    let (api, spy) = api_over_fixture(FixtureBackend::demo());
    let broken = edited().replace("replicas: 3", "replicas: [3");
    let plan = wait_ticket(api.prepare_apply(gateway_ref(), broken)).unwrap();
    // The mock's "Line 9: a list opened with [ is never closed".
    assert!(matches!(
        plan.checks(),
        [ApplyCheck::Invalid { line: Some(line), .. }] if *line == replicas_line()
    ));
    assert_eq!(spy.wave5.dry_runs.load(Ordering::SeqCst), 0);
    assert!(plan.blocked().is_some());
    let outcome = wait_ticket(api.apply(plan, Confirmation::default()));
    assert!(
        matches!(outcome, ApplyOutcome::Cancelled { .. }),
        "{outcome:?}"
    );
    assert_eq!(spy.wave5.replaces.load(Ordering::SeqCst), 0);
}

/// The line `replicas:` is on in the fixture document: line 12 here (the fixture's metadata has
/// the version and the Helm annotation the mock's does not), not the mock's 9.
fn replicas_line() -> u32 {
    edited()
        .lines()
        .position(|l| l.trim_start().starts_with("replicas:"))
        .and_then(|i| u32::try_from(i + 1).ok())
        .unwrap()
}

#[test]
fn a_changed_name_or_a_missing_version_is_invalid_and_nothing_is_sent() {
    let (api, spy) = api_over_fixture(FixtureBackend::demo());
    let renamed = edited().replace(
        "name: payments-gateway\n  namespace",
        "name: other\n  namespace",
    );
    let plan = wait_ticket(api.prepare_apply(gateway_ref(), renamed)).unwrap();
    assert!(matches!(
        plan.checks(),
        [ApplyCheck::Invalid { line: Some(4), message }] if message.contains("metadata.name")
    ));
    let unversioned = edited().replace("  resourceVersion: \"884213\"\n", "");
    let plan = wait_ticket(api.prepare_apply(gateway_ref(), unversioned)).unwrap();
    assert!(matches!(
        plan.checks(),
        [ApplyCheck::Invalid { message, .. }] if message.contains("resourceVersion")
    ));
    assert_eq!(spy.wave5.dry_runs.load(Ordering::SeqCst), 0);
}

#[test]
fn a_secret_is_refused_before_anything_is_read_or_sent() {
    let (api, spy) = api_over_fixture(FixtureBackend::demo());
    let error =
        wait_ticket(api.prepare_apply(secret_ref("staging-eu"), "kind: Secret\n".to_owned()))
            .unwrap_err();
    // Changed from `Other` with the `Unsupported` kind (docs/interface-requests.md, Wave 5 step 0
    // row): the refusal is permanent, rule D7, and has its own words on screen. The message is
    // as it was.
    assert_eq!(error.kind, QueryErrorKind::Unsupported);
    assert!(error.message.contains("Secrets cannot be edited"));
    assert_eq!(spy.wave5.dry_runs.load(Ordering::SeqCst), 0);
}

#[test]
fn the_plans_debug_never_prints_the_document() {
    // provenance: derived from rule D7: no document text in logs, Debug or errors. The sentinel
    // is fictional and distinctive.
    const SENTINEL: &str = "FICTIONAL-sentinel-5521-NOT-A-REAL-VALUE";
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    let text = edited().replace("x-team-notes: kept", &format!("x-team-notes: {SENTINEL}"));
    let plan = wait_ticket(api.prepare_apply(gateway_ref(), text)).unwrap();
    let shown = format!("{plan:?}");
    assert!(!shown.contains(SENTINEL), "{shown}");
    assert!(shown.contains("payments-gateway"), "{shown}");
}

#[test]
fn the_gate_refuses_after_cancel_pending_and_on_a_protected_context_without_the_name() {
    let (api, spy) = api_over_fixture(FixtureBackend::demo());
    let plan = wait_ticket(api.prepare_apply(gateway_ref(), edited())).unwrap();
    api.cancel_pending(&gateway_ref().context);
    let outcome = wait_ticket(api.apply(plan, Confirmation::default()));
    assert!(
        matches!(outcome, ApplyOutcome::Cancelled { .. }),
        "{outcome:?}"
    );

    api.set_protected(&gateway_ref().context, true);
    let plan = wait_ticket(api.prepare_apply(gateway_ref(), edited())).unwrap();
    assert!(plan.needs_typed_name());
    let outcome = wait_ticket(api.apply(plan, Confirmation::default()));
    assert!(
        matches!(outcome, ApplyOutcome::Cancelled { .. }),
        "{outcome:?}"
    );
    assert_eq!(spy.wave5.replaces.load(Ordering::SeqCst), 0);

    let plan = wait_ticket(api.prepare_apply(gateway_ref(), edited())).unwrap();
    let typed = Confirmation {
        typed_name: Some("payments-gateway".to_owned()),
    };
    let outcome = wait_ticket(api.apply(plan, typed));
    assert!(matches!(outcome, ApplyOutcome::Done { .. }), "{outcome:?}");
    assert_eq!(spy.wave5.replaces.load(Ordering::SeqCst), 1);
}

#[test]
fn a_rejected_dry_run_is_a_refused_check_and_not_schema_valid() {
    // provenance: observed in design/mock/index.html SCREENS.yaml, `rejected`: the Checks list
    // "Refused by the cluster" in place of "Schema valid"; then "Up to date" and "Owned by Helm".
    let apply = ApplyBehavior::Reject(FixtureBackend::MOCK_WEBHOOK_REJECTION.to_owned());
    let (api, _spy) = api_over_fixture(FixtureBackend::demo_with_apply(&apply));
    let plan = wait_ticket(api.prepare_apply(gateway_ref(), edited())).unwrap();
    let [
        ApplyCheck::Refused { message },
        ApplyCheck::UpToDate { .. },
        ApplyCheck::OwnedBy { .. },
    ] = plan.checks()
    else {
        panic!("unexpected checks {:?}", plan.checks());
    };
    assert!(message.contains("images.policy.example.com"), "{message}");
    assert!(plan.blocked().is_some());
}

#[test]
fn a_conflict_found_at_confirm_still_has_the_checks_the_mock_lists() {
    // provenance: observed in design/mock/index.html SCREENS.yaml, `conflict`: "Schema valid",
    // "Out of date" (opened at 884213, the cluster has 884297) and "Owned by Helm".
    let (api, _spy) = api_over_fixture(FixtureBackend::demo_with_apply(
        &ApplyBehavior::MovedAfterPrepare,
    ));
    let plan = wait_ticket(api.prepare_apply(gateway_ref(), edited())).unwrap();
    let ApplyOutcome::Conflict(conflict) = wait_ticket(api.apply(plan, Confirmation::default()))
    else {
        panic!("expected a conflict");
    };
    assert_eq!(
        conflict.checks,
        [
            ApplyCheck::SchemaValid,
            ApplyCheck::OutOfDate {
                opened: OPENED.to_owned(),
                now: NOW.to_owned()
            },
            ApplyCheck::OwnedBy {
                kind: OwnerKind::Helm,
                name: "payments-gateway".to_owned()
            },
        ]
    );
}

#[test]
fn a_conflict_found_at_prepare_carries_the_plans_checks_without_a_refusal() {
    // derived: a dry run refused only because the object moved is the conflict, and "Out of
    // date" says so; it must not also show "Refused by the cluster" (the mock's conflict state
    // has no such pill).
    let (api, _spy) = api_over_fixture(FixtureBackend::demo_with_apply(
        &ApplyBehavior::MovedBeforePrepare,
    ));
    let plan = wait_ticket(api.prepare_apply(gateway_ref(), edited())).unwrap();
    let conflict = plan.conflict().expect("moved");
    assert_eq!(conflict.checks, plan.checks());
    assert!(
        !conflict
            .checks
            .iter()
            .any(|c| matches!(c, ApplyCheck::Refused { .. }))
    );
    assert!(matches!(conflict.checks[0], ApplyCheck::OutOfDate { .. }));
}

#[test]
fn rebase_changes_only_the_version_and_applies_nothing() {
    // derived: rule A5. "Reload, keep my edits" is a rebase: the text keeps every edit and
    // names the cluster's version; a replace still needs a new dry run and a new confirmation.
    let (api, spy) = api_over_fixture(FixtureBackend::demo_with_apply(
        &ApplyBehavior::MovedBeforePrepare,
    ));
    let plan = wait_ticket(api.prepare_apply(gateway_ref(), edited())).unwrap();
    let conflict = plan.conflict().expect("moved");
    let rebased = crate::Api::rebase(&edited(), conflict).expect("the text has a version line");
    assert_eq!(rebased, edited().replace("\"884213\"", "\"884297\""));
    assert_eq!(spy.wave5.replaces.load(Ordering::SeqCst), 0);
    // No version line, nothing to rebase.
    assert_eq!(
        crate::Api::rebase(
            &edited().replace("  resourceVersion: \"884213\"\n", ""),
            conflict
        ),
        None
    );
}

#[test]
fn a_secrets_yaml_is_never_read_and_says_unsupported() {
    // derived: rule D7 and the Wave 5 step 0 text: a Secret's YAML holds its values, so the
    // read is refused for good, as the permanent `Unsupported` kind and not an ordinary error.
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    let result = wait_ticket(api.get_yaml(&secret_ref("staging-eu")));
    let lens_core::QueryResult::Error(error) = result else {
        panic!("expected an error");
    };
    assert_eq!(error.kind, QueryErrorKind::Unsupported);
    // provenance: observed in design/mock/index.html SCREENS.yaml, state `secret`.
    assert_eq!(error.message, SECRET_YAML_REFUSAL);
}

const SECRET_YAML_REFUSAL: &str = "A Secret's YAML holds its values, so it is never read or sent \
     anywhere. Use Reveal values on the Secret to see one key at a time.";

#[test]
fn the_dry_run_is_worded_as_the_mock_with_the_number_of_changed_fields() {
    // provenance: observed in design/mock/index.html SCREENS.yaml, `ok`: "The cluster accepted
    // your edit as field manager lens-oss. Compared with the object now, 1 field changes;
    // nothing else moves." Two fields (derived: the plural of the same sentence) is "2 fields
    // change". The count is the plan's own, so the screen does not count.
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    let plan = wait_ticket(api.prepare_apply(gateway_ref(), edited())).unwrap();
    let DryRun::Accepted { summary } = plan.dry_run() else {
        panic!("expected an accepted dry run");
    };
    assert_eq!(
        summary,
        "The cluster accepted your edit as field manager lens-oss. Compared with the object now, \
         1 field changes; nothing else moves."
    );
    let two = edited().replace("replicas: 3", "replicas: 5");
    let plan = wait_ticket(api.prepare_apply(gateway_ref(), two)).unwrap();
    let DryRun::Accepted { summary } = plan.dry_run() else {
        panic!("expected an accepted dry run");
    };
    assert!(
        summary.ends_with("2 fields change; nothing else moves."),
        "{summary}"
    );
}
