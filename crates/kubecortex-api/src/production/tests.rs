//! Rule A11 without an `Api`: the classification table, the verdicts and the source lookup.
//! Every expected value is derived from rule A11 (`docs/engineering-rules.md`, owner decision
//! 2026-11-30), `docs/plans/decisions.md` row A11 or the mock's "Production is PR-only (A11)"
//! notes (`design/mock/NOTES.md`). All names are fictional.

use super::*;
use kubecortex_core::{ArgoTracking, ObjectMarks, ObjectRef, ResourceKind, TrackingKnowledge};
use std::collections::BTreeMap;

fn ctx(name: &str) -> ContextId {
    ContextId(name.to_owned())
}

/// Every kind, so a test can walk the whole table.
const ALL: [ChangeKind; 43] = [
    ChangeKind::Read,
    ChangeKind::Logs,
    ChangeKind::PortForward,
    ChangeKind::SecretReveal,
    ChangeKind::HelmValuesReveal,
    ChangeKind::ArgoSync,
    ChangeKind::ArgoRefresh,
    ChangeKind::ArgoTerminate,
    ChangeKind::ArgoAutoSync,
    ChangeKind::ArgoRollback,
    ChangeKind::FluxReconcile,
    ChangeKind::FluxSuspend,
    ChangeKind::FluxResume,
    ChangeKind::RolloutPromote,
    ChangeKind::RolloutPromoteFull,
    ChangeKind::RolloutAbort,
    ChangeKind::RolloutPause,
    ChangeKind::RolloutResume,
    ChangeKind::RolloutRetry,
    ChangeKind::DeletePod,
    ChangeKind::Evict,
    ChangeKind::Scale,
    ChangeKind::Restart,
    ChangeKind::Cordon,
    ChangeKind::Uncordon,
    ChangeKind::Drain,
    ChangeKind::PodExec,
    ChangeKind::NodeShell,
    ChangeKind::AiCliHandoff,
    ChangeKind::LocalTerminal,
    ChangeKind::Apply,
    ChangeKind::MergePatch,
    ChangeKind::StatusPatch,
    ChangeKind::PinReplicas,
    ChangeKind::ScaledObjectPause,
    ChangeKind::KarpenterProtect,
    ChangeKind::HelmRollback,
    ChangeKind::HelmUninstall,
    ChangeKind::ExternalSecretCreate,
    ChangeKind::ExternalSecretForceSync,
    ChangeKind::ObjectDelete,
    ChangeKind::ScaleStatefulSet,
    ChangeKind::FileCopy,
    ChangeKind::DebugContainer,
];

#[test]
fn only_the_kinds_a11_names_pass_on_production() {
    // derived: A11 "Allowed through A4: reads (logs, port forward, Secret reveal) and actions
    // that only apply what Git already holds or step a release Git defines (Argo CD sync, Flux
    // reconcile, Rollout promote and abort)". A Helm values reveal is a reveal (a read). The
    // list is closed: anything else is refused.
    let allowed: Vec<ChangeKind> = ALL
        .into_iter()
        .filter(|k| k.class() == ProductionClass::Allowed)
        .collect();
    assert_eq!(
        allowed,
        vec![
            ChangeKind::Read,
            ChangeKind::Logs,
            ChangeKind::PortForward,
            ChangeKind::SecretReveal,
            ChangeKind::HelmValuesReveal,
            ChangeKind::ArgoSync,
            ChangeKind::FluxReconcile,
            ChangeKind::RolloutPromote,
            ChangeKind::RolloutAbort,
        ]
    );
}

#[test]
fn the_not_offered_list_holds_every_kind_a11_and_the_mock_name() {
    // derived: A11 "Not offered: restart, cordon, drain, evict, pod and node shell, and the AI
    // CLI handoff"; the mock's prod-08/prod-09 (delete hidden, uncordon not offered) and its
    // notes (roll back disabled, karp-protect blocked, delete blocked with a toast).
    for kind in [
        ChangeKind::Restart,
        ChangeKind::Cordon,
        ChangeKind::Uncordon,
        ChangeKind::Drain,
        ChangeKind::PodExec,
        ChangeKind::NodeShell,
        ChangeKind::AiCliHandoff,
        ChangeKind::LocalTerminal,
        ChangeKind::DeletePod,
        // derived: A11 lists "restart, cordon, drain, evict" as not offered (design/mock
        // `PROD_BLOCK.evict`).
        ChangeKind::Evict,
        ChangeKind::HelmRollback,
        ChangeKind::HelmUninstall,
        ChangeKind::KarpenterProtect,
        // derived: A11's "pod and node shell" covers any command in a pod; the approved Wave 24
        // mock offers no delete on production.
        ChangeKind::ObjectDelete,
        ChangeKind::FileCopy,
        ChangeKind::DebugContainer,
    ] {
        assert_eq!(kind.class(), ProductionClass::NotOffered, "{kind:?}");
    }
}

