use crate::pod_with_prefix;
use kubecortex_api::{LogRequest, ProblemSources};
use kubecortex_core::{
    EventType, NamespaceScope, PodPhase, ProblemKind, QueryResult, ResourceKind, StreamState,
};
use kubecortex_e2e::scenario::{GATEWAY, GATEWAY_LOG, LEDGER, NODE, PAYMENTS, PENDING_BIG, PULL_FAIL};
use kubecortex_e2e::{Harness, WAIT, eventually, watch_rows};

#[test]
fn pods_show_crash_pull_pending_and_healthy_states() {
    // derived: 10-payments.yaml. payments-gateway exits 1 at once, so kubectl's STATUS column
    // becomes CrashLoopBackOff after the first restart (Kubernetes docs, "Pod lifecycle",
    // restart policy Always with exponential back-off). pull-fail names a tag on
    // registry.example.com that cannot exist: ErrImagePull then ImagePullBackOff, phase Pending.
    // pending-big requests 512 CPUs: unscheduled, so phase Pending, no node. payments-ledger
    // runs `nc` forever with an exec readiness probe: Running 1/1 on the one node.
    let h = Harness::connect();
    let watch = h.api.watch_pods(&h.context, Harness::ns(PAYMENTS));
    let rows = watch_rows(&watch, "all four pod states", |rows| {
        pod_with_prefix(rows, GATEWAY).is_some_and(|p| p.status == "CrashLoopBackOff")
            && pod_with_prefix(rows, PULL_FAIL).is_some_and(|p| p.status == "ImagePullBackOff")
            && pod_with_prefix(rows, LEDGER)
                .is_some_and(|p| p.status == "Running" && p.ready.ready == 1)
            && pod_with_prefix(rows, PENDING_BIG).is_some()
    });
    let gateway = pod_with_prefix(&rows, GATEWAY).expect("gateway");
    assert_eq!(gateway.phase, PodPhase::Running);
    assert_eq!((gateway.ready.ready, gateway.ready.total), (0, 1));
    assert!(gateway.restarts >= 1, "{gateway:?}");
    assert_eq!(gateway.node.as_deref(), Some(NODE));

    let pull = pod_with_prefix(&rows, PULL_FAIL).expect("pull-fail");
    assert_eq!(pull.phase, PodPhase::Pending);
    assert_eq!(pull.restarts, 0);

    let pending = pod_with_prefix(&rows, PENDING_BIG).expect("pending-big");
    assert_eq!(pending.phase, PodPhase::Pending);
    assert_eq!(pending.status, "Pending");
    assert_eq!(pending.node, None);

    let ledger = pod_with_prefix(&rows, LEDGER).expect("ledger");
    assert_eq!(ledger.phase, PodPhase::Running);
    assert_eq!((ledger.ready.ready, ledger.ready.total), (1, 1));
    assert_eq!(ledger.node.as_deref(), Some(NODE));
}

#[test]
fn deployments_show_one_failing_and_one_healthy() {
    // derived: 10-payments.yaml: both deployments ask for 1 replica of alpine:3.22. The gateway
    // pod never becomes ready; the ledger pod does.
    let h = Harness::connect();
    let watch = h.api.watch_deployments(&h.context, Harness::ns(PAYMENTS));
    let rows = watch_rows(&watch, "ledger ready", |rows| {
        rows.iter().any(|d| d.name == LEDGER && d.ready == 1)
    });
    let ledger = rows.iter().find(|d| d.name == LEDGER).expect("ledger");
    assert_eq!((ledger.desired, ledger.ready, ledger.available), (1, 1, 1));
    assert_eq!(ledger.images, vec!["alpine:3.22".to_owned()]);
    let gateway = rows.iter().find(|d| d.name == GATEWAY).expect("gateway");
    assert_eq!(
        (gateway.desired, gateway.ready, gateway.available),
        (1, 0, 0)
    );
    assert_eq!(gateway.images, vec!["alpine:3.22".to_owned()]);
}

