//! Settings > Context > Metrics source (Wave 16 phase 1): one test per card, one card per
//! `MetricsSourceStatus`.
//!
//! provenance: derived from the mock's cards (`design/mock/index.html` `w16SourceCard`, read
//! 2026-12-01) and `design/mock/NOTES.md` "Settings > Context > Metrics source"; the views are
//! written here by hand with fictional names (rule E7). Times: 1 000 000 000 s after the Unix
//! epoch is 01:46:40 UTC. No expected value is read back from this code.

use super::tests::{H, data, disabled, open, shown};
use super::{Action, ContextMetrics, Pane};
use egui_kittest::kittest::Queryable;
use kubecortex_core::{
    ContextId, Exporter, ExporterCheck, ForwardedPod, MetricsSource, MetricsSourceStatus,
    MetricsSourceView, MetricsTransport, PortForwardAccess, PrometheusCandidate,
    PrometheusEndpoint, PrometheusFlavour, ReplacedPod, UnreachableCause,
};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

fn staging() -> ContextId {
    ContextId("staging-eu".to_owned())
}

fn at() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_000_000_000)
}

fn candidate(namespace: &str, service: &str, port: u16) -> PrometheusCandidate {
    PrometheusCandidate {
        namespace: namespace.to_owned(),
        service: service.to_owned(),
        port,
        flavour: PrometheusFlavour::Prometheus,
    }
}

fn kube_prom() -> PrometheusCandidate {
    candidate("monitoring", "kube-prom-prometheus", 9090)
}

fn endpoint(transport: MetricsTransport) -> PrometheusEndpoint {
    PrometheusEndpoint {
        namespace: "monitoring".to_owned(),
        service: "kube-prom-prometheus".to_owned(),
        port: 9090,
        flavour: PrometheusFlavour::Prometheus,
        transport,
        external: None,
    }
}

/// A view on the confirmed Service with `status`, checked at 01:46:40.
fn on_service(transport: MetricsTransport, status: MetricsSourceStatus) -> MetricsSourceView {
    let mut view = MetricsSourceView::unchecked(MetricsSource::InCluster {
        namespace: "monitoring".to_owned(),
        service: "kube-prom-prometheus".to_owned(),
        port: 9090,
        transport,
    });
    view.endpoint = Some(endpoint(transport));
    view.status = status;
    view.checked_at = Some(at());
    view
}

fn auto(status: MetricsSourceStatus) -> MetricsSourceView {
    let mut view = MetricsSourceView::unchecked(MetricsSource::Auto);
    view.status = status;
    view.checked_at = Some(at());
    view
}

fn pane(view: MetricsSourceView) -> H {
    let mut data = data();
    data.metrics = vec![ContextMetrics {
        id: staging(),
        name: "staging-eu".to_owned(),
        view,
    }];
    open(Pane::Context, data)
}

fn press(h: &mut H, label: &str) -> Vec<Action> {
    h.get_by_label(label).click();
    h.run_steps(2);
    std::mem::take(&mut h.state_mut().actions)
}

#[test]
fn not_checked_asks_nothing_until_check_now() {
    let mut h = pane(MetricsSourceView::unchecked(MetricsSource::Auto));
    assert!(
        h.state().actions.is_empty(),
        "opening the pane asks nothing (rule D6)"
    );
    assert!(shown(&h, "Not checked"));
    assert!(shown(
        &h,
        "KubeCortex AI has not looked for Prometheus in staging-eu yet"
    ));
    // External URL is a choice now (Wave 36; design/mock/index.html, the Metrics source control).
    assert!(!disabled(&h, "External URL"));
    assert_eq!(
        press(&mut h, "Check now"),
        vec![Action::MetricsCheck(staging())]
    );
}

#[test]
fn a_failed_listing_is_not_none_found() {
    let mut view = MetricsSourceView::unchecked(MetricsSource::Auto);
    view.discover_error = Some("services is forbidden".to_owned());
    let mut h = pane(view);
    assert!(shown(&h, "Couldn't look"));
    assert!(shown(&h, "Listing Services failed: services is forbidden"));
    assert_eq!(
        press(&mut h, "Check again"),
        vec![Action::MetricsCheck(staging())]
    );
}

#[test]
fn one_found_is_used_only_when_confirmed() {
    let mut view = auto(MetricsSourceStatus::Detected {
        candidates: vec![kube_prom()],
    });
    view.candidates = vec![kube_prom()];
    let mut h = pane(view);
    assert!(shown(&h, "One possible source found. Use it?"));
    assert!(shown(
        &h,
        "monitoring/kube-prom-prometheus port 9090 (Prometheus)"
    ));
    assert_eq!(h.state().actions, Vec::<Action>::new());
    assert_eq!(
        press(&mut h, "Use this source"),
        vec![Action::MetricsUse(staging(), kube_prom())]
    );
    // Choose another Service opens the list, with nothing picked.
    assert_eq!(
        press(&mut h, "Choose another Service"),
        Vec::<Action>::new()
    );
    assert!(disabled(&h, "Use selected"));
}

