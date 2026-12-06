//! Wave 29 (Delivery depth): the new Application fields, the new requests, the `GitOps` list, its
//! figures, issues, activity and the Flux revision chain.
//!
//! provenance (derived; read 2026-12-06 unless noted):
//! - argo-cd `pkg/apis/application/v1alpha1/types.go` (raw.githubusercontent.com/argoproj/argo-cd/
//!   master): `SyncOperation` json names `revision`, `prune`, `dryRun`, `syncStrategy`,
//!   `resources`, `syncOptions`; `SyncOperationResource` `group` (omitempty), `kind`, `name`,
//!   `namespace` (omitempty); `SyncPolicyAutomated` `prune`, `selfHeal`, `allowEmpty`, `enabled`
//!   ("Enable allows apps to explicitly control automated sync"); `OperationInitiator`
//!   `username`, `automated`; `ResourceHealthSource` "inline if not set or appTree"; no
//!   `+kubebuilder:subresource:status` on `Application`.
//! - argo-cd.readthedocs.io/en/stable/user-guide/sync-options/: `Replace=true`,
//!   `ServerSideApply=true`.
//! - argo-cd.readthedocs.io/en/stable/user-guide/auto_sync/: "Rollback cannot be performed against
//!   an application with automated sync enabled"; `spec.syncPolicy.automated.enabled`.
//! - argo-cd.readthedocs.io/en/stable/operator-manual/upgrading/2.14-3.0/: resource health "is
//!   stored externally" and `status.resources[].health` is empty unless persisted.
//! - The Wave 29 mock (`design/mock/index.html`, block "Wave 29 (2026-12-06)", owner approved
//!   2026-12-06): the urgency order, the summary tiles, the health bar's own segments for
//!   unknown and no value, the facet groups (AND across, OR within), the Activity wording, the
//!   running operation pinned on top.
//!
//! `pending` (read only in a model-written summary of `server/application/application.go`, not
//! verbatim): that `TerminateOperation` writes `status.operationState.phase = Terminating`, and
//! that `syncStrategy.hook.force` is the hook form of force. Both need a live run (task 10e).

use super::json::tests::object;
use super::*;
use crate::operators::{ArgoHealth, ArgoSync, OwnerMark};
use serde_json::{Value, json};
use std::time::{Duration, SystemTime};

fn at(secs: u64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(1_800_000_000 + secs)
}

fn app(name: &str, fields: Value) -> ArgoAppRow {
    ArgoAppRow::from_object(&object("argocd", name, "7", fields))
}

fn detail(name: &str, fields: Value) -> ArgoAppDetail {
    ArgoAppDetail::from_object(&object("argocd", name, "7", fields))
}

fn status(health: &str, sync: &str) -> Value {
    json!({"status": {"health": {"status": health}, "sync": {"status": sync}}})
}

fn flux(kind: FluxResourceKind, name: &str, fields: Value) -> FluxRow {
    FluxRow::from_object(kind, &object("flux-system", name, "3", fields))
}

// ---- the Application row ----

#[test]
fn an_automated_block_with_enabled_false_is_manual() {
    let off = app(
        "a",
        json!({"spec": {"syncPolicy": {"automated": {"enabled": false, "prune": true}}}}),
    );
    assert_eq!(off.policy, AutoSync::Manual);
    let on = app(
        "a",
        json!({"spec": {"syncPolicy": {"automated": {"enabled": true, "selfHeal": true}}}}),
    );
    assert_eq!(
        on.policy,
        AutoSync::Automated {
            prune: false,
            self_heal: true
        }
    );
    // A null `enabled` counts as enabled (types.go `IsAutomatedSyncEnabled`).
    let plain = app("a", json!({"spec": {"syncPolicy": {"automated": {}}}}));
    assert!(matches!(plain.policy, AutoSync::Automated { .. }));
}

