use kubecortex_api::Confirmation;
use kubecortex_core::{
    ChangeBody, ChangeKind, DryRun, HelmBlock, HelmOp, HelmOutcome, PlanChanges, QueryErrorKind,
    QueryResult, ReleaseRef, ReleaseStatus,
};
use kubecortex_e2e::scenario::BILLING;
use kubecortex_e2e::{Harness, WAIT, await_ticket, eventually, text_of, watch_rows};

fn release(h: &Harness, name: &str) -> ReleaseRef {
    ReleaseRef {
        context: h.context.clone(),
        namespace: BILLING.to_owned(),
        name: name.to_owned(),
    }
}

fn detail(h: &Harness, name: &str) -> kubecortex_core::ReleaseDetail {
    match await_ticket(h.api.release_detail(&release(h, name))) {
        QueryResult::Value(snapshot) => snapshot.value,
        other => panic!("release detail {name}: {other:?}"),
    }
}

#[test]
fn releases_list_shows_good_failed_and_pending_upgrade_statuses() {
    // derived: run.sh. `ledger`: install (rev 1) then `upgrade --set crash=true` without --wait
    // (rev 2, status deployed). `settle`: the same upgrade with `--wait --timeout 20s`, which
    // times out, so Helm records rev 2 as failed. `reports`: upgrade with --wait, then helm is
    // killed with SIGKILL, leaving rev 2 pending-upgrade. Chart: ledger-svc 1.0.0, appVersion 1.0.0
    // (Chart.yaml). Helm status words: helm.sh/docs, release status.
    let h = Harness::connect();
    let got = await_ticket(h.api.releases(&h.context, Harness::ns(BILLING)));
    let QueryResult::Value(snapshot) = got else {
        panic!("releases: {got:?}")
    };
    let list = snapshot.value;
    assert!(list.unreadable.is_empty(), "{:?}", list.unreadable);
    let row = |name: &str| {
        list.rows
            .iter()
            .find(|r| r.name == name)
            .unwrap_or_else(|| panic!("no {name}: {:?}", list.rows))
    };
    // Not asserting ledger's revision/status here: the lifecycle test rolls it back.
    assert!(
        matches!(row("ledger").status, ReleaseStatus::Deployed),
        "{:?}",
        row("ledger")
    );
    assert_eq!(row("reports").revision, 2);
    assert_eq!(row("reports").status, ReleaseStatus::PendingUpgrade);
    assert_eq!(row("reports").chart.as_deref(), Some("ledger-svc"));
    assert_eq!(row("reports").chart_version.as_deref(), Some("1.0.0"));
    assert_eq!(row("reports").app_version.as_deref(), Some("1.0.0"));
    assert_eq!(row("reports").namespace, BILLING);
    let settle = row("settle");
    assert!(matches!(settle.revision, 2 | 3), "{settle:?}"); // 3 if the conflict test already ran
    assert!(settle.updated.is_some());
}

#[test]
fn release_history_has_helms_descriptions_and_a_previous_revision() {
    // derived: Helm writes the description "Install complete" for revision 1 (helm.sh/docs,
    // `helm history`). `reports` is touched by no test that changes it: rev 2 is pending-upgrade.
    // observed (helm v4.3.2, 2026-11-29): the previous revision is NOT marked superseded while the
    // upgrade is pending (Helm does that only when the upgrade succeeds), so rev 1 stays
    // `deployed`; my first derivation (superseded) was wrong.
    let h = Harness::connect();
    let d = detail(&h, "reports");
    let revs: Vec<(i64, Option<ReleaseStatus>)> = d
        .history
        .iter()
        .map(|e| (e.revision, e.status.clone()))
        .collect();
    assert!(
        revs.contains(&(1, Some(ReleaseStatus::Deployed))),
        "{revs:?}"
    );
    assert!(
        revs.contains(&(2, Some(ReleaseStatus::PendingUpgrade))),
        "{revs:?}"
    );
    let first = d.history.iter().find(|e| e.revision == 1).expect("rev 1");
    assert_eq!(first.description.as_deref(), Some("Install complete"));
    assert!(first.readable);
    // previous_revision() only counts deployed/superseded revisions: rev 1.
    assert_eq!(d.previous_revision(), Some(1));
}

