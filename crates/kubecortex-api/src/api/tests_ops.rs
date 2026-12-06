//! Wave 24 through `Api`, over the fixture backend: every change passes the one gate, nothing is
//! sent before it, and copies end to end.
//!
//! Provenance: derived from rules A4, A5, A10 and A11 in docs/engineering-rules.md and the Wave 24
//! rows of design/mock/NOTES.md (approved 2026-12-05). The objects are fictional.
#![cfg(feature = "fixtures")]
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] functions; a failed setup should fail the test"
)]

use super::test_support_free::{api_over, wait_ticket, wait_until};
use crate::{
    ActionBehavior, Api, ClashAnswer, Confirmation, CopyEnd, CopyRequest, CopyView, DebugRequest,
    DebugStart, FileScript, FixtureBackend, OpPlan, Transfer, UploadRequest,
};
use kubecortex_core::{
    ActionOutcome, ContextId, GatedPatchTarget, NamespaceScope, ObjectOp, ObjectRef,
    QueryErrorKind, ResourceKind,
};
use std::path::Path;
use std::sync::Arc;
use tempfile::TempDir;

fn api(backend: FixtureBackend) -> (Api, Arc<FixtureBackend>) {
    let backend = Arc::new(backend);
    (api_over(backend.clone()), backend)
}

fn demo() -> (Api, Arc<FixtureBackend>) {
    api(FixtureBackend::demo_with(|_| {}))
}

fn object(kind: ResourceKind, namespace: Option<&str>, name: &str) -> GatedPatchTarget {
    ObjectRef {
        context: ContextId("staging-eu".into()),
        namespace: namespace.map(str::to_owned),
        kind,
        name: name.into(),
    }
    .patch_target()
}

fn cache() -> GatedPatchTarget {
    object(
        ResourceKind::StatefulSet,
        Some("ledger-sync"),
        "ledger-cache",
    )
}

fn pod() -> ObjectRef {
    ObjectRef {
        context: ContextId("staging-eu".into()),
        namespace: Some("checkout".into()),
        kind: ResourceKind::Pod,
        name: "checkout-api-7d9f8c6b5-2xkqp".into(),
    }
}

fn plan(api: &Api, op: ObjectOp, target: GatedPatchTarget) -> OpPlan {
    wait_ticket(api.prepare_object_op(op, target)).unwrap()
}

fn confirm(api: &Api, plan: OpPlan) -> ActionOutcome {
    wait_ticket(api.confirm_op(plan, Confirmation::default()))
}

#[test]
fn a_delete_says_what_it_does_and_runs_once_confirmed() {
    let (api, backend) = demo();
    let plan = plan(&api, ObjectOp::Delete, cache());
    assert!(plan.effect().contains("volume claims and their data stay"));
    assert!(!plan.needs_typed_name());
    assert!(backend.object_ops().is_empty(), "preparing changes nothing");
    assert!(matches!(confirm(&api, plan), ActionOutcome::Done { .. }));
    assert_eq!(backend.object_ops(), [(ObjectOp::Delete, cache())]);
}

#[test]
fn a_namespace_is_only_deleted_with_its_name_typed() {
    let (api, backend) = demo();
    let target = object(ResourceKind::Namespace, None, "ledger-sync");
    for typed in [None, Some("ledger"), Some("ledger-sync ")] {
        let plan = plan(&api, ObjectOp::Delete, target.clone());
        assert!(plan.needs_typed_name());
        let typed_name = typed.map(str::to_owned);
        let outcome = wait_ticket(api.confirm_op(plan, Confirmation { typed_name }));
        // Not "protected context": this one is not.
        assert_eq!(
            outcome,
            ActionOutcome::Cancelled {
                reason: "type the name ledger-sync to confirm".into()
            }
        );
    }
    assert_eq!(backend.object_ops(), []);
    let plan = plan(&api, ObjectOp::Delete, target);
    let typed_name = Some("ledger-sync".to_owned());
    let outcome = wait_ticket(api.confirm_op(plan, Confirmation { typed_name }));
    assert!(matches!(outcome, ActionOutcome::Done { .. }));
}