#[test]
fn the_row_reads_deletion_owner_children_operation_and_health_source() {
    let mut o = object(
        "argocd",
        "storefront-root",
        "7",
        json!({"status": {
            "resourceHealthSource": "appTree",
            "resources": [
                {"group": "argoproj.io", "kind": "Application", "name": "checkout-api", "namespace": "argocd"},
                {"kind": "ConfigMap", "name": "flags", "namespace": "argocd"}],
            "operationState": {"phase": "Failed", "message": "hook failed", "retryCount": 3,
                "startedAt": "2026-12-06T14:02:48Z", "finishedAt": "2026-12-06T14:09:31Z",
                "operation": {"initiatedBy": {"username": "priya.nair@example.com"}}}}}),
    );
    o.lifecycle.deleting_since = Some(at(0));
    o.lifecycle.finalizers = vec!["resources-finalizer.argocd.argoproj.io".into()];
    o.lifecycle.owners = vec![OwnerMark {
        kind: "ApplicationSet".into(),
        name: "platform-addons".into(),
    }];
    let row = ArgoAppRow::from_object(&o);
    assert_eq!(row.child_apps, vec!["checkout-api".to_owned()]);
    assert_eq!(row.health_source, HealthSource::AppTree);
    assert_eq!(row.operation_retries, Some(3));
    assert_eq!(
        row.operation_by,
        Initiator::User {
            username: "priya.nair@example.com".into()
        }
    );
    assert_eq!(row.owner_set.as_deref(), Some("platform-addons"));
    let deleting = row.deleting.clone().expect("a deletion");
    assert_eq!(deleting.since, at(0));
    assert_eq!(
        deleting.finalizers,
        vec!["resources-finalizer.argocd.argoproj.io".to_owned()]
    );
    assert_eq!(
        row.last_operation.and_then(|o| o.message).as_deref(),
        Some("hook failed")
    );
    let other = app(
        "x",
        json!({"status": {"resourceHealthSource": "elsewhere"}}),
    );
    assert_eq!(other.health_source, HealthSource::Other("elsewhere".into()));
    assert_eq!(app("x", json!({})).health_source, HealthSource::Inline);
}

// ---- the requests ----

#[test]
fn sync_options_write_only_what_is_on() {
    let d = detail("payments-gateway", json!({}));
    assert_eq!(
        sync_patch(&d, SyncOptions::default()),
        Ok(json!({"operation": {"sync": {"prune": false}}}))
    );
    let all = SyncOptions {
        prune: true,
        dry_run: true,
        apply_only: true,
        force: true,
        replace: true,
        server_side_apply: true,
    };
    assert_eq!(
        sync_patch(&d, all),
        Ok(json!({"operation": {"sync": {
            "prune": true, "dryRun": true,
            "syncStrategy": {"apply": {"force": true}},
            "syncOptions": ["Replace=true", "ServerSideApply=true"]}}}))
    );
    let hook_force = SyncOptions {
        force: true,
        ..SyncOptions::default()
    };
    assert_eq!(
        sync_patch(&d, hook_force),
        Ok(
            json!({"operation": {"sync": {"prune": false, "syncStrategy": {"hook": {"force": true}}}}})
        )
    );
    assert!(all.is_destructive());
    assert!(
        !SyncOptions {
            server_side_apply: true,
            dry_run: true,
            ..SyncOptions::default()
        }
        .is_destructive()
    );
    let warnings = sync_warnings(&d, hook_force);
    assert!(warnings.iter().any(|w| w.kind == WarningKind::Disruptive));
}

#[test]
fn a_selective_sync_names_declared_resources_only() {
    let d = detail(
        "payments-gateway",
        json!({"status": {"resources": [
            {"group": "apps", "kind": "Deployment", "name": "payments-gateway", "namespace": "payments"},
            {"kind": "Service", "name": "payments-gateway", "namespace": "payments"}]}}),
    );
    let svc = SyncResource {
        group: String::new(),
        kind: "Service".into(),
        namespace: Some("payments".into()),
        name: "payments-gateway".into(),
    };
    assert_eq!(
        sync_selected_patch(&d, SyncOptions::default(), std::slice::from_ref(&svc)),
        Ok(json!({"operation": {"sync": {"prune": false, "resources": [
            {"kind": "Service", "name": "payments-gateway", "namespace": "payments"}]}}}))
    );
    assert!(sync_selected_patch(&d, SyncOptions::default(), &[]).is_err());
    let stranger = SyncResource {
        name: "other".into(),
        ..svc
    };
    assert!(sync_selected_patch(&d, SyncOptions::default(), &[stranger]).is_err());
}

#[test]
fn terminate_only_while_an_operation_runs() {
    let running = detail(
        "cart-worker",
        json!({"status": {"operationState": {"phase": "Running"}}}),
    );
    assert_eq!(
        terminate_patch(&running),
        Ok(json!({"status": {"operationState": {"phase": "Terminating"}}}))
    );
    for phase in ["Succeeded", "Failed", "Terminating"] {
        let d = detail(
            "cart-worker",
            json!({"status": {"operationState": {"phase": phase}}}),
        );
        assert!(terminate_patch(&d).is_err(), "{phase}");
    }
    assert!(terminate_patch(&detail("cart-worker", json!({}))).is_err());
}

