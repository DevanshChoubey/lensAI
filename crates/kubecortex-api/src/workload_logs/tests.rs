//! provenance: derived from the approved Wave 24 mock (rows L1 to L3), rule A1 (what is missing
//! is said) and the Kubernetes API reference for `pods/log` with `timestamps=true`: each line
//! starts with an RFC 3339 time and a space.
use super::*;
use crate::{FixtureBackend, LogStep};
use kubecortex_core::{ContextId, ResourceKind};

fn pod(name: &str, age: u64, containers: usize) -> LogPod {
    LogPod {
        name: name.into(),
        created: SystemTime::UNIX_EPOCH.checked_add(Duration::from_hours(1000 - age)),
        containers: (0..containers)
            .map(|n| PodContainer {
                name: format!("c{n}"),
                running: true,
            })
            .collect(),
    }
}

#[test]
fn a_line_starts_with_the_time_the_node_gave_it() {
    let at = SystemTime::UNIX_EPOCH + Duration::from_millis(1_000_250);
    assert_eq!(
        split_time("1970-01-01T00:16:40.250Z hello you"),
        (Some(at), "hello you")
    );
    assert_eq!(split_time("1970-01-01T00:16:40.250Z"), (Some(at), ""));
    assert_eq!(split_time("1970-01-01T00:16:40.250Z "), (Some(at), ""));
    assert_eq!(split_time("unable to read"), (None, "unable to read"));
}

#[test]
fn the_newest_pods_come_first_and_the_limit_holds() {
    let mut pods = vec![pod("old", 9, 15), pod("new-b", 1, 2), pod("new-a", 1, 18)];
    let all = choose(&mut pods, None);
    assert_eq!(all.len(), MAX_LOG_CONTAINERS);
    let count = |name: &str| all.iter().filter(|(p, _)| p == name).count();
    assert_eq!((count("new-a"), count("new-b"), count("old")), (18, 2, 0));
    let pick = BTreeSet::from(["old".to_owned()]);
    let picked = choose(&mut pods, Some(&pick));
    assert!(picked.len() == 15 && picked.iter().all(|(p, _)| p == "old"));
}

fn workload(name: &str) -> ObjectRef {
    ObjectRef {
        context: ContextId("staging-eu".into()),
        namespace: Some("checkout".into()),
        kind: ResourceKind::Deployment,
        name: name.into(),
    }
}

fn start(backend: FixtureBackend, name: &str) -> WorkloadLogs {
    let handle = tokio::runtime::Handle::current();
    let repaint: Repaint = Arc::new(|| {});
    WorkloadLogs::start(
        Some(&handle),
        Arc::new(backend),
        repaint,
        workload(name),
        None,
    )
}

/// `(pod's last part, container, text)` of every merged line.
fn lines(logs: &WorkloadLogs) -> Vec<(String, String, String)> {
    let sources = logs.status().sources;
    let (lines, dropped) = logs.stream.lines_after(0);
    assert_eq!(dropped, 0);
    lines
        .iter()
        .map(|l| {
            let source = &sources[usize::from(l.from.unwrap().source)];
            let end = source.pod.rsplit('-').next().unwrap().to_owned();
            (end, source.container.clone(), l.text.clone())
        })
        .collect()
}

#[tokio::test(start_paused = true)]
async fn the_lines_of_every_container_come_in_time_order() {
    let script = |texts: &[&str]| texts.iter().map(|t| LogStep::Line((*t).into())).collect();
    let backend = FixtureBackend::demo_with(|s| {
        s.ops.container_logs.clear();
        for (pod, container, texts) in [
            ("2xkqp", "api", &["a1", "a2"][..]),
            ("2xkqp", "proxy", &["b1"][..]),
            ("9wq4m", "api", &["c1", "c2", "c3"][..]),
            ("9wq4m", "proxy", &[][..]),
        ] {
            let pod = format!("checkout-api-7d9f8c6b5-{pod}");
            let key = ("checkout".into(), pod, container.into());
            s.ops.container_logs.insert(key, script(texts));
        }
    });
    let logs = start(backend, "checkout-api");
    tokio::time::sleep(Duration::from_secs(3)).await;
    // The fixture stamps the first line of every container with the same second.
    let texts: Vec<String> = lines(&logs).into_iter().map(|(_, _, text)| text).collect();
    assert_eq!(texts, ["a1", "b1", "c1", "a2", "c2", "c3"]);
    let first = lines(&logs).remove(2);
    assert_eq!(first, ("9wq4m".into(), "api".into(), "c1".into()));
    let status = logs.status();
    assert_eq!(
        (status.containers, status.reading, status.pods.len()),
        (4, 4, 2)
    );
    assert_eq!(status.failing(), None);
    assert_eq!(logs.stream.state(), StreamState::Open);
}

#[tokio::test(start_paused = true)]
async fn a_container_that_cannot_be_read_is_named_and_the_others_go_on() {
    let backend = FixtureBackend::demo_with(|s| {
        let pod = "checkout-api-7d9f8c6b5-9wq4m".to_owned();
        let key = ("checkout".to_owned(), pod, "api".to_owned());
        let fail = LogStep::Fail(QueryErrorKind::ConnectionFailed, "no answer".into());
        s.ops.container_logs.insert(key, vec![fail]);
    });
    let logs = start(backend, "checkout-api");
    tokio::time::sleep(Duration::from_secs(3)).await;
    let status = logs.status();
    let (source, error) = status.failing().unwrap();
    assert_eq!(
        (source.container.as_str(), error.message.as_str()),
        ("api", "no answer")
    );
    assert!(lines(&logs).len() > 3);
    assert_eq!(status.no_access(), None);
}

#[tokio::test(start_paused = true)]
async fn no_pods_and_no_access_are_told_apart() {
    let none = start(FixtureBackend::demo_with(|_| {}), "scaled-to-nothing");
    tokio::time::sleep(Duration::from_secs(2)).await;
    let status = none.status();
    assert!(status.found && status.pods.is_empty() && status.no_access().is_none());
    let refused = start(
        FixtureBackend::demo_with(|s| {
            for steps in s.ops.container_logs.values_mut() {
                *steps = vec![LogStep::Fail(QueryErrorKind::Forbidden, "pods/log".into())];
            }
        }),
        "checkout-api",
    );
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(refused.status().no_access().unwrap().message, "pods/log");
}

#[tokio::test(start_paused = true)]
async fn a_stream_that_is_opened_again_repeats_nothing() {
    // The script plays from its start each time, as a new request with the same tail does.
    let backend = FixtureBackend::demo_with(|s| {
        s.ops.container_logs.clear();
        let steps = vec![LogStep::Line("once".into()), LogStep::End];
        for pod in ["2xkqp", "9wq4m"] {
            let pod = format!("checkout-api-7d9f8c6b5-{pod}");
            s.logs.insert(("checkout".into(), pod), steps.clone());
        }
    });
    let logs = start(backend, "checkout-api");
    tokio::time::sleep(Duration::from_secs(35)).await;
    let texts = lines(&logs);
    assert_eq!(texts.len(), 4, "one per container: {texts:?}");
}
