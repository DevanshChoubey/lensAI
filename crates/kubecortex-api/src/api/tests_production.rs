//! Production is PR-only (rule A11) through `Api`, over the fixture backend: every write path
//! refuses on a production context before any dry run or call, the allowed actions still pass
//! the usual gate, the live flag is re-checked at confirm, turning production off needs the
//! context's name typed and is recorded, and the pull request draft finds its Git source.
//!
//! Provenance for every expectation: derived from rule A11 in docs/engineering-rules.md, the
//! A11 row of docs/plans/decisions.md (owner decision 2026-11-30) and design/mock/NOTES.md
//! "Production is PR-only (A11)": on production only reads, logs, port forward, Secret reveal,
//! Argo CD sync, Flux reconcile and Rollout promote and abort are confirmed as usual; a change
//! that can be a manifest patch is a pull request draft; anything else is `Unsupported` naming
//! A11; the protected flag is turned off only with the context's name typed, and that is
//! audited. The fixture's objects, names and versions are invented, not observed cluster data.
#![cfg(feature = "fixtures")]

use super::test_support::{api_over_fixture, api_with, ctx, gateway_ref, pod_ref};
use super::test_support_free::{api_over, wait_ticket};
use crate::settings::SettingsStore;
use crate::{
    ActionBehavior, ChangeKind, Confirmation, DeliverySource, FixtureBackend, GitSource,
    LinkedRepo, LinkedRepoError, PathRule, ProductionDraft, ProductionFlagError, ProductionVerdict,
};
use kubecortex_core::esync::{DataEntry, EsoKind, EsoVersion, ExternalSecretForm, PolicyChoice};
use kubecortex_core::{
    Action, ActionOutcome, ApplyOutcome, ContextId, FluxResourceKind, GatedPatchTarget, HelmOp,
    McpChange, ObjectRef, QueryError, QueryErrorKind, QueryResult, ReleaseRef, ResourceKind,
    RolloutAction, Settings, SyncOptions, TermSize, TermState, TerminalKind,
};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

fn typed(name: &str) -> Confirmation {
    Confirmation {
        typed_name: Some(name.to_owned()),
    }
}

/// The refusal every write path returns on production: `Unsupported`, naming A11.
fn assert_a11(error: &QueryError) {
    assert_eq!(error.kind, QueryErrorKind::Unsupported, "{error:?}");
    assert!(error.message.contains("A11"), "{}", error.message);
}

fn object(context: &str, kind: ResourceKind, namespace: Option<&str>, name: &str) -> ObjectRef {
    ObjectRef {
        context: ctx(context),
        namespace: namespace.map(str::to_owned),
        kind,
        name: name.to_owned(),
    }
}

/// The demo fixture with `staging-eu` (where its delivery, Helm and External Secrets objects
/// live) marked production.
fn demo_on_production() -> (crate::Api, Arc<FixtureBackend>) {
    let backend = Arc::new(FixtureBackend::demo_dropping_after(Duration::from_hours(1)));
    let api = api_over(backend.clone());
    api.set_protected(&ctx("staging-eu"), true).unwrap();
    (api, backend)
}

#[test]
fn every_cluster_action_is_refused_on_production_before_its_dry_run() {
    let (api, spy) = api_with(&ActionBehavior::Accept, vec![]);
    api.set_protected(&ctx("prod-payments"), true).unwrap();
    let deployment = object(
        "prod-payments",
        ResourceKind::Deployment,
        Some("payments"),
        "api",
    );
    let node = object("prod-payments", ResourceKind::Node, None, "node-a");
    let cases = [
        (Action::DeletePod, pod_ref("prod-payments")),
        (Action::ScaleDeployment { replicas: 3 }, deployment.clone()),
        (Action::ScaleDeployment { replicas: 0 }, deployment.clone()),
        (Action::RestartDeployment, deployment),
        (Action::CordonNode, node.clone()),
        (Action::UncordonNode, node.clone()),
        (Action::DrainNode, node),
    ];
    for (action, target) in cases {
        let error = wait_ticket(api.prepare(action, target)).unwrap_err();
        assert_a11(&error);
    }
    assert_eq!(spy.wave5.prepares.load(Ordering::SeqCst), 0, "no dry run");
    assert_eq!(spy.executes.load(Ordering::SeqCst), 0);
}