#[test]
fn auto_sync_on_writes_enabled_and_off_removes_the_block() {
    let manual = detail("payments-gateway", json!({}));
    assert_eq!(
        auto_sync_patch(&manual, true),
        Ok(json!({"spec": {"syncPolicy": {"automated": {"enabled": true}}}}))
    );
    assert!(auto_sync_patch(&manual, false).is_err());
    let auto = detail(
        "edge-proxy",
        json!({"spec": {"syncPolicy": {"automated": {"selfHeal": true}}}}),
    );
    assert_eq!(
        auto_sync_patch(&auto, false),
        Ok(json!({"spec": {"syncPolicy": {"automated": null}}}))
    );
    assert!(auto_sync_patch(&auto, true).is_err());
}

#[test]
fn an_owning_applicationset_is_a_warning_on_auto_sync() {
    let mut o = object(
        "argocd",
        "edge-proxy",
        "7",
        json!({"spec": {"syncPolicy": {"automated": {"selfHeal": true}}}}),
    );
    o.lifecycle.owners = vec![OwnerMark {
        kind: "ApplicationSet".into(),
        name: "platform-addons".into(),
    }];
    let d = ArgoAppDetail::from_object(&o);
    let warnings = auto_sync_warnings(&d, false);
    assert_eq!(warnings[0].kind, WarningKind::OwnerMayRevert);
    assert!(warnings[0].title.contains("platform-addons"));
    assert!(warnings.iter().any(|w| w.kind == WarningKind::Disruptive));
    assert_eq!(auto_sync_warnings(&detail("x", json!({})), true).len(), 0);
}

#[test]
fn rollback_is_refused_with_auto_sync_and_picks_the_entrys_revision() {
    let history = json!([
        {"id": 34, "revision": "7f3a0c8", "deployedAt": "2026-12-06T14:00:00Z"},
        {"id": 31, "revision": "2d90a41", "deployedAt": "2026-12-04T14:00:00Z"},
        {"id": 30}]);
    let manual = detail("cart-worker", json!({"status": {"history": history}}));
    assert_eq!(
        rollback_patch(&manual, 31, false),
        Ok(json!({"operation": {"sync": {"revision": "2d90a41", "prune": false}}}))
    );
    assert!(rollback_patch(&manual, 99, false).is_err(), "no such entry");
    assert!(rollback_patch(&manual, 30, false).is_err(), "no revision");
    let auto = detail(
        "cart-worker",
        json!({"spec": {"syncPolicy": {"automated": {}}}, "status": {"history": history}}),
    );
    let refused = rollback_patch(&auto, 31, false).unwrap_err();
    assert!(refused.reason.contains("automated sync is on"));
}

// ---- the GitOps list ----

fn items() -> Vec<GitOpsItem> {
    let apps = vec![
        app("healthy-app", status("Healthy", "Synced")),
        app("drifted", status("Healthy", "OutOfSync")),
        app("broken", status("Degraded", "OutOfSync")),
        app(
            "hook-failed",
            json!({"status": {"health": {"status": "Healthy"}, "sync": {"status": "Synced"},
                   "operationState": {"phase": "Failed", "retryCount": 3,
                                      "finishedAt": "2026-12-06T14:09:52Z"}}}),
        ),
        app("hibernating", status("Hibernating", "Synced")),
        app("gone", status("Missing", "OutOfSync")),
        app("moving", status("Progressing", "Synced")),
    ];
    let sets = vec![ArgoAppSetRow::from_object(&object(
        "argocd",
        "preview-envs",
        "2",
        json!({"spec": {"template": {"spec": {"project": "previews"}}}}),
    ))];
    let fx = vec![
        flux(
            FluxResourceKind::Kustomization,
            "payments",
            json!({"status": {"conditions": [{"type": "Ready", "status": "False",
                "reason": "ReconciliationFailed", "lastTransitionTime": "2026-12-06T14:18:00Z"}]}}),
        ),
        flux(
            FluxResourceKind::HelmRelease,
            "ledger-sync",
            json!({"spec": {"suspend": true}}),
        ),
        flux(FluxResourceKind::GitRepository, "platform", json!({})),
    ];
    gitops_items(&apps, &sets, &fx)
}