#[test]
fn a_scale_starts_from_what_the_object_asks_for_now() {
    let (api, _) = demo();
    let mut workload = pod();
    workload.kind = ResourceKind::StatefulSet;
    workload.namespace = Some("payments".into());
    workload.name = "fraud-score".into();
    // `spec.replicas` of the mock's fraud-score is 2.
    assert_eq!(wait_ticket(api.replicas_now(&workload)).unwrap(), 2);
    workload.name = "unknown".into();
    assert!(wait_ticket(api.replicas_now(&workload)).is_err());
}

#[test]
fn what_is_not_offered_is_refused_before_any_call() {
    let (api, _) = demo();
    for (op, target) in [
        (ObjectOp::Delete, object(ResourceKind::Node, None, "node-a")),
        (
            ObjectOp::Restart,
            object(ResourceKind::Job, Some("shop"), "sync"),
        ),
        (
            ObjectOp::Scale { replicas: 2 },
            object(ResourceKind::DaemonSet, Some("shop"), "agent"),
        ),
    ] {
        assert!(
            wait_ticket(api.prepare_object_op(op, target)).is_err(),
            "{op:?}"
        );
    }
}

#[test]
fn a_protected_context_refuses_all_five() {
    let (api, backend) = demo();
    let context = ContextId("staging-eu".into());
    // A plan from before the context was protected does not slip through.
    let early = plan(&api, ObjectOp::Delete, cache());
    api.set_protected(&context, true).unwrap();
    assert!(matches!(
        confirm(&api, early),
        ActionOutcome::Cancelled { .. }
    ));
    let into = TempDir::new().unwrap();
    let errors = [
        wait_ticket(api.prepare_object_op(ObjectOp::Delete, cache())).unwrap_err(),
        wait_ticket(api.prepare_object_op(ObjectOp::Scale { replicas: 1 }, cache())).unwrap_err(),
        wait_ticket(api.prepare_object_op(ObjectOp::Restart, cache())).unwrap_err(),
        wait_ticket(api.prepare_debug(debug("busybox:1.36"))).unwrap_err(),
        wait_ticket(api.prepare_upload(upload(into.path()))).unwrap_err(),
        match ended(&api.copy_from(copy("/var/log/checkout", into.path()))).end {
            Some(CopyEnd::Failed(error)) => error,
            other => panic!("{other:?}"),
        },
    ];
    for error in errors {
        assert_eq!(error.kind, QueryErrorKind::Unsupported, "{error:?}");
        assert!(error.message.contains("A11"), "{error:?}");
    }
    assert_eq!(backend.object_ops(), []);
}

#[test]
fn a_refused_dry_run_and_a_moved_object_change_nothing() {
    let refusal = "statefulsets.apps is forbidden";
    let (api, backend) = self::api(FixtureBackend::demo_with(|s| {
        s.actions = ActionBehavior::Reject(QueryErrorKind::Forbidden, refusal.into());
    }));
    let outcome = confirm(&api, plan(&api, ObjectOp::Delete, cache()));
    let ActionOutcome::Cancelled { reason } = outcome else {
        panic!("{outcome:?}");
    };
    assert!(reason.contains(refusal));
    assert_eq!(backend.object_ops(), []);
    let (api, backend) = self::api(FixtureBackend::demo_with(|s| {
        s.actions = ActionBehavior::Conflict;
    }));
    let outcome = confirm(&api, plan(&api, ObjectOp::Delete, cache()));
    assert!(matches!(outcome, ActionOutcome::Conflict { .. }));
    assert_eq!(backend.object_ops(), []);
}

#[test]
fn a_plan_dies_with_its_context_and_with_the_lock() {
    let (api, backend) = demo();
    let early = plan(&api, ObjectOp::Delete, cache());
    api.cancel_pending(&ContextId("staging-eu".into()));
    assert!(matches!(
        confirm(&api, early),
        ActionOutcome::Cancelled { .. }
    ));
    assert_eq!(backend.object_ops(), []);
}

fn debug(image: &str) -> DebugRequest {
    DebugRequest {
        pod: pod(),
        image: image.into(),
        sees: Some("api".into()),
    }
}

