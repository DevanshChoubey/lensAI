//! Wave 17: the list filter on Scaling, KEDA scalers and Vertical recommendations, driven through
//! the whole app over a fixture context (rule E4: no network, no wall clock). Karpenter and Secret
//! sync are in `tests_w17_filter_ops.rs`.
//!
//! provenance for the whole module: derived from the approved mock (`design/mock/index.html` at
//! 99a0353: `SCREENS.scaling` with `wlF`, `SCREENS.keda`, `SCREENS.vpas`, `lfAny`, `lfField`,
//! `noMatch(noun, total, false)`, `w17None` and `sclGateScreen`; `design/mock/NOTES.md`, "List
//! filter on Scaling, KEDA, Karpenter and Secret sync" and "List filter on VPA"; shots
//! `design/mock-shots-w17/f01`-`f08` and `f16`-`f20`). The VPA fields were approved by the owner
//! on 2026-12-01 ("same pattern"). The rows are the fixture's `mock_scaling_inputs()` (`kubecortex-api`
//! `fixture_backend/scaling_data.rs`), fictional (rule E7), plus the objects each test adds; every
//! count below is hand-derived from those objects:
//!
//! - workloads: orders-worker (Deployment, checkout; `ScaledObject` orders-worker and HPA
//!   keda-hpa-orders-worker target it), search-indexer (Deployment, checkout; HPA search-indexer),
//!   fraud-score (`StatefulSet`, payments; VPA fraud-score), payments-gateway (Deployment, payments;
//!   no scaler): 4 rows. The scaling read takes no namespace scope, so the list always spans
//!   namespaces and the namespace is always matched (Wave 14 rule).
//! - KEDA: `ScaledObject` orders-worker in checkout (target Deployment orders-worker, triggers
//!   rabbitmq and cron) and `TriggerAuthentication` rabbitmq-credentials in checkout (parameter
//!   host from Secret orders-rabbitmq, key connection-string); the KEDA tests add a
//!   `ClusterTriggerAuthentication` prometheus-auth (parameter bearerToken from Secret
//!   prometheus-basic, key token-value): 3 rows.
//! - VPA: fraud-score in payments (target `StatefulSet` fraud-score, update mode Off, container
//!   scorer); the VPA tests add ledger-sync-api in ledger-sync (target Deployment
//!   ledger-sync-api, mode Off): 2 rows.

use super::tests::{TestClock, harness_over, has_label, wait_until};
use super::*;
use egui_kittest::{Harness, kittest::NodeT as _, kittest::Queryable};
use kubecortex_api::{FixtureBackend, ScalingScenario, Scenario, Step, mock_scaling_inputs};
use kubecortex_core::{
    AuthKind, AuthSource, ContextInfo, NamespacePhase, NamespaceRow, ResultScope, ScalingInputs,
    ToolRead,
};

pub(super) type H = Harness<'static, App>;

const WIDE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// Whether any label contains `text`.
pub(super) fn shown(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

/// Whether a widget is labelled exactly `text` (a row's name cell; a pill or an attention line
/// carries more words).
pub(super) fn row(h: &H, text: &str) -> bool {
    h.query_all_by_label(text).next().is_some()
}

/// Opens `screen` through the Go to palette.
pub(super) fn go(h: &mut H, screen: &str) {
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::K);
    h.run_steps(3);
    h.get_all_by_role(egui::accesskit::Role::TextInput)
        .find(|n| n.accesskit_node().is_focused())
        .expect("the palette's field")
        .type_text(screen);
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
}

/// Presses `/`, checks it put the keyboard in the field named `label`, and types `text`.
pub(super) fn filter(h: &mut H, label: &str, text: &str) {
    h.key_press(egui::Key::Slash);
    h.run_steps(2);
    let field = h.get_by_label(label);
    assert!(field.accesskit_node().is_focused(), "/ focuses {label}");
    field.type_text(text);
    h.run_steps(3);
}

/// Clears the field with its own button (a no-match card has one too).
pub(super) fn clear(h: &mut H) {
    h.get_all_by_label("Clear filter")
        .next()
        .expect("the field's clear button")
        .click();
    h.run_steps(3);
}

pub(super) fn placeholder(h: &H, label: &str) -> Option<String> {
    h.get_by_label(label)
        .accesskit_node()
        .placeholder()
        .map(str::to_owned)
}

