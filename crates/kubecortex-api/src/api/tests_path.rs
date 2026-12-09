// Fixture-backed tests of the Path tab's tickets (Wave 38). Provenance: `derived` (the engine's
// rules are tested in `path/tests*.rs`; here: that the tickets pass the reads through, that the
// source choice is asked again, that a refused proxy is one refusal, and that nothing is sent until
// a button is pressed). The scripted inputs are inputs; no report is copied.
#![cfg(feature = "fixtures")]

use super::test_support_free::{api_over, wait_ticket};
use super::{Api, LiveTarget};
use crate::FixtureBackend;
use crate::live::{ProxyAnswer, ScriptedProbe};
use crate::path::{
    EndpointFacts, Labels, PathInputs, PodFacts, PortRef, Read, Sender, ServiceFacts, ServiceKind,
    ServicePort, SliceFacts, Start,
};
use kubecortex_core::{
    ContextId, Freshness, HopState, LiveCheck, LiveOutcome, LiveRefusal, LiveRow, LiveState,
    LiveVia, ObjectRef, PathVerdict, QueryError, QueryErrorKind, QueryResult, ResourceKind,
    ResultScope, Target,
};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

fn svc() -> ObjectRef {
    ObjectRef {
        context: ContextId("staging-eu".to_owned()),
        namespace: Some("payments".to_owned()),
        kind: ResourceKind::Service,
        name: "gateway".to_owned(),
    }
}

fn inputs() -> PathInputs {
    PathInputs {
        subject: svc(),
        start: Start::Service,
        service_name: "gateway".to_owned(),
        service: Read::Value(Some(ServiceFacts {
            name: "gateway".to_owned(),
            namespace: "payments".to_owned(),
            kind: ServiceKind::Pods,
            selector: Labels::new(),
            ports: vec![ServicePort {
                name: None,
                port: 80,
                target: PortRef::Number(8080),
                protocol: "TCP".to_owned(),
            }],
        })),
        slices: Read::Value(vec![SliceFacts {
            ports: vec![(None, Some(8080))],
            endpoints: vec![
                EndpointFacts {
                    ready: true,
                    pod: Some("gateway-0".to_owned()),
                },
                EndpointFacts {
                    ready: false,
                    pod: Some("gateway-1".to_owned()),
                },
            ],
        }]),
        pods: Read::Value(
            ["gateway-0", "gateway-1"]
                .iter()
                .map(|n| PodFacts {
                    name: (*n).to_owned(),
                    labels: Labels::new(),
                    named_ports: Vec::new(),
                })
                .collect(),
        ),
        policies: Read::Value(Vec::new()),
        other_policy_kinds: Read::Value(Vec::new()),
        sender: Sender::None,
        source: None,
        sources: Vec::new(),
        read_at: UNIX_EPOCH,
    }
}

fn denied(message: &str) -> QueryResult<ProxyAnswer> {
    QueryResult::Error(QueryError {
        kind: QueryErrorKind::Forbidden,
        target: Target {
            context: ContextId("staging-eu".to_owned()),
            namespace: Some("payments".to_owned()),
            kind: "Service proxy".to_owned(),
            name: Some("gateway".to_owned()),
        },
        message: message.to_owned(),
    })
}

#[test]
fn the_path_ticket_returns_the_hops_stamped_with_the_clock() {
    // derived: 1 of 2 endpoints ready is a degraded Ready pods hop (hop index 1), nothing broken.
    let backend = Arc::new(FixtureBackend::demo());
    backend.script_path(&svc(), None, inputs());
    let api = api_over(backend.clone());
    let QueryResult::Value(found) = wait_ticket(api.path(&svc(), None)) else {
        panic!("a path");
    };
    assert_eq!(found.value.verdict(), PathVerdict::DegradedAt(1));
    assert_eq!(found.scope, ResultScope::Complete);
    assert!(matches!(found.freshness, Freshness::Snapshot { .. }));
    assert_eq!(backend.proxy_calls(), 0, "reading the path sends nothing");
}

#[test]
fn a_kind_with_no_scripted_path_is_unsupported_with_a_reason_not_an_empty_path() {
    let api = api_over(Arc::new(FixtureBackend::demo()));
    assert!(matches!(
        wait_ticket(api.path(&svc(), None)),
        QueryResult::Unsupported { .. }
    ));
}

#[test]
fn a_chosen_source_is_asked_for_by_its_key() {
    let backend = Arc::new(FixtureBackend::demo());
    backend.script_path(&svc(), None, inputs());
    let mut chosen = inputs();
    chosen.slices = Read::Value(vec![SliceFacts {
        ports: vec![],
        endpoints: vec![],
    }]);
    backend.script_path(&svc(), Some("pods|checkout|app=checkout-api"), chosen);
    let api = api_over(backend);
    let QueryResult::Value(found) =
        wait_ticket(api.path(&svc(), Some("pods|checkout|app=checkout-api".to_owned())))
    else {
        panic!("a path");
    };
    assert_eq!(found.value.verdict(), PathVerdict::BrokenAt(1));
    assert_eq!(
        found.value.hops.get(1).map(|h| h.state),
        Some(HopState::Broken)
    );
}