fn names(items: &[GitOpsItem]) -> Vec<&str> {
    items.iter().map(|i| i.name.as_str()).collect()
}

#[test]
fn the_list_is_most_urgent_first_and_leaves_flux_sources_out() {
    let list = items();
    assert_eq!(
        names(&list),
        vec![
            "hook-failed",
            "payments",
            "broken",
            "gone",
            "drifted",
            "ledger-sync",
            "moving",
            "hibernating",
            "healthy-app",
            "preview-envs",
        ]
    );
    assert_eq!(list[0].urgency, Urgency::Failed);
    assert_eq!(list[1].urgency, Urgency::Failed, "a failing Flux apply");
}

#[test]
fn a_failed_operation_is_flagged_even_when_sync_says_synced() {
    let list = items();
    let failed = list.iter().find(|i| i.name == "hook-failed").unwrap();
    assert!(failed.sync_failed);
    assert_eq!(failed.sync, GitOpsCell::Value(ArgoSync::Synced));
    assert_eq!(
        failed.activity.kind.words(),
        "Sync attempt failed, retried 3 times"
    );
    assert!(failed.activity.kind.is_failure());
}

#[test]
fn a_terminating_app_and_an_applicationset_carry_no_health_of_their_own() {
    let mut o = object("argocd", "promo-banner", "7", status("Healthy", "Synced"));
    o.lifecycle.deleting_since = Some(at(0));
    let list = gitops_items(&[ArgoAppRow::from_object(&o)], &[], &[]);
    assert_eq!(list[0].lifecycle, Lifecycle::Terminating);
    assert_eq!(list[0].health, GitOpsCell::NotApplicable);
    assert_eq!(list[0].activity.kind, GitOpsEvent::PendingDeletion);
    assert_eq!(list[0].activity.at, Some(at(0)));
    let set = items()
        .into_iter()
        .find(|i| i.name == "preview-envs")
        .unwrap();
    assert_eq!(set.health, GitOpsCell::NotApplicable);
    assert_eq!(HealthSegment::of(&set), HealthSegment::NoValue);
}

#[test]
fn the_summary_counts_tiles_and_keeps_unknown_values_out_of_healthy() {
    let list = items();
    let summary = GitOpsSummary::of(&list);
    assert_eq!(summary.total, 10);
    assert_eq!(
        summary.by_kind,
        vec![
            (GitOpsKind::Application, 7),
            (GitOpsKind::ApplicationSet, 1),
            (GitOpsKind::Kustomization, 1),
            (GitOpsKind::HelmRelease, 1),
        ]
    );
    assert_eq!(summary.tile(SummaryTile::OutOfSync), 3);
    assert_eq!(summary.tile(SummaryTile::DegradedOrFailing), 2);
    assert_eq!(summary.tile(SummaryTile::Suspended), 1);
    assert_eq!(summary.tile(SummaryTile::Progressing), 1);
    let healthy = summary
        .segments
        .iter()
        .find(|(s, _)| *s == HealthSegment::Healthy)
        .map(|(_, n)| *n);
    assert_eq!(healthy, Some(3), "healthy-app, drifted, hook-failed");
    assert!(summary.segments.iter().any(
        |(s, n)| matches!(s, HealthSegment::Unsupported(r) if r.contains("Hibernating")) && *n == 1
    ));
    let total: u32 = summary.segments.iter().map(|(_, n)| n).sum();
    assert_eq!(total, 10, "every item is in exactly one segment");
}

#[test]
fn facets_are_counted_and_combine_and_across_or_within() {
    let list = items();
    let all = facets(&list);
    let tool = all.iter().find(|f| f.group == FacetGroup::Tool).unwrap();
    assert_eq!(
        tool.values,
        vec![("Argo CD".to_owned(), 8), ("Flux".to_owned(), 2)]
    );
    let health = all.iter().find(|f| f.group == FacetGroup::Health).unwrap();
    assert!(
        health
            .values
            .iter()
            .any(|(v, n)| v.contains("Hibernating") && *n == 1),
        "an unknown value is listed as reported"
    );
    let mut picks = FacetPicks::new();
    picks.insert(
        FacetGroup::Health,
        ["Degraded".to_owned(), "Missing".to_owned()].into(),
    );
    let shown: Vec<&str> = list
        .iter()
        .filter(|i| passes(i, &picks))
        .map(|i| i.name.as_str())
        .collect();
    assert_eq!(shown, vec!["broken", "gone"]);
    picks.insert(FacetGroup::Sync, ["Synced".to_owned()].into());
    assert!(!list.iter().any(|i| passes(i, &picks)));
}

