//! Wave 40, area 2: the Permissions screen through the whole app over the demo fixtures.
//!
//! provenance: derived. The expected texts are worked out by hand from the fictional demo RBAC
//! objects (`fixture_backend/rbac.rs`, after the mock's `W40_SUBJ`, `W40_BIND`, `W40_ROLE`) and
//! from the RBAC reference, RBAC good practices and User impersonation pages (read 2026-12-12; the
//! rules are restated in `kubecortex_core::rbac`):
//! - deploy-bot: `ClusterRoleBinding` `deploy-bot-admin` to cluster-admin (`*`/`*`/`*`), `RoleBinding`
//!   `deploy-bot-ingress` to the aggregated `ClusterRole` `edit` (namespace ingress) and `RoleBinding`
//!   `deploy-bot-leases` to Role `leader-election`: 3 bindings, all six flags, each through a
//!   wildcard except pods/exec, which `edit` also grants in ingress; the cluster-wide grant makes
//!   its text say "every namespace" only.
//! - group payments-oncall: `RoleBinding` `payments-readers` to `view`, aggregated from the three
//!   `ClusterRoles` labelled aggregate-to-view=true (system:aggregate-to-view, ledger-crds-view,
//!   metrics-view).
//! - My permissions: dev@example.com in payments-oncall (the identity the fixture's
//!   `SelfSubjectReview` returns).
//!
//! Names are fictional (rule E7); no network, no cluster.

use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::tests_w26::{H, running};
use super::*;
use egui_kittest::kittest::{NodeT as _, Queryable};
use kubecortex_api::{FixtureBackend, SettingsStore};
use kubecortex_core::{
    ContextId, QueryError, QueryErrorKind, QueryResult, RbacKind, ResultScope, Settings, Snapshot,
    Subject, SubjectKind, Target,
};

fn open_over(backend: FixtureBackend, clock: Arc<dyn Clock>, screen: &str) -> H {
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(Settings::default()))),
        ..Services::default()
    };
    let app = App::with_services(Arc::new(backend), clock, Arc::new(|| {}), services)
        .with_zone(ClockZone::Utc);
    let mut h = harness_over(app, egui::vec2(1600.0, 1000.0));
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num2);
    wait_until(&mut h, "the namespaces answer", |h| {
        has_label(h, "Live, watching")
    });
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    h.get_by_role(egui::accesskit::Role::TextInput)
        .type_text(screen);
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    h
}

fn open(backend: FixtureBackend) -> H {
    open_over(backend, Arc::new(TestClock::default()), "Permissions")
}

