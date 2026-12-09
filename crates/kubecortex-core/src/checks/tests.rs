//! Provenance: `observed` 2026-12-10 from the Kubernetes pages named in the module header: Pod Security
//! Standards (restricted: `allowPrivilegeEscalation` must be false; `runAsNonRoot` must be true on the
//! pod or the container, `runAsUser` must not be 0; baseline: host namespaces, hostPath, privileged
//! must be unset or false), the images page (no tag means `latest`; digests are immutable), the PDB
//! API reference (null selector selects no pods; empty selector selects all pods in the namespace),
//! the labels page (`notin` also selects resources without the key). Every expectation is worked by
//! hand from those statements.

use super::*;

fn id(kind: CheckedKind, name: &str) -> WorkloadId {
    WorkloadId {
        kind,
        namespace: "shop".to_owned(),
        name: name.to_owned(),
    }
}

fn good_container(name: &str) -> ContainerFacts {
    ContainerFacts {
        name: name.to_owned(),
        init: false,
        image: "registry.example.com/web:1.2.3".to_owned(),
        has_readiness_probe: true,
        has_memory_limit: true,
        has_cpu_request: true,
        has_memory_request: true,
        run_as_non_root: Some(true),
        run_as_user: Some(1000),
        allow_privilege_escalation: Some(false),
        privileged: Some(false),
    }
}

fn workload(name: &str) -> WorkloadFacts {
    WorkloadFacts {
        id: id(CheckedKind::Deployment, name),
        replicas: Some(3),
        labels: [("app".to_owned(), name.to_owned())].into(),
        pod_run_as_non_root: None,
        pod_run_as_user: None,
        host_network: false,
        host_pid: false,
        host_ipc: false,
        host_path: false,
        containers: vec![good_container("app")],
    }
}

fn budget(sel: Option<LabelSelector>) -> BudgetSelector {
    BudgetSelector {
        namespace: "shop".to_owned(),
        name: "b".to_owned(),
        selector: sel,
    }
}

fn app_selector(name: &str) -> LabelSelector {
    LabelSelector {
        labels: [("app".to_owned(), name.to_owned())].into(),
        expressions: Vec::new(),
    }
}

fn run(workloads: Vec<WorkloadFacts>, budgets: Vec<BudgetSelector>) -> CheckReport {
    run_checks(
        &CheckInputs {
            workloads,
            budgets: Ok(budgets),
        },
        &CheckSkips::default(),
    )
}

fn failing(report: &CheckReport, check: CheckId) -> Vec<String> {
    report
        .rows
        .iter()
        .find(|r| r.check == check)
        .unwrap()
        .failing
        .iter()
        .map(|f| f.workload.name.clone())
        .collect()
}

#[test]
fn a_well_configured_workload_with_a_matching_budget_passes_every_check() {
    let report = run(
        vec![workload("web")],
        vec![budget(Some(app_selector("web")))],
    );
    assert_eq!(report.checks_to_look_at(), 0);
    assert_eq!(
        report
            .for_workload(&id(CheckedKind::Deployment, "web"))
            .passing,
        10
    );
}

#[test]
fn one_replica_fails_and_an_unset_replica_count_is_one_and_a_daemonset_is_not_applicable() {
    // API default of spec.replicas is 1 (Deployment reference).
    let mut one = workload("one");
    one.replicas = Some(1);
    let mut unset = workload("unset");
    unset.replicas = None;
    let mut ds = workload("ds");
    ds.id.kind = CheckedKind::DaemonSet;
    ds.replicas = None;
    let report = run(vec![one, unset, ds, workload("three")], vec![]);
    assert_eq!(failing(&report, CheckId::Replica), ["one", "unset"]);
    let row = report
        .rows
        .iter()
        .find(|r| r.check == CheckId::Replica)
        .unwrap();
    assert_eq!(row.not_applicable.len(), 1);
    assert_eq!(row.passing.len(), 1);
}