// ---- issues, activity, cards, the revision chain ----

#[test]
fn a_failed_sync_is_an_issue_with_the_controllers_text_and_our_reading_is_marked() {
    let d = detail(
        "invoice-renderer",
        json!({"status": {
            "health": {"status": "Degraded"}, "sync": {"status": "Synced"},
            "operationState": {"phase": "Failed", "retryCount": 3,
                "message": "one or more synchronization tasks completed unsuccessfully"},
            "conditions": [{"type": "SyncError", "message": "hook failed"}],
            "resources": [{"group": "apps", "kind": "Deployment", "name": "invoice-renderer",
                           "namespace": "billing", "health": {"status": "Degraded"}}]}}),
    );
    let issues = app_issues(&d);
    assert_eq!(issues.len(), 4);
    assert_eq!(issues[0].level, IssueLevel::Failed);
    assert_eq!(issues[0].found_by, FoundBy::Controller);
    assert_eq!(
        issues[0].controller_message.as_deref(),
        Some("one or more synchronization tasks completed unsuccessfully")
    );
    assert!(issues[0].what_happened.contains("after 3 retries"));
    assert_eq!(issues[1].title, "Sync error");
    assert_eq!(issues[2].title, "Deployment is Degraded");
    let ours = issues
        .iter()
        .find(|i| i.found_by == FoundBy::KubeCortex)
        .unwrap();
    assert_eq!(ours.level, IssueLevel::Warning);
    assert_eq!(
        app_issues(&detail("ok", status("Healthy", "Synced"))).len(),
        0
    );
}

#[test]
fn activity_pins_a_running_operation_and_marks_the_current_deployment() {
    let d = detail(
        "cart-worker",
        json!({"status": {
            "operationState": {"phase": "Running", "startedAt": "2026-12-06T14:19:02Z"},
            "history": [
                {"id": 33, "revision": "7f3a0c8", "deployedAt": "2026-12-06T13:58:00Z",
                 "initiatedBy": {"automated": true}},
                {"id": 34, "revision": "7f3a0c8", "deployedAt": "2026-12-06T14:10:00Z"}]}}),
    );
    let rows = app_activity(&d);
    assert_eq!(rows.len(), 3);
    assert!(rows[0].pinned);
    assert_eq!(rows[0].outcome, Outcome::Running);
    assert_eq!(rows[0].history_id, None);
    assert_eq!(rows[1].history_id, Some(34));
    assert!(rows[1].current);
    assert_eq!(rows[2].by, Initiator::Automated);
    assert!(!rows[2].current);
    let ok = detail(
        "x",
        json!({"status": {"operationState": {"phase": "Succeeded"}}}),
    );
    assert!(
        app_activity(&ok).is_empty(),
        "a success is in history already"
    );
}

#[test]
fn attention_lines_are_worst_first_and_cards_count_per_tool() {
    let list = items();
    let lines = attention_lines(&list, &[]);
    assert_eq!(lines[0].level, IssueLevel::Failed);
    assert_eq!(
        lines.iter().map(|l| l.object.as_str()).collect::<Vec<_>>(),
        vec![
            "Application hook-failed",
            "Kustomization payments",
            "Application broken",
            "Application gone",
            "Application drifted",
        ]
    );
    assert_eq!(
        argo_card(&list),
        ArgoCard {
            applications: 7,
            out_of_sync: 3,
            degraded: 1,
            sync_failed: 1
        }
    );
    let failing_source = flux(
        FluxResourceKind::GitRepository,
        "storefront",
        json!({"status": {"conditions": [{"type": "Ready", "status": "False", "reason": "GitOperationFailed"}]}}),
    );
    assert_eq!(
        flux_card(&list, Some(std::slice::from_ref(&failing_source))),
        FluxCard {
            objects: 2,
            failing: 1,
            suspended: 1,
            sources_failing: Some(1)
        }
    );
    assert_eq!(flux_card(&list, None).sources_failing, None);
}

