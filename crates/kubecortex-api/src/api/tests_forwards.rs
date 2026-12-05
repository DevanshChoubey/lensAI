//! Port forwards through `Api` over the fixture backend (rules A2, D3, D4, D6).
//!
//! Provenance: observed in `design/mock/index.html` (`FORWARDS`: svc/checkout-api checkout
//! 127.0.0.1:8080 remote 80 active, pod/fraud-score-0 payments 9100:9100 active,
//! svc/metrics-relay monitoring 9090:9090 reconnecting) or derived from the plan's rules: a forward
//! binds 127.0.0.1 only, a busy port is a failure and never another port, at most 64 connections,
//! stopping closes the listener. Tests never bind the mock's fixed ports; they let the system pick.
#![cfg(feature = "fixtures")]

use super::test_support::{api_over_fixture, ctx};
use super::test_support_free::wait_until;
use crate::{Api, FixtureBackend, MAX_FORWARD_CONNECTIONS};
use kubecortex_core::{ForwardRequest, ForwardState, ObjectRef, ResourceKind};
use std::io::Read;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::Ordering;
use std::time::Duration;

fn service(namespace: &str, name: &str) -> ObjectRef {
    ObjectRef {
        context: ctx("staging-eu"),
        namespace: Some(namespace.to_owned()),
        kind: ResourceKind::Service,
        name: name.to_owned(),
    }
}

fn request(target: ObjectRef, local_port: Option<u16>) -> ForwardRequest {
    ForwardRequest {
        target,
        remote_port: 80,
        local_port,
    }
}

fn fast(api: &mut Api) {
    api.set_forward_recheck(Duration::from_millis(10));
}

#[test]
fn a_forward_listens_on_loopback_only_and_stop_closes_it() {
    let (mut api, _spy) = api_over_fixture(FixtureBackend::demo());
    fast(&mut api);
    let forward = api
        .start_forward(request(service("checkout", "checkout-api"), None))
        .unwrap();
    assert_eq!(forward.state(), ForwardState::Starting);
    wait_until(|| matches!(forward.state(), ForwardState::Active { .. }));
    let ForwardState::Active { local, pod } = forward.state() else {
        panic!("expected Active");
    };
    assert_eq!(local.ip(), Ipv4Addr::LOCALHOST);
    assert_eq!(pod, "checkout-api-7d9f8c6b5-2xkqp");
    assert_eq!(
        forward.url(),
        Some(format!("http://127.0.0.1:{}", local.port()))
    );
    assert_eq!(api.forwards().len(), 1);
    assert!(TcpStream::connect(local).is_ok());

    api.stop_forward(forward.id());
    assert_eq!(forward.state(), ForwardState::Stopped);
    wait_until(|| TcpStream::connect(local).is_err());
    // Stopped stays listed until forgotten.
    assert_eq!(api.forwards()[0].state, ForwardState::Stopped);
    api.forget_forward(forward.id());
    assert_eq!(api.forwards().len(), 0);
}

#[test]
fn stopped_is_only_shown_once_the_listener_is_closed() {
    // derived: rule A1/A2 (a state is never shown ahead of the fact). `Stopped` says the port is
    // free, so the moment `stop()` returns, a connect to the old address must be refused. The
    // listener is owned by the forward's task, which `abort` only schedules for dropping, so a
    // `Stopped` set before that leaves a window in which the port still accepts. Repeated so a
    // lucky schedule does not hide it.
    for round in 0..25 {
        let (mut api, _spy) = api_over_fixture(FixtureBackend::demo());
        fast(&mut api);
        let forward = api
            .start_forward(request(service("checkout", "checkout-api"), None))
            .unwrap();
        wait_until(|| matches!(forward.state(), ForwardState::Active { .. }));
        let ForwardState::Active { local, .. } = forward.state() else {
            panic!("expected Active");
        };
        forward.stop();
        assert_eq!(forward.state(), ForwardState::Stopped, "round {round}");
        assert!(
            TcpStream::connect(local).is_err(),
            "round {round}: Stopped was shown while {local} still accepted a connection"
        );
    }
}