#[test]
fn the_proxy_check_runs_only_when_asked_and_a_403_is_one_refusal_with_the_servers_words() {
    let backend = Arc::new(FixtureBackend::demo());
    backend.script_proxy(&svc(), "80", denied("services \"gateway:80\" is forbidden"));
    let api = api_over(backend.clone());
    assert_eq!(backend.proxy_calls(), 0);
    let report = wait_ticket(api.live_check(
        &svc(),
        LiveVia::ApiProxy,
        LiveTarget::Service(svc(), "80".to_owned()),
    ));
    assert_eq!(backend.proxy_calls(), 1);
    assert_eq!(report.via, LiveVia::ApiProxy);
    assert_eq!(
        report.outcome,
        LiveOutcome::Refused(LiveRefusal::ProxyForbidden {
            detail: "services \"gateway:80\" is forbidden".to_owned()
        })
    );
}

#[test]
fn the_check_from_this_computer_goes_to_the_probe_with_the_host_and_nowhere_else() {
    let rows = vec![LiveRow {
        check: LiveCheck::Dns,
        state: LiveState::Failed,
        detail: "pay.example.com: the name did not resolve".to_owned(),
        took_millis: Some(22),
    }];
    let probe = ScriptedProbe::new(LiveOutcome::Ran { rows: rows.clone() });
    let mut api: Api = api_over(Arc::new(FixtureBackend::demo()));
    api.set_live_probe(Arc::new(probe.clone()));
    assert!(
        probe.calls().is_empty(),
        "nothing is sent before the button"
    );
    let report = wait_ticket(api.live_check(
        &svc(),
        LiveVia::ThisComputer,
        LiveTarget::Host("pay.example.com".to_owned()),
    ));
    assert_eq!(probe.calls(), ["pay.example.com"]);
    assert_eq!(report.outcome, LiveOutcome::Ran { rows });
}

/// The Endpoints column of the Services list and the Path tab's "Ready pods" hop for the same
/// Service, in each demo state.
// provenance: derived. One Service has one set of endpoints; both count them by the rule of the
// EndpointSlice API reference (every entry of `endpoints` is one endpoint, ready unless `ready` is
// false). The expected pairs are counted by hand from the scripted slices: Degraded has one slice
// of three endpoints with the first ready (1 of 3), NoPods three with none ready (0 of 3), and
// edge-proxy one ready endpoint of one (1 of 1, the demo's one edge-proxy pod).
#[test]
fn the_services_list_and_the_ready_pods_hop_count_the_same_endpoints() {
    use crate::path::fixtures::{GatewayState, script_demo};
    use kubecortex_core::{Cell, KindList, NamespaceScope};
    for (state, want) in [
        (GatewayState::Degraded, (1_u32, 3_u32)),
        (GatewayState::NoPods, (0, 3)),
        (GatewayState::UnreadKind, (1, 3)),
    ] {
        let backend = FixtureBackend::demo();
        script_demo(&backend, "staging-eu", state);
        let api = api_over(Arc::new(backend));
        let watch = api.watch_kind(
            &ContextId("staging-eu".to_owned()),
            KindList::Services,
            NamespaceScope::All,
        );
        super::test_support_free::wait_until(|| {
            watch
                .latest()
                .is_some_and(|r| matches!(r.as_ref(), QueryResult::Value(_)))
        });
        let latest = watch.latest().unwrap();
        let QueryResult::Value(rows) = latest.as_ref() else {
            panic!("expected rows");
        };
        let column = KindList::Services
            .columns()
            .iter()
            .position(|c| *c == "Endpoints")
            .unwrap();
        let cell = |name: &str| {
            rows.value
                .iter()
                .find(|r| r.name == name)
                .and_then(|r| r.cells.get(column))
                .cloned()
        };
        let Some(Cell::Count { have, want: of, .. }) = cell("payments-gateway") else {
            panic!("a count cell for payments-gateway");
        };
        assert_eq!((have, of), want, "{state:?}: the list");
        let QueryResult::Value(report) = wait_ticket(api.path(&gateway(), None)) else {
            panic!("a report");
        };
        let hop = report
            .value
            .hops
            .iter()
            .find(|h| h.title == "Ready pods")
            .unwrap();
        assert!(
            hop.text
                .starts_with(&format!("{} of {} endpoints ready", want.0, want.1)),
            "{state:?}: the hop says {:?}",
            hop.text
        );
        // edge-proxy: one demo pod, one scripted endpoint.
        let Some(Cell::Count { have, want: of, .. }) = cell("edge-proxy") else {
            panic!("a count cell for edge-proxy");
        };
        assert_eq!((have, of), (1, 1), "{state:?}: edge-proxy");
    }
}

fn gateway() -> ObjectRef {
    ObjectRef {
        context: ContextId("staging-eu".to_owned()),
        namespace: Some("payments".to_owned()),
        kind: ResourceKind::Service,
        name: "payments-gateway".to_owned(),
    }
}