#[test]
fn the_revision_chain_runs_from_fetch_to_apply_to_objects() {
    let source = flux(
        FluxResourceKind::GitRepository,
        "storefront",
        json!({"status": {"artifact": {"revision": "main@sha1:91be3d0"},
            "conditions": [{"type": "Ready", "status": "False"}]}}),
    );
    let k = FluxDetail::from_object(
        FluxResourceKind::Kustomization,
        &object(
            "flux-system",
            "checkout",
            "4",
            json!({"status": {"lastAppliedRevision": "main@sha1:91be3d0",
                "lastAttemptedRevision": "main@sha1:aa11bb2",
                "inventory": {"entries": [{"id": "a"}, {"id": "b"}]}}}),
        ),
    );
    let chain = revision_chain(&k, Some(&source));
    assert_eq!(
        chain.fetched,
        Some((
            "GitRepository/storefront".to_owned(),
            Reported::Value("main@sha1:91be3d0".to_owned())
        ))
    );
    assert!(chain.fetch_failing);
    assert_eq!(
        chain.applied,
        Reported::Value("main@sha1:91be3d0".to_owned())
    );
    assert_eq!(chain.attempted.as_deref(), Some("main@sha1:aa11bb2"));
    assert_eq!(chain.objects, Some(2));
    assert_eq!(revision_chain(&k, None).fetched, None);
}

#[test]
fn health_words_are_the_upstream_constants() {
    assert_eq!(health_word(ArgoHealth::Degraded), "Degraded");
    assert_eq!(sync_word(ArgoSync::OutOfSync), "OutOfSync");
}

#[test]
fn keys_keep_the_wave_10_form_for_applications_and_recent_events_are_newest_first() {
    // derived: the Wave 10/15 list keyed an Application `namespace/name` (ticks and panes);
    // the Wave 29 mock's Recent activity is newest first.
    let list = items();
    let app = list.iter().find(|i| i.name == "broken").unwrap();
    assert_eq!(app.key(), "argocd/broken");
    let k = list.iter().find(|i| i.name == "payments").unwrap();
    assert_eq!(k.key(), "Kustomization/flux-system/payments");
    let recent: Vec<&str> = recent_events(&list, 5)
        .iter()
        .map(|i| i.name.as_str())
        .collect();
    // payments changed at 14:18, hook-failed finished at 14:09; nothing else records a time.
    assert_eq!(recent, vec!["payments", "hook-failed"]);
}

// ---- the list's modes and its facet counts ----

#[test]
fn facet_counts_follow_the_other_groups_and_the_tile_but_list_every_value() {
    // derived: the mock's `w29Facets`: each group is counted over the items that pass the tile
    // and every other group's picks (`w29Pass(i, p, g)` skips its own group), and every value
    // any item has is listed, a zero count included.
    let list = items();
    let mut picks = FacetPicks::new();
    picks.insert(FacetGroup::Tool, ["Flux".to_owned()].into());
    let counted = facet_counts(&list, None, &picks);
    let tool = counted
        .iter()
        .find(|f| f.group == FacetGroup::Tool)
        .unwrap();
    // Its own group is not narrowed by its own pick.
    assert_eq!(
        tool.values,
        vec![("Argo CD".to_owned(), 8), ("Flux".to_owned(), 2)]
    );
    let kind = counted
        .iter()
        .find(|f| f.group == FacetGroup::Kind)
        .unwrap();
    assert!(kind.values.contains(&("Application".to_owned(), 0)));
    assert!(kind.values.contains(&("Kustomization".to_owned(), 1)));
    // The tile narrows every group: out of sync is drifted, broken, gone (all Argo CD).
    let by_tile = facet_counts(&list, Some(SummaryTile::OutOfSync), &FacetPicks::new());
    let tool = by_tile
        .iter()
        .find(|f| f.group == FacetGroup::Tool)
        .unwrap();
    assert_eq!(
        tool.values,
        vec![("Argo CD".to_owned(), 3), ("Flux".to_owned(), 0)]
    );
    assert!(in_view(&list[0], None, &FacetPicks::new()));
    let shown = list
        .iter()
        .filter(|i| in_view(i, Some(SummaryTile::OutOfSync), &FacetPicks::new()))
        .count();
    assert_eq!(shown, 3);
}