#[test]
fn a_service_with_no_ready_pod_is_reconnecting_the_mocks_state() {
    let (mut api, _spy) = api_over_fixture(FixtureBackend::demo());
    fast(&mut api);
    let forward = api
        .start_forward(request(service("monitoring", "metrics-relay"), None))
        .unwrap();
    wait_until(|| matches!(forward.state(), ForwardState::Reconnecting { .. }));
    assert_eq!(forward.state().label(), "Reconnecting, no ready pod");
}

#[test]
fn a_busy_port_fails_and_never_falls_back_to_another() {
    let (mut api, _spy) = api_over_fixture(FixtureBackend::demo());
    fast(&mut api);
    let held = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = held.local_addr().unwrap().port();
    let forward = api
        .start_forward(request(service("checkout", "checkout-api"), Some(port)))
        .unwrap();
    wait_until(|| matches!(forward.state(), ForwardState::Failed(_)));
    let ForwardState::Failed(error) = forward.state() else {
        panic!("expected Failed");
    };
    assert!(
        error.message.contains("could not listen"),
        "{}",
        error.message
    );
}

#[test]
fn requests_that_cannot_work_are_refused_before_anything_is_bound() {
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    let node = ObjectRef {
        kind: ResourceKind::Node,
        namespace: None,
        ..service("x", "n1")
    };
    assert!(api.start_forward(request(node, None)).is_err());
    let zero = ForwardRequest {
        remote_port: 0,
        ..request(service("checkout", "checkout-api"), None)
    };
    assert!(api.start_forward(zero).is_err());
    let local_zero = request(service("checkout", "checkout-api"), Some(0));
    assert!(api.start_forward(local_zero).is_err());
    assert_eq!(api.forwards().len(), 0);
}

#[test]
fn at_most_the_cap_of_connections_are_carried_and_the_rest_are_closed() {
    let (mut api, spy) = api_over_fixture(FixtureBackend::demo());
    fast(&mut api);
    let forward = api
        .start_forward(request(service("checkout", "checkout-api"), None))
        .unwrap();
    wait_until(|| matches!(forward.state(), ForwardState::Active { .. }));
    let ForwardState::Active { local, .. } = forward.state() else {
        panic!("expected Active");
    };
    let streams: Vec<TcpStream> = (0..MAX_FORWARD_CONNECTIONS + 6)
        .map(|_| TcpStream::connect(local).unwrap())
        .collect();
    wait_until(|| spy.wave5.port_forwards.load(Ordering::SeqCst) == MAX_FORWARD_CONNECTIONS);
    for stream in &streams {
        stream.set_nonblocking(true).unwrap();
    }
    let closed = || {
        streams
            .iter()
            .filter(|stream| {
                let mut byte = [0_u8; 1];
                match (&**stream).read(&mut byte) {
                    Ok(0) => true,
                    Ok(_) => false,
                    Err(error) => error.kind() != std::io::ErrorKind::WouldBlock,
                }
            })
            .count()
    };
    wait_until(|| closed() == 6);
    assert_eq!(
        closed(),
        6,
        "the connections over the cap are closed, not queued"
    );
    assert_eq!(
        spy.wave5.port_forwards.load(Ordering::SeqCst),
        MAX_FORWARD_CONNECTIONS
    );
}

#[test]
fn dropping_the_api_stops_every_forward() {
    let (mut api, _spy) = api_over_fixture(FixtureBackend::demo());
    fast(&mut api);
    let forward = api
        .start_forward(request(service("checkout", "checkout-api"), None))
        .unwrap();
    wait_until(|| matches!(forward.state(), ForwardState::Active { .. }));
    let ForwardState::Active { local, .. } = forward.state() else {
        panic!("expected Active");
    };
    drop(api);
    assert_eq!(forward.state(), ForwardState::Stopped);
    wait_until(|| TcpStream::connect(local).is_err());
}