#[test]
fn a_debug_container_is_added_after_the_confirmation() {
    let (api, _) = self::api(FixtureBackend::demo_with(|s| {
        s.ops.missing_images.push("nowhere:1".into());
    }));
    let add = |image: &str| {
        let plan = wait_ticket(api.prepare_debug(debug(image))).unwrap();
        let name = plan.debug_container().unwrap().to_owned();
        assert!(plan.effect().contains("cannot be removed"));
        assert!(matches!(confirm(&api, plan), ActionOutcome::Done { .. }));
        let start = wait_ticket(api.debug_started(&pod(), &name));
        (name, start)
    };
    assert_eq!(
        add("busybox:1.36"),
        ("debugger-1".into(), DebugStart::Running)
    );
    let (name, start) = add("nowhere:1");
    assert_eq!(name, "debugger-2");
    assert_eq!(start, DebugStart::CannotPull("ImagePullBackOff".into()));
    let dropped = wait_ticket(api.prepare_debug(debug("busybox:1.36"))).unwrap();
    drop(dropped);
    let now = wait_ticket(api.pod_now(&pod())).unwrap();
    assert_eq!(now.debug_containers, ["debugger-1", "debugger-2"]);
    assert!(wait_ticket(api.prepare_debug(debug("two words"))).is_err());
}

fn copy(path: &str, into: &Path) -> CopyRequest {
    CopyRequest {
        pod: pod(),
        container: "api".into(),
        path: path.into(),
        into: into.to_owned(),
    }
}

fn ended(transfer: &Transfer) -> CopyView {
    wait_until(|| transfer.view().end.is_some());
    transfer.view()
}

#[test]
fn a_folder_is_copied_out_of_a_container() {
    let (api, _) = demo();
    let into = TempDir::new().unwrap();
    let view = ended(&api.copy_from(copy("/var/log/checkout/", into.path())));
    let saved = into.path().join("checkout");
    let unread = Vec::new();
    let (log, orders) = (
        saved.join("access.log"),
        saved.join("2026-12-05/orders.log"),
    );
    assert_eq!(view.end, Some(CopyEnd::Complete { saved, unread }));
    // "GET /healthz 200\n" is 17 bytes and "order 7731\n" is 11, counted by hand.
    assert_eq!((view.files, view.bytes), (2, 17 + 11));
    assert_eq!(std::fs::read_to_string(log).unwrap(), "GET /healthz 200\n");
    assert_eq!(std::fs::read_to_string(orders).unwrap(), "order 7731\n");
}

#[test]
fn a_copy_waits_for_the_answer_about_a_file_that_is_here() {
    let (api, _) = demo();
    let into = TempDir::new().unwrap();
    let here = into.path().join("settings.json");
    std::fs::write(&here, "mine").unwrap();
    let transfer = api.copy_from(copy("/app/settings.json", into.path()));
    wait_until(|| transfer.view().asking.is_some());
    assert_eq!(transfer.view().end, None);
    transfer.answer(ClashAnswer::KeepBoth, false);
    assert!(matches!(
        ended(&transfer).end,
        Some(CopyEnd::Complete { .. })
    ));
    assert_eq!(std::fs::read_to_string(here).unwrap(), "mine");
    assert!(into.path().join("settings (1).json").exists());
    // Dropping a copy that waits ends it.
    drop(api.copy_from(copy("/app/settings.json", into.path())));
}

/// How a copy of `/var/log/checkout` ends when the container answers with `script`.
fn end_with(script: FileScript) -> (Option<CopyEnd>, u64) {
    let (api, _) = self::api(FixtureBackend::demo_with(|s| {
        let key = ("checkout".into(), pod().name, "api".into());
        s.ops.files.insert(key, script);
    }));
    let into = TempDir::new().unwrap();
    let view = ended(&api.copy_from(copy("/var/log/checkout", into.path())));
    (view.end, view.files)
}