#[test]
fn several_found_wait_for_the_user_to_pick() {
    let operated = candidate("monitoring", "prometheus-operated", 9090);
    let all = vec![kube_prom(), operated.clone()];
    let mut view = auto(MetricsSourceStatus::Detected {
        candidates: all.clone(),
    });
    view.candidates = all;
    let mut h = pane(view);
    assert!(shown(
        &h,
        "2 possible sources found. KubeCortex AI does not choose between them"
    ));
    assert!(
        disabled(&h, "Use selected"),
        "nothing is picked for the user"
    );
    assert_eq!(
        press(
            &mut h,
            "monitoring/prometheus-operated port 9090 (Prometheus)"
        ),
        Vec::<Action>::new()
    );
    assert!(!disabled(&h, "Use selected"));
    assert_eq!(
        press(&mut h, "Use selected"),
        vec![Action::MetricsUse(staging(), operated)]
    );
}

#[test]
fn configured_is_set_by_the_user_and_not_checked_yet() {
    let mut view = on_service(
        MetricsTransport::ServiceProxy,
        MetricsSourceStatus::Configured(endpoint(MetricsTransport::ServiceProxy)),
    );
    view.checked_at = None;
    let mut h = pane(view);
    assert!(shown(&h, "Set by you, not checked yet"));
    assert!(shown(&h, "by you"));
    assert!(!shown(&h, "Checked "), "never checked, so no checked time");
    assert_eq!(
        press(&mut h, "Check now"),
        vec![Action::MetricsCheck(staging())]
    );
    assert_eq!(
        press(&mut h, "Change"),
        vec![Action::MetricsSource(staging(), MetricsSource::Auto)]
    );
}

#[test]
fn reachable_through_the_proxy_names_flavour_version_and_exporters() {
    let mut view = on_service(
        MetricsTransport::ServiceProxy,
        MetricsSourceStatus::Reachable {
            flavour: PrometheusFlavour::Prometheus,
            version: Some("2.53.1".to_owned()),
        },
    );
    view.exporters = vec![ExporterCheck {
        exporter: Exporter::Cadvisor,
        metric: "container_cpu_usage_seconds_total".to_owned(),
        scraped: true,
        unplaced: None,
    }];
    let h = pane(view);
    assert!(shown(&h, "Reachable"));
    assert!(shown(&h, "Prometheus 2.53.1"));
    assert!(shown(&h, "via the API server proxy"));
    assert!(shown(&h, "Scraped: container_cpu_usage_seconds_total"));
    assert!(shown(&h, "Checked 01:46:40."));
}

#[test]
fn reachable_by_port_forward_says_when_the_pod_was_replaced() {
    let mut view = on_service(
        MetricsTransport::PortForward,
        MetricsSourceStatus::Reachable {
            flavour: PrometheusFlavour::Prometheus,
            version: Some("2.53.1".to_owned()),
        },
    );
    view.forwarded = Some(ForwardedPod {
        pod: "prometheus-kube-prom-prometheus-1".to_owned(),
        replaced: Some(ReplacedPod {
            previous: "prometheus-kube-prom-prometheus-0".to_owned(),
            at: at(),
        }),
    });
    let mut h = pane(view);
    assert!(shown(
        &h,
        "Reconnected on its own at 01:46:40: prometheus-kube-prom-prometheus-0 restarted, so \
         KubeCortex AI moved to prometheus-kube-prom-prometheus-1, a ready pod behind the same Service. \
         The transport did not change."
    ));
    assert_eq!(
        press(&mut h, "Try the API server proxy again"),
        vec![Action::MetricsProxy(staging())]
    );
}

#[test]
fn control_plane_cannot_reach_offers_port_forward_only_when_allowed() {
    let timeout = "dial tcp 10.42.3.17:9090: i/o timeout";
    let status = |port_forward| MetricsSourceStatus::ControlPlaneCannotReach {
        detail: timeout.to_owned(),
        port_forward,
    };
    let mut h = pane(on_service(
        MetricsTransport::ServiceProxy,
        status(PortForwardAccess::Allowed),
    ));
    assert!(shown(
        &h,
        "The API server can't reach Prometheus through the service proxy"
    ));
    assert!(shown(&h, timeout));
    assert_eq!(
        press(&mut h, "Use port-forward instead"),
        vec![Action::MetricsPortForward(staging())]
    );
    let h = pane(on_service(
        MetricsTransport::ServiceProxy,
        status(PortForwardAccess::Denied),
    ));
    assert!(shown(&h, "which your account does not have"));
    assert!(h.query_by_label("Use port-forward instead").is_none());
}