#[test]
fn the_same_actions_off_production_still_reach_the_dry_run() {
    // The gate is A11's, not a blanket refusal: staging-eu is not production.
    let (api, spy) = api_with(&ActionBehavior::Accept, vec![]);
    api.set_protected(&ctx("prod-payments"), true).unwrap();
    let plan = wait_ticket(api.prepare(Action::DeletePod, pod_ref("staging-eu"))).unwrap();
    assert!(!plan.needs_typed_name());
    assert_eq!(spy.wave5.prepares.load(Ordering::SeqCst), 1);
}

#[test]
fn edit_yaml_and_pod_exec_are_refused_on_production_before_any_call() {
    let (api, spy) = api_over_fixture(FixtureBackend::demo());
    api.set_protected(&ctx("staging-eu"), true).unwrap();
    let edited = crate::fixture_backend::payments_gateway_yaml_for_tests("884213", 3, "6.4.2");
    assert_a11(&wait_ticket(api.prepare_apply(gateway_ref(), edited)).unwrap_err());
    assert_a11(
        &wait_ticket(api.prepare_node_shell(
            ctx("staging-eu"),
            "ip-10-4-3-08.example.internal".to_owned(),
        ))
        .unwrap_err(),
    );
    let session = api.open_terminal(
        &TerminalKind::PodExec {
            target: object(
                "staging-eu",
                ResourceKind::Pod,
                Some("checkout"),
                "checkout-api-7d9f8c6b5-2xkqp",
            ),
            container: "app".to_owned(),
            command: Vec::new(),
        },
        TermSize::default(),
    );
    match session.state() {
        TermState::Failed(error) => assert_a11(&error),
        other @ (TermState::Connecting
        | TermState::Open
        | TermState::Ended { .. }
        | TermState::NoShell(_)) => panic!("expected a refused session, got {other:?}"),
    }
    assert_eq!(spy.wave5.dry_runs.load(Ordering::SeqCst), 0);
    assert_eq!(spy.wave5.replaces.load(Ordering::SeqCst), 0);
    assert_eq!(spy.wave5.execs.load(Ordering::SeqCst), 0);
    assert_eq!(spy.wave5.pod_creates.load(Ordering::SeqCst), 0);
}

#[test]
fn helm_rollback_and_uninstall_are_refused_on_production() {
    let (api, _) = demo_on_production();
    let release = ReleaseRef {
        context: ctx("staging-eu"),
        namespace: "payments".to_owned(),
        name: "payments-gateway".to_owned(),
    };
    for op in [HelmOp::Rollback { to: 1 }, HelmOp::Uninstall] {
        assert_a11(&wait_ticket(api.prepare_helm(&release, op)).unwrap_err());
    }
}

#[test]
fn a_merge_patch_and_an_external_secret_create_are_refused_on_production() {
    let (api, backend) = demo_on_production();
    let request = crate::MergePatchRequest {
        target: GatedPatchTarget {
            context: ctx("staging-eu"),
            group: "argoproj.io".into(),
            version: "v1alpha1".into(),
            kind: "Application".into(),
            plural: "applications".into(),
            namespace: Some("argocd".into()),
            name: "checkout".into(),
        },
        resource_version: "7002".into(),
        patch: serde_json::json!({"metadata": {"labels": {"team": "shop"}}}),
        verb: "Label".into(),
        risk: kubecortex_core::ActionRisk::Write,
        effect: "Adds a label.".into(),
        controller_dependent: false,
    };
    assert_a11(&wait_ticket(api.prepare_merge_patch(request.clone())).unwrap_err());
    assert_a11(&wait_ticket(api.prepare_status_patch(request)).unwrap_err());
    let form = ExternalSecretForm {
        version: EsoVersion::V1,
        namespace: "shop".into(),
        name: "new-token".into(),
        store_kind: EsoKind::ClusterSecretStore,
        store_name: "vault-eu".into(),
        refresh_interval: "1h".into(),
        target_name: None,
        creation_policy: PolicyChoice::Owner,
        data: vec![DataEntry {
            secret_key: "token".into(),
            remote_key: "shop/new".into(),
            property: None,
        }],
    };
    assert_a11(&wait_ticket(api.prepare_esync_create(&ctx("staging-eu"), &form)).unwrap_err());
    assert_eq!(backend.applied_patches().len(), 0);
    assert_eq!(
        backend.created_external_secrets(&ctx("staging-eu")).len(),
        0
    );
}