#[test]
fn image_tags_latest_none_digest_and_a_registry_port() {
    // images page: no tag = latest; a digest is fixed. "host:5000/img" has a registry port and no
    // tag; "host:5000/img:2" has tag 2.
    let cases = [
        ("web", false),
        ("web:latest", false),
        ("web:1.2", true),
        (
            "web@sha256:1ff6c18fbef2045af6b9c16bf034cc421a29027b800e4f9b68ae9b1cb3e9ae07",
            true,
        ),
        ("host:5000/img", false),
        ("host:5000/img:2", true),
        (
            "web:1.2@sha256:1ff6c18fbef2045af6b9c16bf034cc421a29027b800e4f9b68ae9b1cb3e9ae07",
            true,
        ),
    ];
    for (image, pinned) in cases {
        assert_eq!(image_is_pinned(image), pinned, "{image}");
    }
}

#[test]
fn run_as_non_root_may_come_from_the_pod_and_user_zero_always_fails() {
    // PSS restricted: container fields may be unset if the pod sets runAsNonRoot true; runAsUser 0
    // is not allowed.
    let mut from_pod = workload("from-pod");
    from_pod.pod_run_as_non_root = Some(true);
    from_pod.containers[0].run_as_non_root = None;
    let mut unset = workload("unset");
    unset.containers[0].run_as_non_root = None;
    let mut root = workload("root");
    root.containers[0].run_as_user = Some(0);
    let report = run(vec![from_pod, unset, root], vec![]);
    assert_eq!(failing(&report, CheckId::Root), ["root", "unset"]);
}

#[test]
fn privilege_escalation_must_be_false_so_unset_fails() {
    let mut unset = workload("unset");
    unset.containers[0].allow_privilege_escalation = None;
    let mut yes = workload("yes");
    yes.containers[0].allow_privilege_escalation = Some(true);
    let report = run(vec![unset, yes, workload("ok")], vec![]);
    assert_eq!(failing(&report, CheckId::Escalation), ["unset", "yes"]);
}

#[test]
fn host_namespaces_host_path_and_privileged_are_the_baseline_checks() {
    let mut net = workload("net");
    net.host_network = true;
    let mut path = workload("path");
    path.host_path = true;
    let mut privileged = workload("priv");
    privileged.containers[0].privileged = Some(true);
    let report = run(vec![net, path, privileged, workload("ok")], vec![]);
    assert_eq!(failing(&report, CheckId::Host), ["net", "path"]);
    assert_eq!(failing(&report, CheckId::Privileged), ["priv"]);
}

#[test]
fn probes_limits_and_requests_name_the_containers() {
    let mut w = workload("w");
    let mut bare = good_container("sidecar");
    bare.has_readiness_probe = false;
    bare.has_memory_limit = false;
    bare.has_cpu_request = false;
    bare.has_memory_request = false;
    w.containers.push(bare);
    // An init container needs no readiness probe, but its limits and requests count.
    let mut init = good_container("setup");
    init.init = true;
    init.has_readiness_probe = false;
    w.containers.push(init);
    let report = run(vec![w.clone()], vec![]);
    let detail = |c: CheckId| {
        report.rows.iter().find(|r| r.check == c).unwrap().failing[0]
            .detail
            .clone()
    };
    assert_eq!(detail(CheckId::Probe), "without a readiness probe: sidecar");
    assert_eq!(detail(CheckId::Limits), "without a memory limit: sidecar");
    assert_eq!(
        detail(CheckId::Requests),
        "without CPU or memory requests: sidecar"
    );
}

#[test]
fn a_cpu_request_alone_satisfies_the_requests_check() {
    let mut w = workload("w");
    w.containers[0].has_memory_request = false;
    assert_eq!(failing(&run(vec![w], vec![]), CheckId::Requests).len(), 0);
}