#[test]
fn a_release_in_pending_upgrade_blocks_every_operation_and_helm_agrees() {
    // derived: wave-6 plan: lens refuses first with HelmBlock::Pending and plans nothing, whatever
    // Helm itself would do. `reports` is rev 1 (deployed) and rev 2 (pending-upgrade, helm killed
    // with SIGKILL mid-wait), see run.sh. Everything done to Helm directly here is a dry run.
    let h = Harness::connect();
    let reports = release(&h, "reports");
    let block = await_ticket(h.api.helm_block(&h.context, Some(&reports)));
    assert_eq!(
        block,
        Some(HelmBlock::Pending(ReleaseStatus::PendingUpgrade))
    );
    for op in [HelmOp::Rollback { to: 1 }, HelmOp::Uninstall] {
        let plan = await_ticket(h.api.prepare_helm(&reports, op));
        match plan {
            Err(error) => assert_eq!(error.kind, QueryErrorKind::Unsupported, "{op:?}: {error:?}"),
            Ok(plan) => panic!("{op:?} on a pending release produced a plan: {plan:?}"),
        }
    }
    // Nothing above changed the release.
    let still = detail(&h, "reports");
    assert_eq!(still.row.status, ReleaseStatus::PendingUpgrade);
    assert_eq!(still.row.revision, 2);
}

#[test]
fn real_helm_refuses_an_upgrade_of_a_pending_release_so_the_block_reason_holds_for_upgrade() {
    // observed: helm v4.3.2, 2026-11-29, `helm upgrade reports <chart> --dry-run=server` on the
    // pending-upgrade release exits non-zero with "another operation (install/upgrade/rollback)
    // is in progress". This is the case HelmBlock::Pending's text describes.
    let h = Harness::connect();
    let out = h.helm(&[
        "upgrade",
        "reports",
        &chart_path(),
        "-n",
        BILLING,
        "--dry-run=server",
    ]);
    assert!(!out.status.success(), "{}", text_of(&out));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("in progress"), "{}", text_of(&out));
}

#[test]
fn pending_block_reason_matches_what_real_helm_does() {
    // observed: helm v4.3.2 on kindest/node:v1.30.0, 2026-11-29: a real `helm rollback reports 1`
    // on this pending-upgrade release succeeded ("Rollback was a success!"), and the rollback and
    // uninstall dry runs below were both accepted. derived: so the reason KubeCortex AI shows for its
    // pending block must not claim Helm refuses a new operation, and must say Helm itself would
    // accept a rollback or an uninstall. (Replaces the earlier test that asserted Helm refuses,
    // which was the false claim itself and could never pass; see the commit message.)
    let h = Harness::connect();
    let rollback = h.helm(&[
        "rollback",
        "reports",
        "1",
        "-n",
        BILLING,
        "--dry-run=server",
    ]);
    let uninstall = h.helm(&["uninstall", "reports", "-n", BILLING, "--dry-run"]);
    assert!(
        rollback.status.success(),
        "Helm refused a rollback dry run of the pending release: {}",
        text_of(&rollback)
    );
    assert!(
        uninstall.status.success(),
        "Helm refused an uninstall dry run of the pending release: {}",
        text_of(&uninstall)
    );
    let reason = HelmBlock::Pending(ReleaseStatus::PendingUpgrade).reason();
    assert!(
        reason.contains("Helm itself would accept a rollback or an uninstall"),
        "{reason}"
    );
    assert!(
        !reason.contains("does not start a new operation"),
        "{reason}"
    );
}

#[test]
fn helm_info_finds_the_installed_helm() {
    // derived: run.sh and CI both have helm on PATH, major 3 or 4 (the two lines lens supports).
    let h = Harness::connect();
    let info = await_ticket(h.api.helm_info()).expect("helm found");
    assert!(matches!(info.major, 3 | 4), "{info:?}");
    assert!(!info.path.is_empty());
    assert!(
        info.version.starts_with('v')
            || info
                .version
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_digit()),
        "{info:?}"
    );
}