#[test]
fn the_wave_29_argo_requests_are_not_applied_on_production() {
    // derived: A11's allowed list is closed and names "Argo CD sync" only. Terminate and
    // rollback neither apply what Git holds nor step a release Git defines (a rollback syncs an
    // older revision than Git's target), so they are not offered. The auto-sync policy is part of
    // the Application's spec, which lives in Git: a pull request, not drafted yet.
    assert_eq!(
        ChangeKind::ArgoTerminate.class(),
        ProductionClass::NotOffered
    );
    assert_eq!(
        ChangeKind::ArgoRollback.class(),
        ProductionClass::NotOffered
    );
    assert_eq!(
        ChangeKind::ArgoAutoSync.class(),
        ProductionClass::PullRequestNotDrafted
    );
}

#[test]
fn scale_and_an_edited_yaml_are_pull_request_drafts() {
    // derived: the mock's prod-01 ("Scale opens the PR draft dialog") and A11 ("every write
    // ... ends in a pull request draft"); an edited YAML is a manifest change.
    assert_eq!(ChangeKind::Scale.class(), ProductionClass::PullRequest);
    assert_eq!(ChangeKind::Apply.class(), ProductionClass::PullRequest);
    assert_eq!(
        verdict(true, &ctx("prod-payments"), ChangeKind::Scale),
        ProductionVerdict::PullRequest
    );
}

#[test]
fn every_kind_is_allowed_off_production_and_every_refusal_names_a11() {
    // derived: A11 is about production contexts only (mock notes: non-production stays direct);
    // a refusal is `Unsupported { reason }` naming A11.
    for kind in ALL {
        assert_eq!(
            verdict(false, &ctx("staging-eu"), kind),
            ProductionVerdict::Allowed
        );
        assert_eq!(refusal(false, &ctx("staging-eu"), kind), None);
        match (kind.class(), refusal(true, &ctx("prod-payments"), kind)) {
            (ProductionClass::Allowed, None) => {}
            (ProductionClass::Allowed, Some(r)) => panic!("{kind:?} refused: {r}"),
            (
                ProductionClass::PullRequest
                | ProductionClass::PullRequestNotDrafted
                | ProductionClass::NotOffered,
                Some(r),
            ) => assert!(r.contains("A11") && r.contains("prod-payments"), "{r}"),
            (
                ProductionClass::PullRequest
                | ProductionClass::PullRequestNotDrafted
                | ProductionClass::NotOffered,
                None,
            ) => panic!("{kind:?} passed on production"),
        }
    }
}

fn deployment() -> ObjectRef {
    ObjectRef {
        context: ctx("prod-payments"),
        namespace: Some("payments".to_owned()),
        kind: ResourceKind::Deployment,
        name: "payments-gateway".to_owned(),
    }
}

fn marks(labels: &[(&str, &str)], annotations: &[(&str, &str)]) -> ObjectMarks {
    let map = |pairs: &[(&str, &str)]| -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    };
    ObjectMarks {
        labels: map(labels),
        annotations: map(annotations),
    }
}

fn rule(kind: Option<&str>, name: Option<&str>, path: &str) -> PathRule {
    PathRule {
        kind: kind.map(str::to_owned),
        namespace: None,
        name: name.map(str::to_owned),
        path: path.to_owned(),
    }
}

fn repo(url: &str, order: u32, rules: Vec<PathRule>) -> LinkedRepo {
    LinkedRepo {
        context: ctx("prod-payments"),
        url: url.to_owned(),
        branch: "main".to_owned(),
        local_clone: None,
        rules,
        order,
    }
}