#[test]
fn the_delivery_actions_a11_does_not_name_are_refused_on_production() {
    let (api, backend) = demo_on_production();
    let staging = ctx("staging-eu");
    let refused = |r: Result<crate::DeliveryPlan, crate::DeliveryPrepareError>| match r {
        Err(crate::DeliveryPrepareError::Failed(e)) => assert_a11(&e),
        other => panic!("expected the A11 refusal, got {other:?}"),
    };
    refused(wait_ticket(api.prepare_argo_refresh(
        &staging,
        "argocd",
        "checkout",
        kubecortex_core::RefreshKind::Hard,
    )));
    refused(wait_ticket(api.prepare_flux_suspend(
        &staging,
        FluxResourceKind::Kustomization,
        "flux-system",
        "apps",
    )));
    for action in [
        RolloutAction::Pause,
        RolloutAction::Resume,
        RolloutAction::Retry,
        RolloutAction::PromoteFull,
    ] {
        refused(wait_ticket(api.prepare_rollout(
            &staging,
            "shop",
            "checkout-api",
            action,
        )));
    }
    assert_eq!(backend.applied_patches().len(), 0);
}

#[test]
fn argo_sync_flux_reconcile_and_rollout_promote_and_abort_still_pass_on_production() {
    // A11 keeps these under A4: a dry run, then the typed name on a protected context.
    let (api, backend) = demo_on_production();
    let staging = ctx("staging-eu");
    let sync =
        wait_ticket(api.prepare_argo_sync(&staging, "argocd", "checkout", SyncOptions::default()))
            .unwrap();
    assert!(sync.plan.needs_typed_name());
    let outcome = wait_ticket(api.confirm_delivery(sync, typed("checkout")));
    assert!(matches!(outcome, ActionOutcome::Done { .. }), "{outcome:?}");
    let reconcile = wait_ticket(api.prepare_flux_reconcile(
        &staging,
        FluxResourceKind::Kustomization,
        "flux-system",
        "apps",
    ))
    .unwrap();
    assert!(reconcile.plan.needs_typed_name());
    for action in [RolloutAction::Promote, RolloutAction::Abort] {
        let plan =
            wait_ticket(api.prepare_rollout(&staging, "shop", "checkout-api", action)).unwrap();
        assert!(plan.plan.needs_typed_name());
    }
    assert_eq!(
        backend.applied_patches().len(),
        1,
        "only the confirmed sync"
    );
}

#[test]
fn a_secret_reveal_is_still_prepared_on_production() {
    let (api, spy) = super::test_support::api_with_secrets(&crate::RevealBehavior::Allow);
    api.set_protected(&ctx("prod-payments"), true).unwrap();
    let plan = wait_ticket(api.prepare_reveal(
        super::test_support::secret_ref("prod-payments"),
        "password".to_owned(),
    ))
    .unwrap();
    assert!(plan.needs_typed_name());
    assert_eq!(
        spy.reveals.load(Ordering::SeqCst),
        0,
        "nothing revealed yet"
    );
}

#[test]
fn production_turned_on_between_review_and_confirm_cancels_the_change() {
    // The live flag is read again at confirm: the plan was made off production.
    let (api, spy) = api_with(&ActionBehavior::Accept, vec![]);
    let store = Arc::new(SettingsStore::in_memory(Settings::default()));
    let api = api.with_settings(Arc::clone(&store));
    let plan = wait_ticket(api.prepare(Action::DeletePod, pod_ref("staging-eu"))).unwrap();
    store
        .update(|s| {
            s.protected.insert("staging-eu".to_owned());
        })
        .unwrap();
    let outcome = wait_ticket(api.confirm(plan, typed("api-1")));
    let ActionOutcome::Cancelled { reason } = outcome else {
        panic!("expected Cancelled, got {outcome:?}");
    };
    assert!(reason.contains("A11"), "{reason}");
    assert_eq!(spy.executes.load(Ordering::SeqCst), 0);
}

#[test]
fn an_edit_reviewed_off_production_is_not_applied_once_production_is_on() {
    let (api, spy) = api_over_fixture(FixtureBackend::demo());
    let edited = crate::fixture_backend::payments_gateway_yaml_for_tests("884213", 3, "6.4.2");
    let plan = wait_ticket(api.prepare_apply(gateway_ref(), edited)).unwrap();
    api.set_protected(&ctx("staging-eu"), true).unwrap();
    let outcome = wait_ticket(api.apply(plan, typed("payments-gateway")));
    match outcome {
        ApplyOutcome::Cancelled { reason } => assert!(reason.contains("A11"), "{reason}"),
        other @ (ApplyOutcome::Done { .. }
        | ApplyOutcome::Conflict(_)
        | ApplyOutcome::Failed(_)) => {
            panic!("expected Cancelled, got {other:?}")
        }
    }
    assert_eq!(spy.wave5.replaces.load(Ordering::SeqCst), 0);
}