#[test]
fn ledger_lifecycle_diff_dry_runs_then_a_real_rollback_of_the_broken_revision() {
    // derived: `ledger` is chart ledger-svc at rev 1 (good) and rev 2 (crash=true, deployed).
    // Rev 1 -> 2 changes exactly two objects: Deployment ledger (command) and Secret ledger-token
    // (token value CANARY-helm-rev-one-9d41 -> ...rev-two...). Rolling back to 1 therefore
    // changes those two and leaves 0 unchanged; uninstalling removes those two and keeps none.
    // Helm creates revision 3 with the description "Rollback to 1" (helm.sh/docs, `helm
    // rollback`). All steps are in one test because they depend on the revision.
    let h = Harness::connect();
    let ledger = release(&h, "ledger");

    // History and the screened diff (D7).
    let d = detail(&h, "ledger");
    assert_eq!(
        (d.row.revision, d.row.status.clone()),
        (2, ReleaseStatus::Deployed)
    );
    assert_eq!(d.previous_revision(), Some(1));
    let diff = match await_ticket(h.api.release_diff(&ledger, 1, 2)) {
        QueryResult::Value(snapshot) => snapshot.value,
        other => panic!("diff: {other:?}"),
    };
    let deployment = diff
        .objects
        .iter()
        .find(|o| o.kind == "Deployment" && o.name == "ledger")
        .expect("deployment");
    assert_eq!(deployment.change, ChangeKind::Changed);
    let secret = diff
        .objects
        .iter()
        .find(|o| o.kind == "Secret" && o.name == "ledger-token")
        .expect("secret");
    assert_eq!(secret.change, ChangeKind::Changed);
    match &secret.body {
        ChangeBody::SecretKeys {
            changed,
            added,
            removed,
        } => {
            assert_eq!(
                (changed.as_slice(), added.len(), removed.len()),
                (&["token".to_owned()][..], 0, 0)
            );
        }
        other => panic!("a Secret's diff must carry key names only: {other:?}"),
    }
    for object in &diff.objects {
        if let ChangeBody::Lines(lines) = &object.body {
            for line in lines {
                assert!(
                    !line.text.contains("CANARY"),
                    "{} line shows a canary: {}",
                    object.name,
                    line.text
                );
            }
        }
    }

    // Dry runs change nothing: the revision stays 2 after both.
    let rollback = await_ticket(h.api.prepare_helm(&ledger, HelmOp::Rollback { to: 1 }))
        .expect("rollback plan");
    assert!(!rollback.blocked(), "{}", rollback.dry_run_line());
    assert_eq!(rollback.bound_revision(), 2);
    assert!(
        matches!(rollback.dry_run(), DryRun::Accepted { .. }),
        "{:?}",
        rollback.dry_run()
    );
    match rollback.changes() {
        PlanChanges::Rollback { changed, unchanged } => {
            let mut names: Vec<(&str, &str)> = changed
                .iter()
                .map(|k| (k.kind.as_str(), k.name.as_str()))
                .collect();
            names.sort_unstable();
            assert_eq!(
                names,
                vec![("Deployment", "ledger"), ("Secret", "ledger-token")]
            );
            assert_eq!(*unchanged, 0);
        }
        other @ PlanChanges::Uninstall { .. } => panic!("{other:?}"),
    }
    let uninstall =
        await_ticket(h.api.prepare_helm(&ledger, HelmOp::Uninstall)).expect("uninstall plan");
    assert!(!uninstall.blocked(), "{}", uninstall.dry_run_line());
    assert!(
        matches!(uninstall.dry_run(), DryRun::Accepted { .. }),
        "{:?}",
        uninstall.dry_run()
    );
    match uninstall.changes() {
        PlanChanges::Uninstall {
            objects,
            kept,
            revisions,
        } => {
            let mut names: Vec<(&str, &str)> = objects
                .iter()
                .map(|k| (k.kind.as_str(), k.name.as_str()))
                .collect();
            names.sort_unstable();
            assert_eq!(
                names,
                vec![("Deployment", "ledger"), ("Secret", "ledger-token")]
            );
            assert!(kept.is_empty(), "{kept:?}");
            assert_eq!(*revisions, 2);
        }
        other @ PlanChanges::Rollback { .. } => panic!("{other:?}"),
    }
    drop(uninstall);
    assert_eq!(
        detail(&h, "ledger").row.revision,
        2,
        "the dry runs must not change the release"
    );

    // The real rollback of the broken revision.
    match await_ticket(h.api.run_helm_op(rollback, Confirmation::default())) {
        HelmOutcome::Done {
            new_revision,
            summary,
        } => {
            assert_eq!(new_revision, Some(3), "{summary}");
        }
        other => panic!("rollback: {other:?}"),
    }
    let after = detail(&h, "ledger");
    assert_eq!(
        (after.row.revision, after.row.status.clone()),
        (3, ReleaseStatus::Deployed)
    );
    let third = after
        .history
        .iter()
        .find(|e| e.revision == 3)
        .expect("rev 3");
    assert_eq!(third.description.as_deref(), Some("Rollback to 1"));
    let rev2 = after
        .history
        .iter()
        .find(|e| e.revision == 2)
        .expect("rev 2");
    assert_eq!(rev2.status, Some(ReleaseStatus::Superseded));

    // The cluster follows: the crashing pod is replaced by one that runs.
    let pods = h.api.watch_pods(&h.context, Harness::ns(BILLING));
    let rows = watch_rows(&pods, "ledger pod running again", |rows| {
        rows.iter()
            .filter(|p| p.name.starts_with("ledger-"))
            .any(|p| p.status == "Running" && p.ready.ready == 1)
    });
    assert!(
        rows.iter()
            .filter(|p| p.name.starts_with("ledger-"))
            .all(|p| p.status != "CrashLoopBackOff")
            || rows.len() > 1
    );
}