const TRACKING_ID: &str = "argocd.argoproj.io/tracking-id";
const FLUX_KS: &str = "kustomize.toolkit.fluxcd.io/name";
const ARGO_VALUE: &str = "payments-prod:apps/Deployment:payments/payments-gateway";
const UNKNOWN: TrackingKnowledge = TrackingKnowledge::Unknown {
    reason: String::new(),
};

#[test]
fn an_argo_owner_comes_first_even_when_a_linked_repository_matches() {
    // derived: A11 lookup order ("the Argo CD or Flux source that owns it, else a repository the
    // user linked"); the tracking-id annotation form is `<app>:<group>/<kind>:<ns>/<name>`
    // (argo-cd.readthedocs.io/en/stable/user-guide/resource_tracking/, read 2026-11-30).
    let repos = [repo(
        "https://git.example.com/platform/cluster-config",
        0,
        vec![rule(Some("Deployment"), None, "clusters/prod/gateway.yaml")],
    )];
    let got = find_source(
        &deployment(),
        &marks(&[], &[(TRACKING_ID, ARGO_VALUE)]),
        &UNKNOWN,
        &repos,
    );
    assert_eq!(
        got,
        GitSource::Delivery(DeliverySource::ArgoApplication {
            name: "payments-prod".to_owned(),
            found_by: format!("{TRACKING_ID}={ARGO_VALUE}"),
        })
    );
}

#[test]
fn a_flux_kustomization_owns_through_its_label() {
    // derived: the Flux label `kustomize.toolkit.fluxcd.io/name` (fluxcd.io docs, Kustomization
    // "garbage collection" labels, read 2026-11-30) names the Kustomization.
    let got = find_source(
        &deployment(),
        &marks(&[(FLUX_KS, "payments")], &[]),
        &UNKNOWN,
        &[],
    );
    assert_eq!(
        got,
        GitSource::Delivery(DeliverySource::Flux {
            kind: kubecortex_core::FluxKind::Kustomization,
            name: "payments".to_owned(),
            found_by: format!("{FLUX_KS}=payments"),
        })
    );
}

#[test]
fn two_owners_are_a_pick_list_and_never_a_choice() {
    // derived: A11 "several matches mean the user picks, never a guess": an object marked by
    // both Argo CD and Flux lists both, annotations first, then labels.
    let got = find_source(
        &deployment(),
        &marks(&[(FLUX_KS, "payments")], &[(TRACKING_ID, ARGO_VALUE)]),
        &UNKNOWN,
        &[],
    );
    let GitSource::Pick { candidates } = got else {
        panic!("a pick list: {got:?}");
    };
    assert_eq!(candidates.len(), 2);
    assert!(matches!(
        &candidates[0],
        SourceCandidate::Delivery(DeliverySource::ArgoApplication { .. })
    ));
    assert!(matches!(
        &candidates[1],
        SourceCandidate::Delivery(DeliverySource::Flux { .. })
    ));
}

#[test]
fn the_instance_label_owns_only_under_label_tracking() {
    // derived: Argo CD resource tracking docs (read 2026-11-30): the instance label means
    // ownership only with `label` tracking; with the method unknown it is not used (rule A1)
    // and the lookup says so instead of claiming no source.
    let labels = marks(&[("app.kubernetes.io/instance", "payments-prod")], &[]);
    let by_label = find_source(
        &deployment(),
        &labels,
        &TrackingKnowledge::Known(ArgoTracking::label_default()),
        &[],
    );
    assert!(matches!(
        by_label,
        GitSource::Delivery(DeliverySource::ArgoApplication { ref name, .. }) if name == "payments-prod"
    ));
    let unknown = TrackingKnowledge::Unknown {
        reason: "argocd-cm is not readable".to_owned(),
    };
    let got = find_source(&deployment(), &labels, &unknown, &[]);
    let GitSource::NoSource {
        unchecked: Some(why),
    } = got
    else {
        panic!("no source, unchecked: {got:?}");
    };
    assert!(why.contains("argocd-cm is not readable"), "{why}");
}