#[test]
fn a_patch_reviewed_off_production_is_not_sent_once_production_is_on() {
    let backend = Arc::new(FixtureBackend::demo_dropping_after(Duration::from_hours(1)));
    let api = api_over(backend.clone());
    let staging = ctx("staging-eu");
    let plan =
        wait_ticket(api.prepare_rollout(&staging, "shop", "checkout-api", RolloutAction::Pause))
            .unwrap();
    api.set_protected(&staging, true).unwrap();
    let outcome = wait_ticket(api.confirm_delivery(plan, typed("checkout-api")));
    let ActionOutcome::Cancelled { reason } = outcome else {
        panic!("expected Cancelled, got {outcome:?}");
    };
    assert!(reason.contains("A11"), "{reason}");
    assert_eq!(backend.applied_patches().len(), 0);
}

#[test]
fn the_gate_tells_the_screens_what_to_offer() {
    let (api, _) = api_with(&ActionBehavior::Accept, vec![]);
    let prod = ctx("prod-payments");
    api.set_protected(&prod, true).unwrap();
    assert!(api.is_production(&prod));
    assert_eq!(
        api.production_gate(&prod, ChangeKind::ArgoSync),
        ProductionVerdict::Allowed
    );
    assert_eq!(
        api.production_gate(&prod, ChangeKind::Scale),
        ProductionVerdict::PullRequest
    );
    assert!(matches!(
        api.production_gate(&prod, ChangeKind::DeletePod),
        ProductionVerdict::Unsupported { reason } if reason.contains("A11")
    ));
    assert_eq!(
        api.production_gate(&ctx("staging-eu"), ChangeKind::DeletePod),
        ProductionVerdict::Allowed
    );
}

/// Collects the audit records an `Api` writes, so a test can read them.
#[derive(Default)]
struct AuditSpy(std::sync::Mutex<Vec<kubecortex_capability::audit::AuditRecord>>);

impl kubecortex_capability::audit::AuditSink for AuditSpy {
    fn record(&self, rec: kubecortex_capability::audit::AuditRecord) {
        self.0.lock().unwrap().push(rec);
    }
}

#[test]
fn turning_production_off_needs_the_exact_name_and_is_recorded() {
    // provenance: derived from rule A11 ("turning the production flag off needs the context name
    // typed and is recorded in Audit"): a wrong name records nothing; the exact name appends one
    // record naming the context, the action and who did it. Restored in Wave 31 against the
    // capability audit log after the twin's activity list it was first checked on was removed.
    let (api, _) = api_with(&ActionBehavior::Accept, vec![]);
    let spy = Arc::new(AuditSpy::default());
    let api = api.with_audit(spy.clone());
    let mut settings = Settings::default();
    settings.protected.insert("prod-payments".to_owned());
    let store = Arc::new(SettingsStore::in_memory(settings));
    let api = api.with_settings(Arc::clone(&store));
    let prod = ctx("prod-payments");
    api.set_protected(&prod, true).unwrap();
    for wrong in ["", "prod", "Prod-Payments", "prod-payments "] {
        assert_eq!(
            api.turn_off_production(&prod, wrong),
            Err(ProductionFlagError::NameMismatch {
                context: prod.clone()
            })
        );
        assert!(api.is_production(&prod), "a wrong name changes nothing");
    }
    assert!(
        spy.0.lock().unwrap().is_empty(),
        "a refusal records nothing"
    );
    api.turn_off_production(&prod, "prod-payments").unwrap();
    assert!(
        !api.is_production(&prod),
        "both the mark and Settings cleared"
    );
    assert!(!store.is_protected("prod-payments"));
    {
        let records = spy.0.lock().unwrap();
        assert_eq!(records.len(), 1, "{records:?}");
        let rec = &records[0];
        assert_eq!(rec.tool, "production flag turned off");
        assert_eq!(rec.cluster.as_deref(), Some("prod-payments"));
        assert_eq!(rec.args["by"], "user, typed context name");
        assert_eq!(rec.outcome, kubecortex_capability::audit::OUTCOME_OK);
        assert_eq!(rec.source, kubecortex_capability::audit::Source::Ui);
    }
    assert_eq!(
        api.turn_off_production(&prod, "prod-payments"),
        Err(ProductionFlagError::NotProduction { context: prod })
    );
}

