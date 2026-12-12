//! Wave 40 Insights through the whole app over the fixture backend: the sidebar group, the
//! Vulnerabilities and Cost screens in every state the mock draws, and Settings > Context's Cost
//! source row.
//!
//! provenance: derived. Expected counts are summed by hand from the fixture's eight reports
//! (`fixture_backend/insights.rs`): Critical 0+1+0+2+1+0+0+0 = 4, High 2+4+0+5+3+1+1+0 = 16, all
//! eight scanned (the oldest 10 h before the fixture clock 2027-01-15T08:00:00Z, so none is past
//! the 24 h re-scan interval of Trivy Operator's `OPERATOR_SCAN_JOB_...`/report TTL default, which
//! is `pending` a live check of a real operator). The Stale scenario ages each by 3 days, the
//! `NoReport` scenario drops `metrics-relay`. The cost words come from the mock's
//! `w40CostLine`/`w40CostRow` (`design/mock/index.html`). Names are fictional; no network.

use super::tests::{harness_over, has_label, wait_until};
use super::tests_w26::H;
use super::*;
use egui_kittest::kittest::Queryable;
use kubecortex_api::{CostScenario, FixtureBackend, SettingsStore, VulnScenario};
use kubecortex_core::Settings;

struct Fixed;

impl kubecortex_core::Clock for Fixed {
    fn now(&self) -> std::time::SystemTime {
        kubecortex_api::fixture_epoch()
    }
}