#[test]
fn projects_count_their_applications_and_sets_by_health_as_reported() {
    // derived: the mock's `w29ListProjects`: per AppProject, its Applications counted, its
    // ApplicationSets named apart, each application's own health counted (a project has none).
    let in_default = |name: &str, health: &str| {
        app(
            name,
            json!({"spec": {"project": "default"},
                   "status": {"health": {"status": health}, "sync": {"status": "Synced"}}}),
        )
    };
    let apps = vec![
        in_default("a", "Healthy"),
        in_default("b", "Healthy"),
        in_default("c", "Degraded"),
        app("loose", status("Healthy", "Synced")),
    ];
    let sets = vec![ArgoAppSetRow::from_object(&object(
        "argocd",
        "preview-envs",
        "2",
        json!({"spec": {"template": {"spec": {"project": "previews"}}}}),
    ))];
    let list = gitops_items(&apps, &sets, &[]);
    let default = ArgoProjectRow::from_object(&object(
        "argocd",
        "default",
        "1",
        json!({"spec": {"description": "everything else",
                        "destinations": [{"server": "https://kubernetes.default.svc", "namespace": "*"}]}}),
    ));
    let rows = project_summaries(&[default], &list);
    let names: Vec<&str> = rows.iter().map(|p| p.name.as_str()).collect();
    // `previews` is named only by the ApplicationSet's template: listed, marked not read. The
    // application with no project is in none.
    assert_eq!(names, vec!["default", "previews"]);
    let d = &rows[0];
    assert!(d.listed);
    assert_eq!(d.description.as_deref(), Some("everything else"));
    assert_eq!((d.applications, d.sets), (3, 0));
    assert_eq!(
        d.health,
        vec![(HealthSegment::Healthy, 2), (HealthSegment::Degraded, 1)]
    );
    assert_eq!(
        d.destinations,
        vec!["https://kubernetes.default.svc, *".to_owned()]
    );
    let p = &rows[1];
    assert!(!p.listed);
    assert_eq!((p.applications, p.sets), (0, 1));
}

#[test]
fn sources_report_their_fetch_state_and_who_uses_them() {
    // derived: Flux source-controller docs (fluxcd.io/flux/components/source/gitrepositories/,
    // read 2026-12-06): the Ready condition is the fetch state, `status.artifact.revision` the
    // last fetched revision; a Kustomization names its source in `spec.sourceRef`.
    let git = flux(
        FluxResourceKind::GitRepository,
        "platform",
        json!({"spec": {"interval": "1m"},
               "status": {"conditions": [{"type": "Ready", "status": "False", "reason": "GitOperationFailed",
                          "lastTransitionTime": "2026-12-06T14:00:00Z"}]}}),
    );
    let user = flux(
        FluxResourceKind::Kustomization,
        "payments",
        json!({"spec": {"sourceRef": {"kind": "GitRepository", "name": "platform"}}}),
    );
    let other = flux(
        FluxResourceKind::Kustomization,
        "elsewhere",
        json!({"spec": {"sourceRef": {"kind": "GitRepository", "name": "other"}}}),
    );
    let rows = source_summaries(&[git], &[user, other]);
    assert_eq!(rows.len(), 1);
    let s = &rows[0];
    assert_eq!(s.name, "platform");
    assert_eq!(s.state, GitOpsCell::Value(FluxState::Failing));
    assert_eq!(s.used_by, vec!["Kustomization payments".to_owned()]);
    assert_eq!(s.interval.as_deref(), Some("1m"));
    assert!(s.fetched_since.is_some());
}

#[test]
fn a_rollout_waiting_at_a_pause_step_counts_as_paused() {
    // derived: the Wave 29 mock's Rollouts card counts `checkout-web` ("Paused at step 2 of 5",
    // `st:["warn","Paused"]`) as paused although nobody set `spec.paused`; and Argo Rollouts'
    // docs (argo-rollouts.readthedocs.io/en/stable/features/specification/, read 2026-12-06):
    // a canary `pause` step sets `status.phase` Paused with a `CanaryPauseStep` pause condition.
    let step = RolloutRow::from_object(&object(
        "shop",
        "checkout-api",
        "9",
        json!({"spec": {"paused": false, "strategy": {"canary": {"steps": [{"pause": {}}]}}},
               "status": {"phase": "Paused", "currentStepIndex": 0,
                          "pauseConditions": [{"reason": "CanaryPauseStep"}]}}),
    ));
    let running = RolloutRow::from_object(&object(
        "shop",
        "api",
        "9",
        json!({"spec": {"strategy": {"canary": {}}}, "status": {"phase": "Healthy"}}),
    ));
    let card = rollouts_card(&[step, running]);
    assert_eq!((card.rollouts, card.paused), (2, 1));
}