fn linked(context: &ContextId, url: &str, order: u32, rule: PathRule) -> LinkedRepo {
    LinkedRepo {
        context: context.clone(),
        url: url.to_owned(),
        branch: "main".to_owned(),
        local_clone: None,
        rules: vec![rule],
        order,
    }
}

fn rule(kind: &str, name: Option<&str>, path: &str) -> PathRule {
    PathRule {
        kind: Some(kind.to_owned()),
        namespace: None,
        name: name.map(str::to_owned),
        path: path.to_owned(),
    }
}

#[test]
fn a_scale_on_production_is_drafted_against_the_argo_application_that_owns_it() {
    // The demo's shop/checkout-api carries Argo CD's tracking-id annotation for `checkout`.
    let (api, backend) = demo_on_production();
    let target = object(
        "staging-eu",
        ResourceKind::Deployment,
        Some("shop"),
        "checkout-api",
    );
    let change = McpChange::Cluster {
        action: Action::ScaleDeployment { replicas: 4 },
        target,
    };
    let draft = wait_ticket(api.draft_pull_request(change.clone(), "more traffic".to_owned()));
    let ProductionDraft::PullRequest { draft, source } = draft else {
        panic!("expected a draft, got {draft:?}");
    };
    assert_eq!(draft.change, change);
    assert!(matches!(
        source,
        GitSource::Delivery(DeliverySource::ArgoApplication { ref name, .. }) if name == "checkout"
    ));
    assert_eq!(
        backend.applied_patches().len(),
        0,
        "a draft changes nothing"
    );
}

#[test]
fn a_change_a11_refuses_outright_is_not_drafted() {
    let (api, _) = demo_on_production();
    let change = McpChange::Cluster {
        action: Action::DeletePod,
        target: object(
            "staging-eu",
            ResourceKind::Pod,
            Some("shop"),
            "checkout-api-1",
        ),
    };
    let draft = wait_ticket(api.draft_pull_request(change, String::new()));
    assert!(
        matches!(&draft, ProductionDraft::Unsupported { reason } if reason.contains("A11")),
        "{draft:?}"
    );
}

#[test]
fn with_no_owner_the_linked_repositories_are_the_source_and_several_are_a_pick() {
    let (api, _) = demo_on_production();
    let staging = ctx("staging-eu");
    let gateway = object(
        "staging-eu",
        ResourceKind::Deployment,
        Some("payments"),
        "payments-gateway",
    );
    let nothing = wait_ticket(api.git_source(&gateway));
    assert!(
        matches!(&nothing, QueryResult::Value(s) if matches!(s.value, GitSource::NoSource { .. })),
        "{nothing:?}"
    );
    let draft = wait_ticket(api.draft_pull_request(
        McpChange::Cluster {
            action: Action::ScaleDeployment { replicas: 4 },
            target: gateway.clone(),
        },
        String::new(),
    ));
    assert!(
        matches!(&draft, ProductionDraft::Unsupported { .. }),
        "no source means no draft and no apply fallback: {draft:?}"
    );

    let first = linked(
        &staging,
        "https://git.example.com/platform/cluster-config.git",
        1,
        rule(
            "Deployment",
            Some("payments-gateway"),
            "apps/payments/gateway.yaml",
        ),
    );
    api.link_repo(first.clone()).unwrap();
    let one = wait_ticket(api.git_source(&gateway));
    let QueryResult::Value(one) = one else {
        panic!("{one:?}");
    };
    assert_eq!(
        one.value,
        GitSource::Linked {
            repo: first.clone(),
            path: "apps/payments/gateway.yaml".to_owned(),
            unchecked: None,
        }
    );

    let second = linked(
        &staging,
        "git@git.example.com:platform/legacy-manifests.git",
        0,
        rule("Deployment", None, "deployments.yaml"),
    );
    api.link_repo(second.clone()).unwrap();
    let QueryResult::Value(two) = wait_ticket(api.git_source(&gateway)) else {
        panic!("expected a value");
    };
    let GitSource::Pick { candidates } = two.value else {
        panic!("expected a pick list, got {:?}", two.value);
    };
    let urls: Vec<String> = candidates
        .iter()
        .map(|c| match c {
            crate::SourceCandidate::Linked { repo, .. } => repo.url.clone(),
            crate::SourceCandidate::Delivery(d) => panic!("no owner here: {d:?}"),
        })
        .collect();
    assert_eq!(urls, [second.url.clone(), first.url.clone()], "by order");
    assert_eq!(api.linked_repos(&staging), [second.clone(), first]);
    assert!(api.unlink_repo(&staging, &second.url));
    assert!(!api.unlink_repo(&staging, &second.url));
}