#[test]
fn events_explain_the_unschedulable_the_pull_failure_and_the_back_off() {
    // derived: Kubernetes emits FailedScheduling (Warning, "... Insufficient cpu ...") for a pod
    // no node can fit, a Warning "Failed" ("Failed to pull image ...") for an image that cannot be
    // pulled, and a Warning BackOff ("Back-off restarting failed container") for a crash loop
    // (Kubernetes docs, "Debug Pods"). observed (kubectl get events, kind v1.30.0, 2026-11-29):
    // the image-pull "BackOff" event ("Back-off pulling image") is type Normal, not Warning, so
    // the pull failure is asserted through the Warning "Failed" event, not through BackOff.
    let h = Harness::connect();
    let watch = h.api.watch_events(&h.context, Harness::ns(PAYMENTS), None);
    let rows = watch_rows(&watch, "the three warning families", |rows| {
        let about = |name: &str, reason: &str| {
            rows.iter().any(|e| {
                e.involved.1.starts_with(name)
                    && e.reason == reason
                    && e.event_type == EventType::Warning
            })
        };
        about(PENDING_BIG, "FailedScheduling")
            && about(PULL_FAIL, "Failed")
            && about(GATEWAY, "BackOff")
    });
    let scheduling = rows
        .iter()
        .find(|e| e.involved.1 == PENDING_BIG && e.reason == "FailedScheduling")
        .expect("scheduling");
    assert_eq!(scheduling.involved.0, "Pod");
    assert!(
        scheduling.message.contains("Insufficient cpu"),
        "{}",
        scheduling.message
    );
    // observed (kindest/node:v1.30.0, 2026-11-30): the kubelet emits two Warning `Failed` events
    // for a pull failure, "Failed to pull image ..." and "Error: ImagePullBackOff", in either
    // order; the one that names the image is the pull failure this test is about.
    let pulls: Vec<&str> = rows
        .iter()
        .filter(|e| {
            e.involved.1 == PULL_FAIL && e.reason == "Failed" && e.event_type == EventType::Warning
        })
        .map(|e| e.message.as_str())
        .collect();
    assert!(
        pulls
            .iter()
            .any(|m| m.contains("registry.example.com/payments/gateway:does-not-exist")),
        "{pulls:?}"
    );
    let normal = rows
        .iter()
        .any(|e| e.event_type == EventType::Normal && e.reason == "Scheduled");
    assert!(normal, "the healthy pods were Scheduled");
}

#[test]
fn events_can_be_narrowed_to_one_object() {
    // derived: an events watch asked for one involved object returns only events about it.
    let h = Harness::connect();
    let target = kubecortex_core::ObjectRef {
        context: h.context.clone(),
        namespace: Some(PAYMENTS.to_owned()),
        kind: ResourceKind::Pod,
        name: PENDING_BIG.to_owned(),
    };
    let watch = h
        .api
        .watch_events(&h.context, Harness::ns(PAYMENTS), Some(target));
    let rows = watch_rows(&watch, "events for pending-big", |rows| !rows.is_empty());
    assert!(rows.iter().all(|e| e.involved.1 == PENDING_BIG), "{rows:?}");
}

#[test]
fn logs_of_the_crashing_container_hold_exactly_its_one_line_current_and_previous() {
    // derived: the gateway command is `echo '<GATEWAY_LOG>'; exit 1`, so every run of the
    // container writes that one line and nothing else; the previous (terminated) instance
    // therefore holds the same single line.
    let h = Harness::connect();
    let watch = h.api.watch_pods(&h.context, Harness::ns(PAYMENTS));
    let rows = watch_rows(&watch, "gateway restarted once", |rows| {
        pod_with_prefix(rows, GATEWAY).is_some_and(|p| p.restarts >= 1)
    });
    let pod = pod_with_prefix(&rows, GATEWAY)
        .expect("gateway")
        .name
        .clone();
    for previous in [true, false] {
        // observed (kind v1.30.0, 2026-11-29): in the instant a crash-looping container is being
        // replaced, the kubelet answers the log request with the one line "unable to retrieve
        // container logs for containerd://<id>" instead of the container's output. That is a
        // kubelet answer, not lens's, so each attempt opens a fresh stream and the check is that
        // a settled attempt shows exactly the container's own line.
        let lines = eventually("exactly the container's own line", WAIT, || {
            let stream = h.api.stream_logs(LogRequest {
                context: h.context.clone(),
                namespace: PAYMENTS.to_owned(),
                pod: pod.clone(),
                container: Some("gateway".to_owned()),
                previous,
                tail_lines: None,
            });
            eventually("the stream to end", WAIT, || match stream.state() {
                StreamState::Ended => Ok(()),
                StreamState::Failed(error) => Err(format!("failed: {}", error.message)),
                other => Err(format!("{other:?}")),
            });
            let (lines, _next) = stream.lines_after(0);
            let texts: Vec<String> = lines.iter().map(|l| l.text.clone()).collect();
            if texts == [GATEWAY_LOG.to_owned()] && lines[0].seq == 1 {
                Ok(lines)
            } else {
                Err(format!("previous={previous}: {texts:?}"))
            }
        });
        assert_eq!(lines.len(), 1);
    }
}