#[test]
fn a_copy_that_is_not_whole_is_never_called_done() {
    use crate::ExecEnd;
    let mut header = tar::Header::new_gnu();
    header.set_size(600);
    let mut builder = tar::Builder::new(Vec::new());
    let data = vec![b'x'; 600];
    builder
        .append_data(&mut header, "./checkout/access.log", data.as_slice())
        .unwrap();
    let whole = builder.into_inner().unwrap();
    let sends = |length: usize, stderr: &str, end: ExecEnd| FileScript::Sends {
        stdout: whole[..length].to_vec(),
        stderr: stderr.into(),
        end,
    };
    let dropped = "The connection dropped.".to_owned();
    // Inside a file; then after a whole one, where the archive itself looks complete.
    assert_eq!(
        end_with(sends(700, "", ExecEnd::Lost)),
        (
            Some(CopyEnd::Stopped {
                reason: dropped.clone(),
                removed: Some("checkout/access.log".into()),
            }),
            0
        )
    );
    assert_eq!(
        end_with(sends(1536, "", ExecEnd::Lost)),
        (
            Some(CopyEnd::Stopped {
                reason: dropped,
                removed: None
            }),
            1
        )
    );
    // derived: GNU tar exits 2 after "Permission denied" on one file and still sends the others.
    let said = "tar: ./checkout/secret: Cannot open: Permission denied\n\
                tar: Exiting with failure status due to previous errors\n";
    let (end, files) = end_with(sends(whole.len(), said, ExecEnd::Exited(2)));
    let Some(CopyEnd::Complete { unread, .. }) = end else {
        panic!("{end:?}");
    };
    assert_eq!(files, 1);
    assert_eq!(
        unread,
        ["./checkout/secret: Cannot open: Permission denied"]
    );
    assert_eq!(end_with(FileScript::NoTar).0, Some(CopyEnd::NoTar));
    let (end, _) = end_with(FileScript::Files(Vec::new()));
    let Some(CopyEnd::Failed(error)) = end else {
        panic!("{end:?}");
    };
    assert!(error.message.contains("No such file"), "{error:?}");
}

fn upload(from: &Path) -> UploadRequest {
    UploadRequest {
        pod: pod(),
        container: "api".into(),
        from: from.to_owned(),
        into: "/tmp".into(),
    }
}

#[test]
fn a_file_is_copied_into_a_container_after_the_confirmation() {
    let (api, backend) = demo();
    let root = TempDir::new().unwrap();
    let from = root.path().join("prices.json");
    std::fs::write(&from, "{}").unwrap();
    let plan = wait_ticket(api.prepare_upload(upload(&from))).unwrap();
    assert!(
        plan.effect()
            .contains("prices.json (1 file, 2 bytes) into /tmp")
    );
    assert_eq!(backend.received_files(), []);
    assert_eq!(
        confirm(&api, plan),
        ActionOutcome::Done {
            summary: "Copied 1 file, 2 bytes into /tmp in api".into()
        }
    );
    let received = backend.received_files();
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].into, "/tmp");
    let mut archive = tar::Archive::new(received[0].archive.as_slice());
    let names: Vec<_> = archive
        .entries()
        .unwrap()
        .map(|e| e.unwrap().path().unwrap().into_owned())
        .collect();
    assert_eq!(names, [Path::new("prices.json")]);
    let no_tar = UploadRequest {
        container: "proxy".into(),
        ..upload(&from)
    };
    let error = wait_ticket(api.prepare_upload(no_tar)).unwrap_err();
    assert!(error.message.contains("no tar"), "{error:?}");
}

#[test]
fn pod_use_is_read_per_namespace() {
    let (api, _) = demo();
    let row = |name: &str| {
        crate::fixture_backend::pod(
            "checkout",
            name,
            "Running",
            (1, 1),
            0,
            None,
            std::time::Duration::from_mins(1),
        )
    };
    for scope in [
        NamespaceScope::All,
        NamespaceScope::One("checkout".to_owned()),
        NamespaceScope::of(vec!["checkout".to_owned(), "payments".to_owned()]).unwrap(),
    ] {
        let uses = wait_ticket(api.pods_usage(&ContextId("staging-eu".into()), &scope));
        let pod = uses.of(&row("cart-worker-5c8b7f9d4-hh2lz")).unwrap();
        assert_eq!((pod.cpu_millis, pod.memory_bytes), (12, 88 << 20));
    }
    let none =
        wait_ticket(api.pods_usage(&ContextId("prod-payments".into()), &NamespaceScope::All));
    assert_eq!(none.nothing(), Some(&crate::NoUsage::NoMetricsServer));
}

/// A proposal is JSON; nothing in it can name a Wave 24 change (rule A10).
#[test]
fn no_proposal_can_carry_one_of_these_changes() {
    use kubecortex_core::{Action, McpChange};
    for text in [
        r#"{"Delete":null}"#,
        r#""Delete""#,
        r#""Restart""#,
        r#"{"Scale":{"replicas":3}}"#,
        r#""DeleteObject""#,
        r#""DebugContainer""#,
        r#""FileCopy""#,
    ] {
        assert!(serde_json::from_str::<Action>(text).is_err(), "{text}");
        assert!(serde_json::from_str::<McpChange>(text).is_err(), "{text}");
    }
}
