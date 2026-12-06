use crate::pod_with_prefix;
use kubecortex_core::{ForwardRequest, ForwardState, ObjectRef, ResourceKind};
use kubecortex_e2e::scenario::{LEDGER, PAYMENTS, SERVICE};
use kubecortex_e2e::{Harness, WAIT, eventually, watch_rows};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

fn get(addr: SocketAddr) -> Result<String, String> {
    let mut stream =
        TcpStream::connect_timeout(&addr, Duration::from_secs(3)).map_err(|e| e.to_string())?;
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .map_err(|e| e.to_string())?;
    stream
        .write_all(b"GET / HTTP/1.0\r\n\r\n")
        .map_err(|e| e.to_string())?;
    let mut body = String::new();
    stream
        .read_to_string(&mut body)
        .map_err(|e| e.to_string())?;
    if body.is_empty() {
        Err("empty reply".to_owned())
    } else {
        Ok(body)
    }
}

fn target(h: &Harness, kind: ResourceKind, name: &str) -> ObjectRef {
    ObjectRef {
        context: h.context.clone(),
        namespace: Some(PAYMENTS.to_owned()),
        kind,
        name: name.to_owned(),
    }
}

#[test]
fn a_service_forward_reaches_the_ledger_pod_and_stops_when_asked() {
    // derived: payments-api (port 8080) selects app=payments-ledger; that pod's container answers
    // every request with `HTTP/1.1 200 OK` and the body `e2e-canary-http` (the printf in
    // 10-payments.yaml). The forward listens on 127.0.0.1 only and names the pod it chose.
    let h = Harness::connect();
    let forward = h
        .api
        .start_forward(ForwardRequest {
            target: target(&h, ResourceKind::Service, SERVICE),
            remote_port: 8080,
            local_port: None,
        })
        .expect("forward");
    let (local, pod) = eventually("the forward to be active", WAIT, || match forward.state() {
        ForwardState::Active { local, pod } => Ok((local, pod)),
        other => Err(format!("{other:?}")),
    });
    assert!(local.ip().is_loopback(), "{local}");
    assert!(pod.starts_with(LEDGER), "{pod}");
    let reply = eventually("an HTTP answer through the forward", WAIT, || get(local));
    assert!(reply.starts_with("HTTP/1.1 200 OK"), "{reply}");
    assert!(reply.ends_with("e2e-canary-http\n"), "{reply:?}");
    assert_eq!(forward.url(), Some(format!("http://{local}")));

    forward.stop();
    eventually("the forward to stop", WAIT, || match forward.state() {
        ForwardState::Stopped => Ok(()),
        other => Err(format!("{other:?}")),
    });
    // stop() aborts the task, which drops the listener when the runtime next polls it, so the port
    // closes shortly after the state flips (observed: not at the same instant).
    eventually(
        "the port to close",
        WAIT,
        || match TcpStream::connect_timeout(&local, Duration::from_secs(2)) {
            Ok(_) => Err("still accepting".to_owned()),
            Err(_) => Ok(()),
        },
    );
}

#[test]
fn a_pod_forward_reaches_the_same_server() {
    // derived: as above, aimed at the pod directly.
    let h = Harness::connect();
    let watch = h.api.watch_pods(&h.context, Harness::ns(PAYMENTS));
    let rows = watch_rows(&watch, "ledger ready", |rows| {
        pod_with_prefix(rows, LEDGER).is_some_and(|p| p.ready.ready == 1)
    });
    let pod = pod_with_prefix(&rows, LEDGER).expect("ledger").name.clone();
    let forward = h
        .api
        .start_forward(ForwardRequest {
            target: target(&h, ResourceKind::Pod, &pod),
            remote_port: 8080,
            local_port: None,
        })
        .expect("forward");
    let local = eventually("active", WAIT, || match forward.state() {
        ForwardState::Active { local, .. } => Ok(local),
        other => Err(format!("{other:?}")),
    });
    let reply = eventually("an answer", WAIT, || get(local));
    assert!(reply.ends_with("e2e-canary-http\n"), "{reply:?}");
}

#[test]
fn a_service_with_no_ready_pod_is_never_shown_as_active() {
    // derived: payments-void selects app=payments-gateway, whose only pod crash-loops and is never
    // ready, so the service has no ready endpoint. The forward must not claim to be Active (rule
    // A1); Failed or Reconnecting, with a reason, are both truthful.
    let h = Harness::connect();
    let forward = h
        .api
        .start_forward(ForwardRequest {
            target: target(&h, ResourceKind::Service, "payments-void"),
            remote_port: 8080,
            local_port: None,
        })
        .expect("forward");
    let state = eventually("a state other than Starting", WAIT, || {
        match forward.state() {
            ForwardState::Starting => Err("Starting".to_owned()),
            other => Ok(other),
        }
    });
    match state {
        ForwardState::Failed(error) => assert!(!error.message.is_empty()),
        ForwardState::Reconnecting { reason } => assert!(!reason.is_empty()),
        other @ (ForwardState::Active { .. } | ForwardState::Stopped | ForwardState::Starting) => {
            panic!("a service with no ready pod is {other:?}")
        }
    }
}