/// The namespaces of the `lab` context.
fn namespaces() -> Vec<Step<NamespaceRow>> {
    let rows = ["checkout", "ledger-sync", "payments", "shop", "web"]
        .iter()
        .map(|n| NamespaceRow {
            name: (*n).to_owned(),
            phase: NamespacePhase::Active,
            created: None,
        })
        .collect();
    vec![Step::Rows(rows, ResultScope::Complete), Step::Hang]
}

/// One context named `lab`, with `scenario` and its namespaces.
pub(super) fn lab(scenario: Scenario) -> FixtureBackend {
    let info = ContextInfo {
        id: kubecortex_core::ContextId("lab".to_owned()),
        cluster: "lab".to_owned(),
        server: "https://10.9.0.1:6443".to_owned(),
        user: "demo".to_owned(),
        namespace: None,
        source: "~/.kube/demo.yaml".into(),
        is_current: false,
    };
    let scenario = Scenario {
        namespaces: namespaces(),
        ..scenario
    };
    FixtureBackend::new(vec![(info, scenario)])
}

/// Opens `lab` over `backend`; with `scope`, picks that namespace first.
pub(super) fn open(backend: FixtureBackend, scope: Option<&str>) -> H {
    let clock = Arc::new(TestClock::default());
    let app = App::new(Arc::new(backend), clock, Arc::new(|| {})).with_zone(ClockZone::Utc);
    let mut h = harness_over(app, WIDE);
    wait_until(&mut h, "the context list", |h| {
        has_label(h, "Pick a context")
    });
    h.key_press_modifiers(egui::Modifiers::ALT, egui::Key::Num1);
    h.run_steps(3);
    if let Some(ns) = scope {
        // On Pods (unscripted here) no row is labelled with a bare namespace name.
        go(&mut h, "Pods");
        wait_until(&mut h, "the scope chip", |h| {
            has_label(h, "Namespace scope: All namespaces")
        });
        h.get_by_label("Namespace scope: All namespaces").click();
        wait_until(&mut h, "the picker", |h| {
            has_label(h, "Filter the namespace list")
        });
        h.get_by_label("Filter the namespace list").type_text(ns);
        h.run_steps(3);
        h.get_all_by_label(ns)
            .next_back()
            .expect("the namespace")
            .click();
        h.run_steps(3);
        let chip = format!("Namespace scope: {ns}");
        wait_until(&mut h, "the scope", |h| has_label(h, &chip));
    }
    h
}

fn scaling(inputs: ScalingInputs) -> FixtureBackend {
    lab(Scenario {
        scaling: ScalingScenario {
            inputs: Some(inputs),
        },
        ..Scenario::default()
    })
}

// ---------------------------------------------------------------- Scaling

const WORKLOADS: &str = "Filter workloads";

fn scaling_home(inputs: ScalingInputs, scope: Option<&str>) -> H {
    let mut h = open(scaling(inputs), scope);
    go(&mut h, "Scaling");
    wait_until(&mut h, "the workloads", |h| {
        has_label(h, WORKLOADS) && row(h, "payments-gateway")
    });
    h
}

#[test]
fn scaling_placeholder_names_the_matched_fields() {
    let h = scaling_home(mock_scaling_inputs(), None);
    assert_eq!(
        placeholder(&h, WORKLOADS).as_deref(),
        Some("Filter by workload, namespace or scaler")
    );
}

#[test]
fn scaling_matches_the_workload_name() {
    let mut h = scaling_home(mock_scaling_inputs(), None);
    filter(&mut h, WORKLOADS, "search");
    h.get_by_label("1 of 4");
    assert!(row(&h, "search-indexer"));
    assert!(!row(&h, "payments-gateway"));
}

#[test]
fn scaling_matches_the_workload_kind() {
    // Only fraud-score is a StatefulSet; its name does not say so.
    let mut h = scaling_home(mock_scaling_inputs(), None);
    filter(&mut h, WORKLOADS, "statefulset");
    h.get_by_label("1 of 4");
    assert!(row(&h, "fraud-score"));
    assert!(!row(&h, "search-indexer"));
}

#[test]
fn scaling_matches_the_namespace_in_any_scope() {
    // fraud-score and payments-gateway live in payments. The scaling read spans every namespace
    // whatever the scope, so the namespace is matched with the scope on checkout too.
    for scope in [None, Some("checkout")] {
        let mut h = scaling_home(mock_scaling_inputs(), scope);
        filter(&mut h, WORKLOADS, "payments");
        h.get_by_label("2 of 4");
        assert!(row(&h, "fraud-score"), "scope {scope:?}");
        assert!(!row(&h, "search-indexer"), "scope {scope:?}");
    }
}