#[test]
fn scripted_forwards_show_the_mocks_rows_without_binding_ports() {
    // provenance: observed in the mock's FORWARDS: three rows, the last one reconnecting after
    // "pod restarted"; ages 12m, 4m and 1h.
    let (api, _spy) = api_over_fixture(FixtureBackend::demo());
    let target = |kind, ns: &str, name: &str| ObjectRef {
        kind,
        ..service(ns, name)
    };
    let local = |port| std::net::SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    api.add_scripted_forward(
        request(service("checkout", "checkout-api"), Some(8080)),
        ForwardState::Active {
            local: local(8080),
            pod: "checkout-api-7d9f8c6b5-2xkqp".to_owned(),
        },
        Duration::from_mins(12),
    );
    api.add_scripted_forward(
        ForwardRequest {
            remote_port: 9100,
            ..request(
                target(ResourceKind::Pod, "payments", "fraud-score-0"),
                Some(9100),
            )
        },
        ForwardState::Active {
            local: local(9100),
            pod: "fraud-score-0".to_owned(),
        },
        Duration::from_mins(4),
    );
    api.add_scripted_forward(
        request(service("monitoring", "metrics-relay"), Some(9090)),
        ForwardState::Reconnecting {
            reason: "pod restarted".to_owned(),
        },
        Duration::from_hours(1),
    );
    let rows = api.forwards();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].target_label(), "svc/checkout-api");
    assert_eq!(rows[1].target_label(), "pod/fraud-score-0");
    assert_eq!(rows[2].state.label(), "Reconnecting, pod restarted");
    assert_eq!(rows[0].url().as_deref(), Some("http://127.0.0.1:8080"));
}

#[test]
fn a_service_port_is_carried_to_the_pods_target_port_not_itself() {
    // provenance: derived from the Kubernetes Service rules (`port` is what clients use,
    // `targetPort` the pod's port), with the fixture's checkout-api mapping 80 -> 8080 (the
    // mock's svc/checkout-api, remote 80).
    let (mut api, spy) = api_over_fixture(FixtureBackend::demo());
    fast(&mut api);
    let forward = api
        .start_forward(request(service("checkout", "checkout-api"), None))
        .unwrap();
    wait_until(|| matches!(forward.state(), ForwardState::Active { .. }));
    let ForwardState::Active { local, .. } = forward.state() else {
        panic!("expected Active");
    };
    let _client = TcpStream::connect(local).unwrap();
    wait_until(|| spy.wave5.port_forwards.load(Ordering::SeqCst) == 1);
    assert_eq!(spy.wave5.last_forward_port.load(Ordering::SeqCst), 8080);
}

#[test]
fn a_port_the_service_lacks_is_reported_and_never_guessed() {
    // provenance: derived from the rule that a Service port that is not on the Service is an
    // error naming the Service's ports (fixture checkout-api has only port 80).
    let (mut api, spy) = api_over_fixture(FixtureBackend::demo());
    fast(&mut api);
    let wrong = ForwardRequest {
        remote_port: 8080,
        ..request(service("checkout", "checkout-api"), None)
    };
    let forward = api.start_forward(wrong).unwrap();
    // Changed from `Reconnecting` (task U's "no permanent kind fits"): a Service port the
    // Service does not have never works on a retry, so it is `Failed` with the `Unsupported`
    // kind (rule A1). The message is as it was.
    wait_until(|| matches!(forward.state(), ForwardState::Failed(_)));
    let ForwardState::Failed(error) = forward.state() else {
        panic!("expected Failed");
    };
    assert_eq!(error.kind, kubecortex_core::QueryErrorKind::Unsupported);
    assert_eq!(
        error.message,
        "service checkout-api has no port 8080; its ports are: 80"
    );
    assert_eq!(forward.state().label(), "Not supported");
    assert_eq!(spy.wave5.port_forwards.load(Ordering::SeqCst), 0);
}

#[test]
fn a_forward_that_loses_its_pod_keeps_the_address_it_listens_on() {
    // provenance: observed in design/mock/index.html FORWARDS: the reconnecting forward still
    // shows its Local address (127.0.0.1:9090); the plan: it "keeps its local port". The OS picks
    // the port here, so the test compares with the address it listened on.
    let (mut api, _spy) = api_over_fixture(FixtureBackend::demo());
    fast(&mut api);
    let forward = api
        .start_forward(request(service("monitoring", "metrics-relay"), None))
        .unwrap();
    wait_until(|| matches!(forward.state(), ForwardState::Reconnecting { .. }));
    let row = &api.forwards()[0];
    let local = row
        .local()
        .expect("a reconnecting forward holds its address");
    assert_eq!(local.ip(), Ipv4Addr::LOCALHOST);
    assert!(
        TcpStream::connect(local).is_ok(),
        "the listener is still open"
    );
    assert_eq!(row.url(), None);
}