#[test]
fn no_answer_through_the_proxy_offers_port_forward_only_when_allowed() {
    // Wording: the owner-approved mock cases `proxytimeout` / `proxytimeoutnopf` (2026-12-01).
    let status = |port_forward| MetricsSourceStatus::NoAnswerThroughProxy {
        seconds: 10,
        port_forward,
    };
    let mut h = pane(on_service(
        MetricsTransport::ServiceProxy,
        status(PortForwardAccess::Allowed),
    ));
    assert!(shown(&h, "No answer"));
    assert!(shown(&h, "No answer through the API server proxy in 10 s"));
    assert!(shown(
        &h,
        "had no answer within 10 s, KubeCortex AI's limit for one query. The API server had not said \
         why by then."
    ));
    assert!(shown(
        &h,
        "10 s, no reply from the API server or from Prometheus"
    ));
    assert!(shown(
        &h,
        "so it works when the control plane is the problem"
    ));
    assert_eq!(
        press(&mut h, "Use port-forward instead"),
        vec![Action::MetricsPortForward(staging())]
    );
    let h = pane(on_service(
        MetricsTransport::ServiceProxy,
        status(PortForwardAccess::Denied),
    ));
    assert!(shown(&h, "No answer through the API server proxy in 10 s"));
    assert!(shown(&h, "which your account does not have"));
    assert!(h.query_by_label("Use port-forward instead").is_none());
    h.get_by_label("Check again");
}

#[test]
fn proxy_forbidden_shows_the_rule_and_port_forward_when_allowed() {
    let status = |port_forward| MetricsSourceStatus::ProxyForbidden {
        detail: "403 Forbidden".to_owned(),
        port_forward,
    };
    let h = pane(on_service(
        MetricsTransport::ServiceProxy,
        status(PortForwardAccess::Denied),
    ));
    assert!(shown(
        &h,
        "Your account may not use the service proxy in monitoring"
    ));
    assert!(shown(&h, "This is a permission, not a network problem."));
    assert!(shown(&h, "resources: [\"services/proxy\"]"));
    h.get_by_label("Copy the rule");
    assert!(h.query_by_label("Use port-forward instead").is_none());
    let mut h = pane(on_service(
        MetricsTransport::ServiceProxy,
        status(PortForwardAccess::Allowed),
    ));
    assert!(shown(&h, "you have it (SelfSubjectAccessReview)"));
    assert_eq!(
        press(&mut h, "Use port-forward instead"),
        vec![Action::MetricsPortForward(staging())]
    );
}

#[test]
fn an_auth_proxy_refusal_says_the_credentials_are_not_passed_on() {
    let h = pane(on_service(
        MetricsTransport::ServiceProxy,
        MetricsSourceStatus::BackendAuthRefused { status: 401 },
    ));
    assert!(shown(
        &h,
        "Prometheus is behind an auth proxy that refused the request"
    ));
    assert!(shown(&h, "answered 401"));
    // Nothing was found to choose from, so the choose button is off with its reason.
    assert!(disabled(&h, "Pick another port"));
}

#[test]
fn each_unreachable_cause_has_its_own_card() {
    let cases = [
        (
            UnreachableCause::NotPrometheus,
            "Something answered, but it is not Prometheus",
        ),
        (
            UnreachableCause::NoEndpoints,
            "Prometheus is not running behind the Service",
        ),
        (
            UnreachableCause::ServiceNotFound,
            "The Service does not exist",
        ),
        (UnreachableCause::Other, "Prometheus could not be asked"),
    ];
    for (cause, title) in cases {
        let h = pane(on_service(
            MetricsTransport::ServiceProxy,
            MetricsSourceStatus::Unreachable {
                cause,
                detail: "fictional detail".to_owned(),
            },
        ));
        assert!(shown(&h, title), "{title}");
        assert!(
            shown(&h, "fictional detail"),
            "{title}: the detail as reported"
        );
    }
}

#[test]
fn missing_exporters_name_the_metric_and_what_it_turns_off() {
    let mut view = on_service(
        MetricsTransport::ServiceProxy,
        MetricsSourceStatus::ExportersMissing {
            which: vec![Exporter::KubeStateMetrics],
        },
    );
    view.exporters = vec![ExporterCheck {
        exporter: Exporter::KubeStateMetrics,
        metric: "kube_pod_container_status_restarts_total".to_owned(),
        scraped: false,
        unplaced: None,
    }];
    let h = pane(view);
    assert!(shown(
        &h,
        "Prometheus is reachable, but not everything is scraped"
    ));
    assert!(shown(
        &h,
        "Not scraped: kube_pod_container_status_restarts_total has no series"
    ));
    assert!(shown(
        &h,
        "Pod restarts, workload charts and the node pod count are drawn as Unsupported (they \
         come from kube-state-metrics)."
    ));
}