#[test]
fn scaling_matches_a_scaler_name_shown_on_the_row() {
    // keda-hpa-orders-worker is orders-worker's HPA; no workload is named so.
    let mut h = scaling_home(mock_scaling_inputs(), None);
    filter(&mut h, WORKLOADS, "keda-hpa");
    h.get_by_label("1 of 4");
    assert!(row(&h, "orders-worker"));
    assert!(!row(&h, "search-indexer"));
}

#[test]
fn scaling_matches_a_scaler_kind_shown_on_the_row() {
    // Only fraud-score has a VPA.
    let mut h = scaling_home(mock_scaling_inputs(), None);
    filter(&mut h, WORKLOADS, "vpa");
    h.get_by_label("1 of 4");
    assert!(row(&h, "fraud-score"));
    assert!(!row(&h, "payments-gateway"));
}

#[test]
fn scaling_never_matches_a_scaler_it_cannot_read() {
    // HPAs forbidden: orders-worker's HPA is not on its row, so its name matches nothing (f04).
    let mut inputs = mock_scaling_inputs();
    inputs.hpas = ToolRead::NotReadable {
        reason: "horizontalpodautoscalers is forbidden for user demo".to_owned(),
    };
    let mut h = scaling_home(inputs, None);
    filter(&mut h, WORKLOADS, "keda-hpa");
    assert!(shown(&h, "No workloads match \u{201c}keda-hpa\u{201d}"));
}

#[test]
fn scaling_no_match_keeps_the_panels_and_needs_attention() {
    let mut h = scaling_home(mock_scaling_inputs(), None);
    filter(&mut h, WORKLOADS, "zz-nothing");
    h.get_by_label("0 of 4");
    assert!(shown(&h, "No workloads match \u{201c}zz-nothing\u{201d}"));
    assert!(shown(
        &h,
        "The list has 4 workloads; the filter hides all of them. This is the filter, not an \
         empty cluster."
    ));
    assert!(shown(&h, "Needs attention"), "the attention panel stays");
    assert!(
        shown(&h, "NodePool general"),
        "attention keeps the whole list"
    );
    assert!(!row(&h, "fraud-score"));
    clear(&mut h);
    assert!(row(&h, "fraud-score"), "clearing brings the rows back");
}

#[test]
fn scaling_down_from_the_field_opens_the_first_row_shown() {
    let mut h = scaling_home(mock_scaling_inputs(), None);
    filter(&mut h, WORKLOADS, "fraud");
    h.key_press(egui::Key::ArrowDown);
    h.run_steps(3);
    assert!(!h.ctx.text_edit_focused(), "the field let go");
    wait_until(&mut h, "the pane", |h| has_label(h, "Close details"));
}

#[test]
fn scaling_that_could_not_be_read_has_no_filter() {
    // No script: the read is Unsupported, drawn as itself with no field.
    let mut h = open(lab(Scenario::default()), None);
    go(&mut h, "Scaling");
    wait_until(&mut h, "the state", |h| {
        shown(h, "the fixture has no script for scaling")
    });
    assert!(h.query_by_label(WORKLOADS).is_none());
}

#[test]
fn scaling_with_no_workloads_has_no_filter() {
    // An empty list keeps its own state and has no field (Wave 15 rule, NOTES).
    let mut inputs = mock_scaling_inputs();
    inputs.workloads.clear();
    let mut h = open(scaling(inputs), None);
    go(&mut h, "Scaling");
    wait_until(&mut h, "the empty home", |h| shown(h, "Needs attention"));
    h.run_steps(3);
    assert!(h.query_by_label(WORKLOADS).is_none());
}

// ---------------------------------------------------------------- KEDA

const KEDA: &str = "Filter KEDA objects";

fn with_cluster_auth() -> ScalingInputs {
    let mut inputs = mock_scaling_inputs();
    if let ToolRead::Read(keda) = &mut inputs.keda {
        let mut auth = keda.auths.first().cloned().expect("the fixture's auth");
        auth.kind = AuthKind::ClusterTriggerAuthentication;
        auth.namespace = None;
        auth.name = "prometheus-auth".to_owned();
        auth.sources = vec![AuthSource::Secret {
            parameter: "bearerToken".to_owned(),
            secret: "prometheus-basic".to_owned(),
            key: "token-value".to_owned(),
        }];
        keda.auths.push(auth);
    }
    inputs
}