#[test]
fn a_linked_repository_is_used_when_nothing_owns_the_object() {
    // derived: A11 "else a repository the user linked to the context, matched by kind,
    // namespace and name" and the mock's prod-02 (cluster-config, matched kind and name).
    let clusters = repo(
        "https://git.example.com/platform/cluster-config",
        0,
        vec![
            rule(Some("Service"), None, "clusters/prod/service.yaml"),
            rule(
                Some("Deployment"),
                Some("payments-gateway"),
                "clusters/prod/gateway.yaml",
            ),
        ],
    );
    let other_context = LinkedRepo {
        context: ctx("staging-eu"),
        ..repo(
            "https://git.example.com/platform/staging",
            0,
            vec![rule(None, None, "all.yaml")],
        )
    };
    let got = find_source(
        &deployment(),
        &marks(&[], &[]),
        &UNKNOWN,
        &[other_context, clusters.clone()],
    );
    assert_eq!(
        got,
        GitSource::Linked {
            repo: clusters,
            path: "clusters/prod/gateway.yaml".to_owned(),
            unchecked: None,
        }
    );
}

#[test]
fn several_linked_matches_are_a_pick_in_repository_then_rule_order() {
    // derived: the mock's prod-03 (a Deployment in `clusters/` and a Kustomize patch in
    // `overlays/`: both listed, no default) and its "order matters" for linked repositories.
    let second = repo(
        "https://git.example.com/platform/payments-deploy",
        2,
        vec![rule(Some("Deployment"), None, "deploy/gateway.yaml")],
    );
    let first = repo(
        "https://git.example.com/platform/cluster-config",
        1,
        vec![
            rule(Some("Deployment"), None, "clusters/prod/gateway.yaml"),
            rule(None, Some("payments-gateway"), "overlays/prod/patch.yaml"),
        ],
    );
    let got = find_source(&deployment(), &marks(&[], &[]), &UNKNOWN, &[second, first]);
    let GitSource::Pick { candidates } = got else {
        panic!("a pick list: {got:?}");
    };
    let paths: Vec<&str> = candidates
        .iter()
        .map(|c| match c {
            SourceCandidate::Linked { path, .. } => path.as_str(),
            SourceCandidate::Delivery(d) => panic!("no delivery owner here: {d:?}"),
        })
        .collect();
    assert_eq!(
        paths,
        vec![
            "clusters/prod/gateway.yaml",
            "overlays/prod/patch.yaml",
            "deploy/gateway.yaml"
        ]
    );
}

#[test]
fn nothing_owning_or_matching_is_no_source() {
    // derived: A11 "or `Unsupported { reason }` when no source is known"; the mock's prod-04.
    let repos = [repo(
        "https://git.example.com/platform/cluster-config",
        0,
        vec![rule(Some("Service"), None, "svc.yaml")],
    )];
    assert_eq!(
        find_source(&deployment(), &marks(&[], &[]), &UNKNOWN, &repos),
        GitSource::NoSource { unchecked: None }
    );
}

#[test]
fn a_linked_repository_is_checked_before_it_is_stored() {
    // derived: rule D7 (no credential in settings) and the linked-repository form of the mock
    // (address, branch, path rules); a path outside the repository is never accepted.
    let store = LinkedRepos::default();
    let ok = repo(
        "git@git.example.com:platform/cluster-config.git",
        0,
        vec![rule(None, None, "clusters/prod/app.yaml")],
    );
    assert_eq!(store.link(ok.clone()), Ok(()));
    let bad = |url: &str, path: &str| {
        store.link(LinkedRepo {
            url: url.to_owned(),
            ..repo(url, 0, vec![rule(None, None, path)])
        })
    };
    assert!(matches!(
        bad("https://user:secret@git.example.com/x", "a.yaml"),
        Err(LinkedRepoError::UrlHasCredentials { .. })
    ));
    assert!(matches!(
        bad("https://token@git.example.com/x", "a.yaml"),
        Err(LinkedRepoError::UrlHasCredentials { .. })
    ));
    assert!(matches!(
        bad("https://git.example.com/x", "../a.yaml"),
        Err(LinkedRepoError::BadPath { .. })
    ));
    assert!(matches!(
        bad("https://git.example.com/x", "/etc/a.yaml"),
        Err(LinkedRepoError::BadPath { .. })
    ));
    assert_eq!(
        store.link(repo("https://git.example.com/x", 0, Vec::new())),
        Err(LinkedRepoError::NoRules)
    );
    assert_eq!(store.of(&ctx("prod-payments")), vec![ok.clone()]);
    assert!(store.unlink(&ctx("prod-payments"), &ok.url));
    assert_eq!(store.of(&ctx("prod-payments")), Vec::<LinkedRepo>::new());
}
