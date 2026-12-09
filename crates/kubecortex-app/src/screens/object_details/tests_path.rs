//! The Path tab through the whole app over the demo fixtures (Wave 38). provenance: `derived` from
//! the mock's states (`gpath`, `gpsrc`, `gprobe` in `design/mock/index.html`, NOTES "Feature gaps"
//! row 5) and the scripted inputs in `kubecortex_api::path::fixtures`, whose arithmetic is written
//! here: `payments-gateway` has 3 endpoints of which 1 is ready (Degraded, hop 3 counting the
//! sender) or 0 (Broken); `dashboards` has no address (Broken, hop 2) and a Service that does not
//! exist. Live checks are scripted; no network is touched.

use super::tests::{TALL, open, over};
use crate::app::tests::wait_until;
use crate::screens::kinds::rig::{H, open_context, see, shown};
use egui_kittest::kittest::Queryable;
use kubecortex_api::path::fixtures::{GatewayState, script_demo};
use kubecortex_api::{FixtureBackend, ProxyAnswer};
use kubecortex_core::{
    ContextId, ObjectRef, QueryError, QueryErrorKind, QueryResult, ResourceKind, WindowButtons,
};

fn gateway() -> ObjectRef {
    ObjectRef {
        context: ContextId("staging-eu".to_owned()),
        namespace: Some("payments".to_owned()),
        kind: ResourceKind::Service,
        name: "payments-gateway".to_owned(),
    }
}

fn path_tab(state: GatewayState) -> (H, FixtureBackend) {
    let backend = FixtureBackend::demo();
    script_demo(&backend, "staging-eu", state);
    let mut h = over(backend.clone(), WindowButtons::Right, TALL);
    open_context(&mut h, egui::Key::Num2);
    (h, backend)
}

fn click_tab(h: &mut H) {
    h.get_all_by_label("Path tab")
        .last()
        .expect("the Path tab")
        .click();
}

#[test]
fn a_degraded_service_reaches_ready_pods_and_names_the_hop_that_is_degraded() {
    let (mut h, backend) = path_tab(GatewayState::Degraded);
    open(&mut h, "Services", "payments-gateway");
    click_tab(&mut h);
    see(
        &mut h,
        "Reaches ready pods, degraded at hop 3. 1 of 3 endpoints ready: payments-gateway-1. The other 2 get no traffic.",
    );
    assert!(shown(&h, "Network policy"));
    assert!(shown(
        &h,
        "Predicted from the policies' rules; the network plugin enforces them."
    ));
    assert!(shown(&h, "No traffic was sent."));
    // Opening the tab sent nothing.
    assert_eq!(backend.proxy_calls(), 0);
}

#[test]
fn no_ready_pods_breaks_at_the_ready_pods_hop_and_the_policy_hop_is_not_checked() {
    let (mut h, _backend) = path_tab(GatewayState::NoPods);
    open(&mut h, "Services", "payments-gateway");
    click_tab(&mut h);
    see(
        &mut h,
        "Broken at hop 3: ready pods. 0 of 3 endpoints ready.",
    );
    assert!(shown(&h, "Not checked: an earlier hop is broken."));
}

#[test]
fn a_policy_kind_that_is_not_read_makes_the_hop_unknown_with_its_reason() {
    let (mut h, _backend) = path_tab(GatewayState::UnreadKind);
    open(&mut h, "Services", "payments-gateway");
    click_tab(&mut h);
    see(
        &mut h,
        "Not known whether traffic gets through: hop 4 could not be worked out.",
    );
    wait_until(&mut h, "the reason", |h| {
        h.query_by_label_contains("CiliumNetworkPolicy (cilium.io)")
            .is_some()
    });
}

#[test]
fn an_ingress_without_an_address_breaks_at_the_address_hop() {
    let (mut h, _backend) = path_tab(GatewayState::Degraded);
    open(&mut h, "Ingresses", "dashboards");
    click_tab(&mut h);
    see(
        &mut h,
        "Broken at hop 2: address. No address: the ingress controller has not written one.",
    );
    // An Ingress offers the check from this computer; a Service does not.
    assert!(shown(&h, "Run from this computer"));
}

#[test]
fn the_proxy_check_runs_only_on_its_button_and_a_403_is_one_line_with_the_servers_words() {
    let (mut h, backend) = path_tab(GatewayState::Degraded);
    backend.script_proxy(
        &gateway(),
        "80",
        QueryResult::Error(QueryError {
            kind: QueryErrorKind::Forbidden,
            target: kubecortex_core::Target {
                context: ContextId("staging-eu".to_owned()),
                namespace: Some("payments".to_owned()),
                kind: "Service proxy".to_owned(),
                name: None,
            },
            message: "services \"payments-gateway:80\" is forbidden".to_owned(),
        }),
    );
    open(&mut h, "Services", "payments-gateway");
    click_tab(&mut h);
    see(&mut h, "Not run yet.");
    assert_eq!(backend.proxy_calls(), 0);
    assert!(!shown(&h, "Run from this computer"));
    h.get_by_label("Run through the API server proxy").click();
    see(&mut h, "Can't run through the proxy: no permission.");
    assert!(shown(
        &h,
        "Your account may not use services/proxy in payments (the API server answered 403): services \"payments-gateway:80\" is forbidden"
    ));
    assert_eq!(backend.proxy_calls(), 1);
}

#[test]
fn a_proxy_answer_is_a_row_with_what_the_service_said() {
    let (mut h, backend) = path_tab(GatewayState::Degraded);
    backend.script_proxy(
        &gateway(),
        "80",
        QueryResult::Value(kubecortex_core::Snapshot {
            value: ProxyAnswer {
                status: 200,
                took_millis: 41,
            },
            freshness: kubecortex_core::Freshness::Snapshot {
                at: std::time::UNIX_EPOCH,
            },
            scope: kubecortex_core::ResultScope::Complete,
        }),
    );
    open(&mut h, "Services", "payments-gateway");
    click_tab(&mut h);
    see(&mut h, "Not run yet.");
    h.get_by_label("Run through the API server proxy").click();
    see(
        &mut h,
        "GET / through Service payments-gateway port 80 answered 200 OK",
    );
    assert!(shown(&h, "41 ms"));
}