fn any(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

fn exact(h: &H, text: &str) -> bool {
    h.query_all_by_label(text).next().is_some()
}

fn sa(ns: &str, name: &str) -> Subject {
    Subject {
        kind: SubjectKind::ServiceAccount,
        name: name.to_owned(),
        namespace: Some(ns.to_owned()),
    }
}

fn group(name: &str) -> Subject {
    Subject {
        kind: SubjectKind::Group,
        name: name.to_owned(),
        namespace: None,
    }
}

fn click_settled(h: &mut H, label: &str) {
    let last = std::cell::Cell::new(None);
    wait_until(h, label, |h| {
        let at = h
            .query_all_by_label(label)
            .next()
            .and_then(|n| n.accesskit_node().raw_bounds());
        let settled = at.is_some() && at == last.get();
        last.set(at);
        settled
    });
    h.get_all_by_label(label)
        .next()
        .unwrap_or_else(|| panic!("nothing labelled {label}"))
        .click();
    h.run_steps(3);
}

fn forbidden() -> QueryResult<kubecortex_core::RbacObjects> {
    QueryResult::Error(QueryError {
        kind: QueryErrorKind::Forbidden,
        target: Target {
            context: ContextId("staging-eu".to_owned()),
            namespace: None,
            kind: "rolebindings and clusterrolebindings".to_owned(),
            name: None,
        },
        message: "rolebindings is forbidden".to_owned(),
    })
}

#[test]
fn deploy_bot_shows_three_bindings_six_flags_and_every_namespace_once() {
    let mut h = open(FixtureBackend::demo());
    running(&mut h)
        .screens
        .show_permissions_for(sa("kube-system", "deploy-bot"));
    wait_until(&mut h, "the bindings", |h| any(h, "deploy-bot-leases"));
    for name in [
        "deploy-bot-admin",
        "deploy-bot-ingress",
        "deploy-bot-leases",
    ] {
        assert!(exact(&h, name), "{name}");
    }
    assert!(exact(&h, "6 found"));
    assert!(exact(&h, "Aggregated"));
    for title in [
        "Wildcard",
        "Reads Secrets cluster-wide via wildcard",
        "escalate or bind via wildcard",
        "impersonate via wildcard",
        "nodes/proxy via wildcard",
    ] {
        assert!(exact(&h, title), "{title}");
    }
    // pods/exec is also granted by `edit` in ingress, and not only through a wildcard.
    assert!(exact(&h, "pods/exec"));
    assert!(exact(
        &h,
        "Can run commands inside pods in every namespace. That reaches whatever the pod's \
         service account and mounted Secrets allow."
    ));
}

#[test]
fn a_binding_opens_its_pane_and_an_aggregated_role_names_what_it_takes_rules_from() {
    let mut h = open(FixtureBackend::demo());
    running(&mut h)
        .screens
        .show_permissions_for(group("payments-oncall"));
    wait_until(&mut h, "the binding", |h| exact(h, "payments-readers"));
    click_settled(&mut h, "payments-readers");
    wait_until(&mut h, "the binding pane", |h| any(h, "ClusterRole view"));
    // The role is named in the table and in the pane's link: the pane is the right-most.
    let link = h
        .get_all_by_label("ClusterRole view")
        .last()
        .map(|n| n.accesskit_node().raw_bounds());
    assert!(link.is_some());
    h.get_all_by_label("ClusterRole view")
        .last()
        .unwrap()
        .click();
    h.run_steps(3);
    wait_until(&mut h, "the aggregated pane", |h| {
        exact(h, "Aggregated from 3 ClusterRoles")
    });
    for name in [
        "ledger-crds-view",
        "metrics-view",
        "system:aggregate-to-view",
    ] {
        assert!(exact(&h, name), "{name}");
    }
    assert!(any(&h, "rbac.authorization.k8s.io/aggregate-to-view=true"));
}

#[test]
fn forbidden_bindings_say_no_access_not_nobody_and_point_at_my_permissions() {
    let backend = FixtureBackend::demo();
    backend.script_rbac(|s| s.objects = Some(forbidden()));
    let mut h = open(backend);
    wait_until(&mut h, "the line", |h| {
        has_label(
            h,
            "Bindings: no access, so who has access cannot be shown. This is not \"nobody\".",
        )
    });
    assert!(!any(&h, "Effective rules"));
    assert!(!any(&h, "None found"));
    click_settled(&mut h, "Details");
    wait_until(&mut h, "the rule", |h| any(h, "clusterrolebindings"));
    click_settled(&mut h, "My permissions");
    wait_until(&mut h, "my permissions", |h| {
        any(
            h,
            "as dev@example.com, groups payments-oncall, system:authenticated on",
        )
    });
}

#[test]
fn my_permissions_names_the_identity_the_namespace_and_says_complete() {
    let mut h = open(FixtureBackend::demo());
    click_settled(&mut h, "My permissions");
    wait_until(&mut h, "the review", |h| exact(h, "Complete"));
    assert!(any(
        &h,
        "as dev@example.com, groups payments-oncall, system:authenticated on"
    ));
    assert!(any(&h, "SelfSubjectRulesReview"));
    // The review has no source binding, so the table has no From column.
    assert!(!exact(&h, "From"));
    assert!(!exact(&h, "Incomplete"));
}

#[test]
fn an_incomplete_review_says_so_and_never_reads_a_missing_row_as_denied() {
    let backend = FixtureBackend::demo();
    backend.script_rbac(|s| s.review_incomplete = true);
    let mut h = open(backend);
    click_settled(&mut h, "My permissions");
    wait_until(&mut h, "the incomplete chip", |h| exact(h, "Incomplete"));
    assert!(any(&h, "A missing row does not mean denied."));
    assert!(exact(&h, "may be missing some"));
    click_settled(&mut h, "Details");
    wait_until(&mut h, "the error", |h| {
        any(
            h,
            "evaluationError: webhook authorizer \"authz.example.com\" does not support listing rules",
        )
    });
}

#[test]
fn an_unreadable_list_is_named_and_flags_are_not_claimed_from_roles_not_read() {
    // derived: A1. deploy-bot's roles cluster-admin and edit are ClusterRoles; with clusterroles
    // unread only Role leader-election is known (no broad access in it), so "None found" would be
    // a guess: the screen says the flags were not worked out.
    let mut objects = FixtureBackend::demo_rbac_objects();
    objects
        .roles
        .retain(|r| r.kind != kubecortex_core::RoleKind::ClusterRole);
    objects.unread = vec![RbacKind::ClusterRoles];
    let backend = FixtureBackend::demo();
    backend.script_rbac(|s| {
        s.objects = Some(QueryResult::Value(Snapshot {
            value: objects,
            freshness: kubecortex_core::Freshness::Snapshot {
                at: kubecortex_api::fixture_epoch(),
            },
            scope: ResultScope::Partial {
                missing: vec!["clusterroles: clusterroles is forbidden".to_owned()],
            },
        }));
    });
    let mut h = open(backend);
    running(&mut h)
        .screens
        .show_permissions_for(sa("kube-system", "deploy-bot"));
    wait_until(&mut h, "the partial line", |h| {
        has_label(
            h,
            "Not every list could be read (clusterroles), so what follows is partial.",
        )
    });
    assert!(any(&h, "Broad access was not worked out"));
    assert!(!exact(&h, "None found"));
    assert!(any(&h, "could not be read"));
    // derived: the mock's line (W40 perms, "can add more; edit is aggregated (see its pane).
    // Whether ...") with no aggregated role read: the sentence ends at "more", and the next
    // starts after a full stop, never after a semicolon.
    assert!(any(&h, "authorizer can add more. Whether the account"));
    assert!(!any(&h, "more; Whether"));
}

#[test]
fn reads_happen_once_per_open_and_f5_reads_again() {
    // derived: the task's rule: "Reads are once per open, not watched; F5 reads again". Opening
    // Who has access makes one read (the RBAC objects). Two minutes on the clock make none. F5
    // makes one more. Leaving and coming back is a new open.
    let backend = FixtureBackend::demo();
    let probe = backend.clone();
    let clock = Arc::new(TestClock::default());
    let mut h = open_over(backend, clock.clone(), "Permissions");
    wait_until(&mut h, "the bindings", |h| any(h, "Subject"));
    assert_eq!(probe.rbac_calls(), 1);
    clock.advance(120);
    h.run_steps(10);
    assert_eq!(probe.rbac_calls(), 1);
    h.key_press(egui::Key::F5);
    wait_until(&mut h, "the second read", |_| probe.rbac_calls() == 2);
    h.run_steps(10);
    assert_eq!(probe.rbac_calls(), 2);
    // My permissions asks twice (who am I, and the review of one namespace), once.
    click_settled(&mut h, "My permissions");
    wait_until(&mut h, "the review", |_| probe.rbac_calls() == 4);
    clock.advance(300);
    h.run_steps(10);
    assert_eq!(probe.rbac_calls(), 4);
}

#[test]
fn view_permissions_on_a_service_account_opens_it_in_who_has_access() {
    let mut h = open_over(
        FixtureBackend::demo(),
        Arc::new(TestClock::default()),
        "Service accounts",
    );
    click_settled(&mut h, "deploy-bot");
    click_settled(&mut h, "View permissions");
    wait_until(&mut h, "the bindings", |h| exact(h, "deploy-bot-admin"));
    // The subject is deploy-bot's (checkout-api's bindings are not here).
    assert!(exact(&h, "deploy-bot-leases"));
    assert!(!any(&h, "checkout-api-flags"));
}