/// s01 (Wave 17 mock, `promsrc=exporters`): kube-state-metrics and node-exporter missing, each
/// named with its metric and the phase 2 charts it turns off; pod history from cAdvisor still
/// works.
#[test]
fn s01_missing_exporters_say_which_phase_two_charts_they_turn_off() {
    let mut view = on_service(
        MetricsTransport::ServiceProxy,
        MetricsSourceStatus::ExportersMissing {
            which: vec![Exporter::KubeStateMetrics, Exporter::NodeExporter],
        },
    );
    view.exporters = vec![
        ExporterCheck {
            exporter: Exporter::KubeStateMetrics,
            metric: "kube_pod_owner".to_owned(),
            scraped: false,
            unplaced: None,
        },
        ExporterCheck {
            exporter: Exporter::NodeExporter,
            metric: "node_cpu_seconds_total".to_owned(),
            scraped: false,
            unplaced: None,
        },
    ];
    let h = pane(view);
    assert!(shown(
        &h,
        "Pod restarts, workload charts and the node pod count are drawn as Unsupported (they \
         come from kube-state-metrics). Node CPU, memory and filesystem charts are drawn as \
         Unsupported (they need node-exporter). Pod CPU, memory, network and filesystem I/O \
         history still work."
    ));
    assert!(shown(&h, "Not scraped: kube_pod_owner has no series"));
    assert!(shown(
        &h,
        "Not scraped: node_cpu_seconds_total has no series"
    ));
}

/// Series without a node are scraped: the row never says "has no series" of them.
#[test]
fn series_that_name_no_node_are_not_called_missing() {
    let mut view = on_service(
        MetricsTransport::ServiceProxy,
        MetricsSourceStatus::ExportersMissing {
            which: vec![Exporter::NodeExporter],
        },
    );
    view.exporters = vec![ExporterCheck {
        exporter: Exporter::NodeExporter,
        metric: "node_cpu_seconds_total".to_owned(),
        scraped: false,
        unplaced: Some(1236),
    }];
    let h = pane(view);
    assert!(shown(
        &h,
        "Scraped, but not usable: node_cpu_seconds_total has 1236 series and none says which \
         node it is about"
    ));
    assert!(!shown(&h, "has no series"));
}

#[test]
fn none_found_is_its_own_status_and_has_nothing_to_choose() {
    let mut h = pane(auto(MetricsSourceStatus::NoneFound));
    assert!(shown(
        &h,
        "KubeCortex AI looked and found no Prometheus in staging-eu"
    ));
    // Provenance: design/mock/index.html, the "None found" card: "Check again" and "Use an
    // External URL" (typing a Service and port is still not offered).
    assert!(!shown(&h, "Choose a Service"));
    assert!(!disabled(&h, "Use an External URL"));
    assert_eq!(
        press(&mut h, "Check again"),
        vec![Action::MetricsCheck(staging())]
    );
}

#[test]
fn off_is_chosen_and_undone_from_the_mode_buttons() {
    let mut h = pane(MetricsSourceView::unchecked(MetricsSource::Off));
    assert!(shown(&h, "Metrics source is off for staging-eu"));
    assert_eq!(
        press(&mut h, "Auto"),
        vec![Action::MetricsSource(staging(), MetricsSource::Auto)]
    );
    let mut h = pane(MetricsSourceView::unchecked(MetricsSource::Auto));
    assert_eq!(
        press(&mut h, "Off"),
        vec![Action::MetricsSource(staging(), MetricsSource::Off)]
    );
}

#[test]
fn while_a_check_runs_the_check_button_is_off() {
    let mut view = auto(MetricsSourceStatus::NoneFound);
    view.checking = true;
    let h = pane(view);
    assert!(shown(&h, "Checking"));
    assert!(disabled(&h, "Check again"));
}

#[test]
fn a_failed_save_is_said_on_the_pane() {
    let mut data = data();
    data.note = Some("The metrics source was not saved: the disk is full".to_owned());
    data.metrics = vec![ContextMetrics {
        id: staging(),
        name: "staging-eu".to_owned(),
        view: MetricsSourceView::unchecked(MetricsSource::Auto),
    }];
    let h = open(Pane::Context, data);
    assert!(shown(
        &h,
        "The metrics source was not saved: the disk is full"
    ));
}