#[test]
fn a_helm_plan_bound_to_a_revision_that_moved_is_a_conflict_then_uninstall_is_real() {
    // derived: `settle` is at rev 2 (failed). The plan binds to rev 2; an outside `helm upgrade`
    // makes rev 3; confirming must answer Conflict { bound: 2, now: 3 } and run nothing (rule
    // A5). A fresh plan then uninstalls it: Helm removes the release and all its revisions.
    let h = Harness::connect();
    let settle = release(&h, "settle");
    let plan = await_ticket(h.api.prepare_helm(&settle, HelmOp::Rollback { to: 1 })).expect("plan");
    assert_eq!(plan.bound_revision(), 2);
    let chart = chart_path();
    let up = h.helm(&["upgrade", "settle", &chart, "-n", BILLING]);
    assert!(up.status.success(), "{}", text_of(&up));
    match await_ticket(h.api.run_helm_op(plan, Confirmation::default())) {
        HelmOutcome::Conflict(conflict) => assert_eq!((conflict.bound, conflict.now), (2, 3)),
        other => panic!("expected a conflict: {other:?}"),
    }
    assert_eq!(
        detail(&h, "settle").row.revision,
        3,
        "a conflict must not run the rollback"
    );

    let plan = await_ticket(h.api.prepare_helm(&settle, HelmOp::Uninstall)).expect("plan");
    match await_ticket(h.api.run_helm_op(plan, Confirmation::default())) {
        HelmOutcome::Done { .. } => {}
        other => panic!("uninstall: {other:?}"),
    }
    eventually(
        "settle to be gone from the list",
        WAIT,
        || match await_ticket(h.api.releases(&h.context, Harness::ns(BILLING))) {
            QueryResult::Value(s) if s.value.rows.iter().all(|r| r.name != "settle") => Ok(()),
            other => Err(format!("{other:?}")),
        },
    );
    let gone = h.kubectl(&["-n", BILLING, "get", "deployment", "settle"]);
    assert!(
        !gone.status.success(),
        "the deployment must be gone: {}",
        text_of(&gone)
    );
}

fn chart_path() -> String {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("scenario/charts/ledger-svc")
        .to_string_lossy()
        .into_owned()
}