#[test]
fn budget_selectors_follow_the_kubernetes_rules() {
    // labels page: In, NotIn (also matches a missing key), Exists, DoesNotExist, all ANDed. PDB
    // reference: null selects nothing, {} selects all pods in the namespace.
    let w = workload("web");
    let labels = &w.labels;
    let sel = |expressions| LabelSelector {
        labels: BTreeMap::new(),
        expressions,
    };
    assert!(sel(vec![]).matches(labels));
    assert!(
        sel(vec![Requirement::In(
            "app".into(),
            vec!["web".into(), "x".into()]
        )])
        .matches(labels)
    );
    assert!(!sel(vec![Requirement::In("app".into(), vec!["x".into()])]).matches(labels));
    assert!(sel(vec![Requirement::NotIn("tier".into(), vec!["db".into()])]).matches(labels));
    assert!(!sel(vec![Requirement::NotIn("app".into(), vec!["web".into()])]).matches(labels));
    assert!(sel(vec![Requirement::Exists("app".into())]).matches(labels));
    assert!(sel(vec![Requirement::DoesNotExist("tier".into())]).matches(labels));
    let mut other_ns = budget(Some(LabelSelector::default()));
    other_ns.namespace = "other".to_owned();
    let report = run(
        vec![workload("web"), workload("api"), workload("db")],
        vec![budget(Some(app_selector("web"))), budget(None), other_ns],
    );
    // web: matched by the first. api, db: the null selector matches nothing and the empty selector
    // is in another namespace.
    assert_eq!(failing(&report, CheckId::Pdb), ["api", "db"]);
}

#[test]
fn an_unread_budget_list_makes_that_check_unsupported_not_failing() {
    let report = run_checks(
        &CheckInputs {
            workloads: vec![workload("web")],
            budgets: Err("forbidden".to_owned()),
        },
        &CheckSkips::default(),
    );
    let row = report
        .rows
        .iter()
        .find(|r| r.check == CheckId::Pdb)
        .unwrap();
    assert!(matches!(row.status, CheckStatus::Unsupported(_)));
    assert_eq!(row.failing.len(), 0);
    assert_eq!(
        report
            .for_workload(&id(CheckedKind::Deployment, "web"))
            .unsupported
            .len(),
        1
    );
}

#[test]
fn a_skip_is_per_check_and_per_workload_across_namespaces() {
    let mut a = workload("web");
    a.replicas = Some(1);
    let mut b = workload("web");
    b.id.namespace = "other".to_owned();
    b.replicas = Some(1);
    let skips = CheckSkips([(CheckId::Replica, a.id.clone())].into());
    let report = run_checks(
        &CheckInputs {
            workloads: vec![a.clone(), b.clone()],
            budgets: Ok(vec![]),
        },
        &skips,
    );
    let row = report
        .rows
        .iter()
        .find(|r| r.check == CheckId::Replica)
        .unwrap();
    assert_eq!(row.failing.len(), 1);
    assert_eq!(row.failing[0].workload, b.id);
    assert_eq!(row.skipped.len(), 1);
    assert_eq!(row.skipped[0].workload, a.id);
}

#[test]
fn the_pane_and_the_screen_count_the_same_rows() {
    // 2 workloads, both single replica; one of them also has no probe.
    let mut a = workload("a");
    a.replicas = Some(1);
    let mut b = workload("b");
    b.replicas = Some(1);
    b.containers[0].has_readiness_probe = false;
    let report = run(
        vec![a.clone(), b.clone()],
        vec![budget(Some(LabelSelector::default()))],
    );
    let screen: usize = report.rows.iter().map(|r| r.failing.len()).sum();
    let panes: usize = [&a, &b]
        .iter()
        .map(|w| report.for_workload(&w.id).failing.len())
        .sum();
    assert_eq!(screen, 3);
    assert_eq!(panes, 3);
}

#[test]
fn settings_keys_round_trip_and_reject_what_is_not_a_key() {
    let w = id(CheckedKind::StatefulSet, "db");
    let key = CheckSkips::key_of(CheckId::Limits, &w);
    assert_eq!(key, "limits:StatefulSet:shop/db");
    assert_eq!(CheckSkips::parse_key(&key), Some((CheckId::Limits, w)));
    assert_eq!(CheckSkips::parse_key("nonsense:Deployment:shop/db"), None);
    assert_eq!(CheckSkips::parse_key("limits:Pod:shop/db"), None);
    assert_eq!(CheckSkips::parse_key("limits:Deployment:db"), None);
    assert_eq!(CheckSkips::parse_key("limits:Deployment:shop/"), None);
}

#[test]
fn check_ids_are_unique_and_round_trip() {
    let keys: BTreeSet<_> = CheckId::ALL.iter().map(|c| c.key()).collect();
    assert_eq!(keys.len(), CheckId::ALL.len());
    for c in CheckId::ALL {
        assert_eq!(CheckId::from_key(c.key()), Some(c));
    }
}