fn open(backend: FixtureBackend, screen: &str) -> H {
    let services = Services {
        settings: Some(Arc::new(SettingsStore::in_memory(Settings::default()))),
        ..Services::default()
    };
    let app = App::with_services(
        Arc::new(backend),
        Arc::new(Fixed),
        Arc::new(|| {}),
        services,
    )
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

fn vulns(scenario: VulnScenario) -> H {
    let backend = FixtureBackend::demo();
    backend.script_vulnerabilities(scenario);
    open(backend, "Vulnerabilities")
}

fn cost(scenario: CostScenario) -> H {
    let backend = FixtureBackend::demo();
    backend.script_cost(scenario);
    open(backend, "Cost")
}

fn any(h: &H, text: &str) -> bool {
    h.query_all_by_label_contains(text).next().is_some()
}

#[test]
fn the_sidebar_has_an_insights_group_with_both_screens() {
    let mut h = open(FixtureBackend::demo(), "Vulnerabilities");
    wait_until(&mut h, "the screen", |h| any(h, "Trivy Operator"));
    assert!(any(&h, "Insights"));
    assert!(any(&h, "Cost"));
}

#[test]
fn the_vulnerabilities_line_sums_the_reports() {
    let mut h = vulns(VulnScenario::Reports);
    wait_until(&mut h, "the summary", |h| {
        any(
            h,
            "8 images in running containers, 4 Critical and 16 High in 8 reports.",
        )
    });
    assert!(any(&h, "Open edge-proxy"));
    assert!(!any(&h, "are older than 24 h"));
}

#[test]
fn stale_reports_say_so_in_one_line() {
    let mut h = vulns(VulnScenario::Stale);
    wait_until(&mut h, "the stale line", |h| {
        any(h, "8 of 8 reports are older than 24 h")
    });
}

#[test]
fn an_image_with_no_report_is_not_zero() {
    let mut h = vulns(VulnScenario::NoReport);
    wait_until(&mut h, "the line", |h| {
        any(h, "1 of 8 images has no report")
    });
    assert!(any(&h, "No report"));
}

#[test]
fn a_missing_crd_is_one_line_not_installed() {
    let mut h = vulns(VulnScenario::NotInstalled);
    wait_until(&mut h, "the line", |h| {
        any(
            h,
            "Not installed: vulnerabilityreports.aquasecurity.github.io",
        )
    });
    assert!(any(&h, "Check again"));
}

#[test]
fn an_open_image_lists_its_cves_with_fixed_versions() {
    let mut h = vulns(VulnScenario::Reports);
    wait_until(&mut h, "the list", |h| any(h, "Open edge-proxy:1.27.3"));
    h.get_by_label("Open edge-proxy:1.27.3").click();
    // edge-proxy has 2 Critical and 5 High: 7 findings.
    wait_until(&mut h, "the findings", |h| any(h, "Critical and High (7)"));
    assert!(any(&h, "Fixed in"));
}

#[test]
fn cost_not_installed_forbidden_and_no_data_are_each_one_line() {
    let mut h = cost(CostScenario::NotInstalled);
    wait_until(&mut h, "the line", |h| any(h, "Not installed: no OpenCost"));
    let mut h = cost(CostScenario::Forbidden);
    wait_until(&mut h, "the line", |h| any(h, "No permission"));
    assert!(any(&h, "services/proxy"));
    let mut h = cost(CostScenario::NoData);
    wait_until(&mut h, "the line", |h| any(h, "No data yet"));
    assert!(any(&h, "not $0.00"));
}

#[test]
fn a_figure_that_is_not_finite_is_unsupported_and_left_out_of_the_total() {
    let mut h = cost(CostScenario::NotFinite);
    wait_until(&mut h, "the line", |h| any(h, "Unsupported"));
    assert!(any(&h, "not counted as $0.00"));
}

#[test]
fn settings_names_the_cost_source_and_asks_nothing_until_checked() {
    let mut h = open(FixtureBackend::demo(), "Vulnerabilities");
    super::tests_support::running(&mut h).open_settings();
    h.run_steps(3);
    if let Some(screen) = super::tests_support::running(&mut h).w7.settings.as_mut() {
        screen.set_pane(crate::screens::settings::Pane::Context);
    }
    wait_until(&mut h, "the cost row", |h| any(h, "Cost source"));
    assert!(any(&h, "Not checked yet"));
}

#[test]
fn settings_says_a_refused_proxy_is_a_permission_without_the_servers_text() {
    // derived: the mock's Settings > Context cost row for `&w40c=forbidden` ("This is a
    // permission, not a network problem. The API server answered 403 for get services/proxy on
    // opencost/opencost port 9003 (http), and a SelfSubjectAccessReview agrees.") quotes no server
    // message; rule: no raw error text on screens (the fixture's 403 message names the user).
    let mut h = cost(CostScenario::Forbidden);
    wait_until(&mut h, "the line", |h| any(h, "No permission"));
    super::tests_support::running(&mut h).open_settings();
    h.run_steps(3);
    if let Some(screen) = super::tests_support::running(&mut h).w7.settings.as_mut() {
        screen.set_pane(crate::screens::settings::Pane::Context);
        screen.select_context("staging-eu");
    }
    wait_until(&mut h, "the cost card", |h| {
        any(h, "Your account may not use the service proxy in opencost")
    });
    assert!(any(&h, "SelfSubjectAccessReview agrees"));
    assert!(!any(&h, "cannot get resource"));
    assert!(!any(&h, "dev@example.com"));
}

/// The figures under `title` in the cost table: labels below its heading that overlap it across.
fn column(h: &H, title: &str) -> (egui::Rect, Vec<egui::Rect>) {
    // Content only: the sidebar's own "Cost" entry sits left of x = 300.
    let head = h
        .query_all_by_label(title)
        .map(|n| n.rect())
        .filter(|r| r.left() > 300.0)
        .max_by(|a, b| a.top().total_cmp(&b.top()));
    let Some(head) = head else {
        return (egui::Rect::NOTHING, Vec::new());
    };
    let cells = h
        .query_all_by_role(egui::accesskit::Role::Label)
        .filter(|n| {
            let r = n.rect();
            let v = n.value().unwrap_or_default();
            r.top() > head.bottom()
                && r.left() < head.right()
                && r.right() > head.left()
                && (v.starts_with('$') || v.contains(" / ") || v == "none")
        })
        .map(|n| n.rect())
        .collect();
    (head, cells)
}

#[test]
fn money_and_requested_used_columns_line_up_on_the_right_as_in_the_mock() {
    // derived: the mock's cost table (`design/mock/index.html`, SCREENS.cost) puts
    // `class="num"` on every heading and cell after the first column, and its CSS has
    // `.num{text-align:right}`: each figure ends where its heading ends, so digits line up.
    for group in ["By namespace", "By workload"] {
        let mut h = cost(CostScenario::Reachable);
        wait_until(&mut h, "the rows", |h| any(h, "across"));
        h.get_by_label(group).click();
        // Regrouping is a new read; wait for its figures, not a fixed number of frames.
        wait_until(&mut h, "the regrouped figures", |h| {
            !column(h, "Cost").1.is_empty()
        });
        for title in [
            "Cost",
            "CPU",
            "Memory",
            "Storage",
            "CPU cores req. / used",
            "Memory GiB req. / used",
        ] {
            let (head, cells) = column(&h, title);
            assert!(!cells.is_empty(), "{group}: no figures under {title}");
            for c in cells {
                assert!(
                    (c.right() - head.right()).abs() <= 1.0,
                    "{group}: a figure under {title} ends at {}, its heading at {}",
                    c.right(),
                    head.right()
                );
            }
        }
    }
}

#[test]
fn cost_source_settings_opens_this_context_for_the_context_in_use() {
    // derived: the mock's cost line ends with "Cost source settings" (`w40costset`), which opens
    // Settings > This context; Settings starts on the first context listed (prod-payments), and
    // the cost was read for staging-eu, so the link must name it, as a Metrics tab's does.
    let mut h = cost(CostScenario::Reachable);
    wait_until(&mut h, "the line", |h| any(h, "Cost source settings"));
    h.get_by_label("Cost source settings").click();
    wait_until(&mut h, "Settings", |h| has_label(h, "Context: staging-eu"));
    let pane = super::tests_support::running(&mut h)
        .w7
        .settings
        .as_ref()
        .map(crate::screens::settings::SettingsScreen::pane);
    assert_eq!(pane, Some(crate::screens::settings::Pane::Context));
    for scenario in [
        CostScenario::NotInstalled,
        CostScenario::Forbidden,
        CostScenario::NoData,
    ] {
        let mut h = cost(scenario);
        wait_until(&mut h, "the link", |h| any(h, "Cost source settings"));
    }
}