#[test]
fn a_repository_address_with_a_credential_is_not_linked() {
    let (api, _) = demo_on_production();
    let staging = ctx("staging-eu");
    let bad = linked(
        &staging,
        "https://deploy-bot:FICTIONAL-not-a-token@git.example.com/platform/cluster-config.git",
        0,
        rule("Deployment", None, "apps.yaml"),
    );
    assert_eq!(
        api.link_repo(bad),
        Err(LinkedRepoError::UrlHasCredentials { what: "a password" })
    );
    assert_eq!(api.linked_repos(&staging), Vec::<LinkedRepo>::new());
}

#[test]
fn set_protected_false_does_not_clear_production_without_the_typed_name() {
    // provenance: derived from rule A11 ("Turning the production flag off needs the context name
    // typed and is recorded in Audit"): `set_protected(.., false)` is not that path, so the flag,
    // from the in-app mark or from Settings, stays on and nothing is recorded.
    let (api, _) = api_with(&ActionBehavior::Accept, vec![]);
    let mut settings = Settings::default();
    settings.protected.insert("prod-payments".to_owned());
    let store = Arc::new(SettingsStore::in_memory(settings));
    let spy = Arc::new(AuditSpy::default());
    let api = api
        .with_settings(Arc::clone(&store))
        .with_audit(spy.clone());
    let marked = ctx("staging-eu");
    let listed = ctx("prod-payments");
    api.set_protected(&marked, true).unwrap();
    for context in [&marked, &listed] {
        assert_eq!(
            api.set_protected(context, false),
            Err(ProductionFlagError::NeedsTypedName {
                context: context.clone()
            })
        );
        assert!(api.is_production(context), "{context} stays production");
    }
    assert!(store.is_protected("prod-payments"));
    assert!(spy.0.lock().unwrap().is_empty(), "nothing was recorded");
    // Clearing a flag that is not on is not a change, so it is not refused.
    assert_eq!(api.set_protected(&ctx("dev-local"), false), Ok(()));
    // The typed-name path still turns it off.
    api.turn_off_production(&marked, "staging-eu").unwrap();
    assert!(!api.is_production(&marked));
    assert_eq!(
        spy.0.lock().unwrap().len(),
        1,
        "the typed-name path records"
    );
}

#[test]
fn a_settings_update_cannot_drop_a_production_context_but_can_add_one() {
    // provenance: derived from rule A11 (as above): the Settings store's update path is not the
    // typed-name path, so a change that removes a name from `clusters.protected` is refused
    // whole; adding a name needs no name typed.
    let (api, _) = api_with(&ActionBehavior::Accept, vec![]);
    let mut settings = Settings::default();
    settings.protected.insert("prod-payments".to_owned());
    let store = Arc::new(SettingsStore::in_memory(settings));
    let api = api.with_settings(Arc::clone(&store));
    let prod = ctx("prod-payments");
    let cleared = store.update(|s| {
        s.protected.clear();
        s.theme = kubecortex_core::Theme::Dark;
    });
    assert_eq!(
        cleared,
        Err(crate::SettingsError::ProductionNeedsTypedName {
            context: "prod-payments".to_owned()
        })
    );
    let removed = store.update(|s| {
        s.protected.remove("prod-payments");
    });
    assert!(removed.is_err(), "{removed:?}");
    assert!(store.is_protected("prod-payments"));
    assert!(api.is_production(&prod));
    assert_eq!(
        store.settings().theme,
        kubecortex_core::Theme::Light,
        "a refused change is refused whole"
    );
    store
        .update(|s| {
            s.protected.insert("staging-eu".to_owned());
        })
        .unwrap();
    assert!(api.is_production(&ctx("staging-eu")));
    api.turn_off_production(&prod, "prod-payments").unwrap();
    assert!(!store.is_protected("prod-payments"));
    assert!(store.is_protected("staging-eu"));
}