fn keda() -> H {
    let mut h = open(scaling(with_cluster_auth()), None);
    go(&mut h, "KEDA scalers");
    wait_until(&mut h, "the KEDA objects", |h| {
        has_label(h, KEDA) && row(h, "prometheus-auth")
    });
    h
}

#[test]
fn keda_placeholder_names_the_matched_fields() {
    let h = keda();
    assert_eq!(
        placeholder(&h, KEDA).as_deref(),
        Some("Filter by name, namespace, target or trigger")
    );
}

#[test]
fn keda_matches_both_tables() {
    // orders-worker by its name, rabbitmq-credentials by the Secret it reads (orders-rabbitmq).
    let mut h = keda();
    filter(&mut h, KEDA, "orders");
    h.get_by_label("2 of 3");
    assert!(row(&h, "orders-worker"));
    assert!(row(&h, "rabbitmq-credentials"));
    assert!(!row(&h, "prometheus-auth"));
}

#[test]
fn keda_matches_a_trigger_type_and_says_the_other_table_has_none() {
    let mut h = keda();
    filter(&mut h, KEDA, "cron");
    h.get_by_label("1 of 3");
    assert!(row(&h, "orders-worker"));
    assert!(shown(
        &h,
        "No trigger authentications match \u{201c}cron\u{201d}."
    ));
}

#[test]
fn keda_matches_the_target() {
    let mut h = keda();
    filter(&mut h, KEDA, "deployment orders");
    h.get_by_label("1 of 3");
    assert!(row(&h, "orders-worker"));
}

#[test]
fn keda_matches_a_secret_name_and_says_no_scaled_object_matches() {
    let mut h = keda();
    filter(&mut h, KEDA, "prometheus-basic");
    h.get_by_label("1 of 3");
    assert!(row(&h, "prometheus-auth"));
    assert!(shown(
        &h,
        "No ScaledObjects match \u{201c}prometheus-basic\u{201d}."
    ));
}

#[test]
fn keda_matches_the_namespace_or_cluster_scoped() {
    let mut h = keda();
    filter(&mut h, KEDA, "checkout");
    h.get_by_label("2 of 3");
    assert!(!row(&h, "prometheus-auth"));
    clear(&mut h);
    filter(&mut h, KEDA, "cluster-scoped");
    h.get_by_label("1 of 3");
    assert!(row(&h, "prometheus-auth"));
}

#[test]
fn keda_matches_the_authentication_kind() {
    let mut h = keda();
    filter(&mut h, KEDA, "clustertriggerauthentication");
    h.get_by_label("1 of 3");
    assert!(row(&h, "prometheus-auth"));
    clear(&mut h);
    // Both kind names contain "TriggerAuthentication".
    filter(&mut h, KEDA, "triggerauthentication");
    h.get_by_label("2 of 3");
}

#[test]
fn keda_never_matches_key_names_or_parameters() {
    let mut h = keda();
    for text in ["connection-string", "token-value", "bearerToken"] {
        filter(&mut h, KEDA, text);
        assert!(
            shown(
                &h,
                &format!(
                    "No ScaledObjects or trigger authentications match \u{201c}{text}\u{201d}"
                )
            ),
            "{text} matched a row"
        );
        clear(&mut h);
    }
}

#[test]
fn keda_not_installed_has_no_filter() {
    let mut inputs = mock_scaling_inputs();
    inputs.keda = ToolRead::NotInstalled {
        crd: "scaledobjects.keda.sh".to_owned(),
    };
    let mut h = open(scaling(inputs), None);
    go(&mut h, "KEDA scalers");
    wait_until(&mut h, "the state", |h| {
        shown(h, "KEDA is not installed on this cluster")
    });
    assert!(h.query_by_label(KEDA).is_none());
}

#[test]
fn keda_with_no_objects_has_no_filter() {
    let mut inputs = mock_scaling_inputs();
    if let ToolRead::Read(keda) = &mut inputs.keda {
        keda.scaled_objects.clear();
        keda.auths.clear();
    }
    let mut h = open(scaling(inputs), None);
    go(&mut h, "KEDA scalers");
    wait_until(&mut h, "the empty list", |h| shown(h, "ScaledObject"));
    h.run_steps(3);
    assert!(h.query_by_label(KEDA).is_none());
}