#[test]
fn logs_of_the_ledger_follow_a_running_container() {
    // derived: the ledger command's first output is `payments-ledger: listening on 8080`.
    let h = Harness::connect();
    let watch = h.api.watch_pods(&h.context, Harness::ns(PAYMENTS));
    let rows = watch_rows(&watch, "ledger running", |rows| {
        pod_with_prefix(rows, LEDGER).is_some_and(|p| p.status == "Running")
    });
    let pod = pod_with_prefix(&rows, LEDGER).expect("ledger").name.clone();
    let stream = h.api.stream_logs(LogRequest {
        context: h.context.clone(),
        namespace: PAYMENTS.to_owned(),
        pod,
        container: None,
        previous: false,
        tail_lines: Some(10),
    });
    let lines = eventually("the first line", WAIT, || {
        let (lines, _) = stream.lines_after(0);
        if lines.is_empty() {
            Err(format!("{:?}", stream.state()))
        } else {
            Ok(lines)
        }
    });
    assert_eq!(lines[0].text, "payments-ledger: listening on 8080");
    assert_eq!(
        stream.state(),
        StreamState::Open,
        "a running container's stream stays open"
    );
}

#[test]
fn problems_lists_the_crash_loop_and_the_image_pull_and_not_the_healthy_pods() {
    // derived: kubecortex-core's problem rules (CrashLoop for a CrashLoopBackOff pod, ImagePull for
    // ErrImagePull/ImagePullBackOff, Pending with the scheduler's own message as soon as a
    // FailedScheduling event exists, or after PENDING_GRACE without one; the rule is stated in
    // kubecortex-core's `a_fresh_unscheduled_pod_is_not_a_problem_until_the_grace_or_an_event`)
    // applied to the states the manifests produce. The ledger and scratch pods are healthy and
    // must not appear. observed (2026-11-29): a crash-looping pod's STATUS alternates between
    // "Error" and "CrashLoopBackOff", so the test waits for the CrashLoopBackOff instant.
    let h = Harness::connect();
    let scope = NamespaceScope::All;
    let pods = h.api.watch_pods(&h.context, scope.clone());
    let deployments = h.api.watch_deployments(&h.context, scope.clone());
    let nodes = h.api.watch_nodes(&h.context);
    let events = h.api.watch_events(&h.context, scope.clone(), None);
    let problems = eventually("crash loop and image pull problems", WAIT, || {
        let sources = ProblemSources {
            pods: Some((&pods, &scope)),
            deployments: Some((&deployments, &scope)),
            nodes: Some(&nodes),
            events: Some(&events),
        };
        match h.api.problems(&h.context, &sources) {
            Some(QueryResult::Value(snapshot))
                if snapshot.value.iter().any(|p| {
                    p.kind == ProblemKind::CrashLoop && p.object.name.starts_with(GATEWAY)
                }) && snapshot
                    .value
                    .iter()
                    .any(|p| p.kind == ProblemKind::ImagePull) =>
            {
                Ok(snapshot.value)
            }
            other => Err(format!("{other:?}")),
        }
    });
    let named = |kind: &ProblemKind, prefix: &str| {
        problems
            .iter()
            .any(|p| &p.kind == kind && p.object.name.starts_with(prefix))
    };
    assert!(named(&ProblemKind::CrashLoop, GATEWAY), "{problems:?}");
    assert!(named(&ProblemKind::ImagePull, PULL_FAIL), "{problems:?}");
    for healthy in [LEDGER, "scratch-"] {
        assert!(
            !problems
                .iter()
                .any(|p| p.object.name.starts_with(healthy) && p.object.kind == ResourceKind::Pod),
            "{healthy} is healthy: {problems:?}"
        );
    }
    // pending-big asks for 512 CPUs: the scheduler's FailedScheduling event exists, so the
    // problem is reported at once, with the scheduler's words and a `since`.
    let pending = problems
        .iter()
        .find(|p| p.object.name == PENDING_BIG)
        .unwrap_or_else(|| panic!("pending-big is not reported: {problems:?}"));
    match &pending.kind {
        ProblemKind::Pending {
            reason: Some(reason),
        } => {
            assert!(reason.contains("Insufficient cpu"), "{reason}");
        }
        other => panic!("{other:?}"),
    }
    assert!(pending.since.is_some());
}