#[test]
fn keda_without_authentications_never_says_none_match() {
    // A table with no rows at all is not a table the filter emptied.
    let mut inputs = mock_scaling_inputs();
    if let ToolRead::Read(keda) = &mut inputs.keda {
        keda.auths.clear();
    }
    let mut h = open(scaling(inputs), None);
    go(&mut h, "KEDA scalers");
    wait_until(&mut h, "the ScaledObjects", |h| {
        has_label(h, KEDA) && row(h, "orders-worker")
    });
    filter(&mut h, KEDA, "cron");
    h.get_by_label("1 of 1");
    assert!(row(&h, "orders-worker"));
    assert!(!shown(&h, "No trigger authentications match"));
}

// ---------------------------------------------------------------- VPA

const VPAS: &str = "Filter VPAs";

fn with_second_vpa() -> ScalingInputs {
    let mut inputs = mock_scaling_inputs();
    if let ToolRead::Read(vpas) = &mut inputs.vpas {
        let mut vpa = vpas.first().cloned().expect("the fixture's VPA");
        vpa.namespace = "ledger-sync".to_owned();
        vpa.name = "ledger-sync-api".to_owned();
        vpa.target.kind = "Deployment".to_owned();
        vpa.target.name = "ledger-sync-api".to_owned();
        vpas.push(vpa);
    }
    inputs
}

fn vpa() -> H {
    let mut h = open(scaling(with_second_vpa()), None);
    go(&mut h, "Vertical recommendations");
    wait_until(&mut h, "the VPAs", |h| {
        has_label(h, VPAS) && row(h, "ledger-sync-api")
    });
    h
}

#[test]
fn vpa_placeholder_names_the_matched_fields() {
    let h = vpa();
    assert_eq!(
        placeholder(&h, VPAS).as_deref(),
        Some("Filter by name, namespace or target")
    );
}

#[test]
fn vpa_matches_the_name() {
    let mut h = vpa();
    filter(&mut h, VPAS, "ledger");
    h.get_by_label("1 of 2");
    assert!(row(&h, "ledger-sync-api"));
    assert!(!row(&h, "fraud-score"));
}

#[test]
fn vpa_matches_the_target_kind() {
    let mut h = vpa();
    filter(&mut h, VPAS, "statefulset");
    h.get_by_label("1 of 2");
    assert!(row(&h, "fraud-score"));
    assert!(!row(&h, "ledger-sync-api"));
}

#[test]
fn vpa_matches_the_namespace() {
    let mut h = vpa();
    filter(&mut h, VPAS, "payments");
    h.get_by_label("1 of 2");
    assert!(row(&h, "fraud-score"));
}

#[test]
fn vpa_never_matches_the_update_mode_or_a_container() {
    let mut h = vpa();
    for text in ["off", "scorer"] {
        filter(&mut h, VPAS, text);
        assert!(
            shown(&h, &format!("No VPAs match \u{201c}{text}\u{201d}")),
            "{text} matched a row"
        );
        clear(&mut h);
    }
}

#[test]
fn vpa_no_match_says_so_with_the_total() {
    let mut h = vpa();
    filter(&mut h, VPAS, "zz-nothing");
    h.get_by_label("0 of 2");
    assert!(shown(
        &h,
        "The list has 2 VPAs; the filter hides all of them."
    ));
}

#[test]
fn vpa_not_installed_has_no_filter() {
    let mut inputs = mock_scaling_inputs();
    inputs.vpas = ToolRead::NotInstalled {
        crd: "verticalpodautoscalers.autoscaling.k8s.io".to_owned(),
    };
    let mut h = open(scaling(inputs), None);
    go(&mut h, "Vertical recommendations");
    wait_until(&mut h, "the state", |h| {
        shown(h, "VPA is not installed on this cluster")
    });
    assert!(h.query_by_label(VPAS).is_none());
}

#[test]
fn vpa_with_no_objects_has_no_filter() {
    let mut inputs = mock_scaling_inputs();
    inputs.vpas = ToolRead::Read(Vec::new());
    let mut h = open(scaling(inputs), None);
    go(&mut h, "Vertical recommendations");
    wait_until(&mut h, "the empty list", |h| shown(h, "Update mode"));
    h.run_steps(3);
    assert!(h.query_by_label(VPAS).is_none());
}
