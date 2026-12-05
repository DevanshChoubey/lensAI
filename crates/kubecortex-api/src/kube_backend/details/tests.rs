//! Provenance for this module: derived by hand from the Kubernetes API types (k8s-openapi `v1_34`
//! doc comments) and the rule each test names. All names and values are fictional.

use super::read::{owned, usage_of};
use super::text::heading;
use super::{PodsRead, Related, UsersRead, build, release, requests};
use kubecortex_core::{
    ContextId, DetailsPart, DetailsSection, DetailsValue, ObjectDetails, ObjectRef, ResourceKind,
    ShareUnit, Tone,
};
use kubecortex_kube::k8s_openapi::serde_json::{Value, json, to_string};

fn of(kind: ResourceKind, name: &str) -> ObjectRef {
    ObjectRef {
        context: ContextId("ctx-a".to_owned()),
        namespace: kind.is_namespaced().then(|| "shop".to_owned()),
        kind,
        name: name.to_owned(),
    }
}

fn details(kind: ResourceKind, object: &Value, related: &Related) -> (ObjectDetails, Vec<String>) {
    let name = object["metadata"]["name"].as_str().unwrap_or("x");
    build(&of(kind, name), object, related)
}

pub(super) fn section<'a>(d: &'a ObjectDetails, title: &str) -> &'a DetailsSection {
    let titles: Vec<&str> = d.sections.iter().map(|s| s.title.as_str()).collect();
    d.sections
        .iter()
        .find(|s| s.title == title)
        .unwrap_or_else(|| panic!("no {title} in {titles:?}"))
}

pub(super) fn text_of(d: &impl serde::Serialize) -> String {
    to_string(d).expect("serializes")
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "reads better with json! inline"
)]
fn pod(name: &str, phase: &str, spec: Value) -> Value {
    json!({
        "metadata": {"name": name, "namespace": "shop", "uid": format!("uid-{name}")},
        "spec": spec,
        "status": {"phase": phase}
    })
}

fn asks(cpu: &str, memory: &str) -> Value {
    json!({"name": "c", "image": "registry.example.com/c:1",
        "resources": {"requests": {"cpu": cpu, "memory": memory}}})
}

fn with_pods(pods: Vec<Value>, missing: &[&str]) -> Related {
    Related {
        pods: Ok(PodsRead {
            pods,
            missing: missing.iter().map(|m| (*m).to_owned()).collect(),
        }),
        ..Related::default()
    }
}

#[test]
fn a_value_from_a_secret_is_a_reference_and_the_applied_copy_is_never_shown() {
    // Rule D7.
    let spec = json!({"containers": [{
        "name": "api", "image": "registry.example.com/api:1",
        "env": [
            {"name": "LEVEL", "value": "info"},
            {"name": "DB_PASSWORD", "valueFrom": {"secretKeyRef": {"name": "checkout-db", "key": "password"}}}
        ],
        "envFrom": [{"secretRef": {"name": "checkout-extra"}}]
    }]});
    let copy = json!({"kubectl.kubernetes.io/last-applied-configuration": "COPY-OF-ALL"});
    let template = json!({"metadata": {"annotations": copy}, "spec": spec});
    for (kind, object) in [
        (
            ResourceKind::Pod,
            json!({"metadata": {"name": "x", "annotations": copy}, "spec": spec}),
        ),
        (
            ResourceKind::Deployment,
            json!({"metadata": {"name": "x", "annotations": copy}, "spec": {"template": template}}),
        ),
        (
            ResourceKind::CronJob,
            json!({"metadata": {"name": "x"}, "spec": {"jobTemplate": {
                "metadata": {"annotations": copy}, "spec": {"template": template}}}}),
        ),
    ] {
        let (d, _) = details(kind, &object, &Related::default());
        let all = text_of(&d);
        assert!(!all.contains("COPY-OF-ALL"), "{kind}: {all}");
        assert!(
            all.contains("from Secret ") && all.contains(", key password"),
            "{kind}"
        );
        assert!(
            all.contains("\"checkout-extra\"") && all.contains("\"info\""),
            "{kind}"
        );
    }
}

#[test]
fn a_secrets_annotations_show_only_their_size() {
    // Rule D7: an annotation of a Secret can hold what its data holds. "s3cret" has 6 bytes.
    let object = json!({"metadata": {"name": "db", "labels": {"app": "db"},
        "annotations": {"example.com/note": "s3cret"}}});
    let (d, _) = details(ResourceKind::Secret, &object, &Related::default());
    assert!(!text_of(&d).contains("s3cret"));
    let DetailsPart::Pairs(pairs) = &section(&d, "Annotations").parts[0] else {
        panic!("annotations are pairs");
    };
    assert!(matches!(
        pairs[0].lines[0],
        DetailsValue::Withheld { bytes: 6, .. }
    ));
    assert!(text_of(section(&d, "Labels")).contains("\"db\""));
}

#[test]
fn a_pod_asks_for_the_larger_of_starting_and_running() {
    // "Sidecar containers", resource sharing. Sidecar 100m starts first, then a 700m init
    // container beside it: 800m to start. Running: 100m + 200m + 250m = 550m. Overhead 50m.
    let sidecar = json!({"name": "s", "restartPolicy": "Always",
        "resources": {"requests": {"cpu": "100m"}}});
    let p = pod(
        "a",
        "Running",
        json!({
            "initContainers": [sidecar, asks("700m", "1Mi")],
            "containers": [asks("200m", "64Mi"), asks("250m", "64Mi")],
            "overhead": {"cpu": "50m"}
        }),
    );
    assert_eq!(
        requests::of_pod(ShareUnit::Millicores, "requests", &p),
        Ok(850)
    );
    // 64 MiB + 64 MiB = 134217728 bytes.
    assert_eq!(
        requests::of_pod(ShareUnit::Bytes, "requests", &p),
        Ok(134_217_728)
    );
    // Resources of the whole pod count instead of its containers' (`PodSpec.resources`).
    let whole = pod(
        "b",
        "Running",
        json!({
        "containers": [asks("200m", "64Mi")], "resources": {"requests": {"cpu": "1"}}}),
    );
    assert_eq!(
        requests::of_pod(ShareUnit::Millicores, "requests", &whole),
        Ok(1000)
    );
}

// provenance: derived from the scheduler's rule (Kubernetes v1.34.0, read 2026-12-05):
// `staging/src/k8s.io/component-helpers/resource/helpers.go`, `determineContainerReqs` takes
// `max(container.Resources.Requests, cs.Resources.Requests, cs.AllocatedResources)`, and leaves
// out what the spec asks for when `IsPodResizeInfeasible`; `AggregateContainerRequests` looks at a
// status only when `cs.Resources != nil`, and never for an init container that is not a sidecar.
// `pkg/scheduler/framework/types.go` calls it with `UseStatusResources`.
#[test]
fn a_pod_resized_in_place_counts_what_the_scheduler_counts() {
    let cpu = |amount: &str| json!({"cpu": amount});
    let pod = |asked: &str, status: Value, conditions: Value| {
        let mut pod = pod(
            "api",
            "Running",
            json!({"containers": [{"name": "api",
            "resources": {"requests": cpu(asked)}}]}),
        );
        pod["status"]["containerStatuses"] = json!([status]);
        pod["status"]["conditions"] = conditions;
        requests::of_pod(ShareUnit::Millicores, "requests", &pod)
    };
    let held = json!({"name": "api", "resources": {"requests": cpu("300m")},
        "allocatedResources": cpu("400m")});
    let waiting = |reason: &str| {
        json!([{"type": "PodResizePending", "status": "True",
        "reason": reason}])
    };
    // Being made smaller: the node still holds the old amount.
    assert_eq!(pod("100m", held.clone(), json!([])), Ok(400));
    // Being made larger: the new amount already counts ...
    assert_eq!(pod("900m", held.clone(), waiting("Deferred")), Ok(900));
    // ... unless the node can never give it.
    assert_eq!(pod("900m", held, waiting("Infeasible")), Ok(400));
    // No `resources` in the status: only the spec counts.
    let old = json!({"name": "api", "allocatedResources": cpu("400m")});
    assert_eq!(pod("100m", old, json!([])), Ok(100));
}

// provenance: the same source as the test above.
#[test]
fn only_a_sidecars_status_counts_among_init_containers() {
    let pod = |policy: Value| {
        let mut pod = pod(
            "api",
            "Running",
            json!({"containers": [],
            "initContainers": [{"name": "first", "restartPolicy": policy,
                "resources": {"requests": {"cpu": "100m"}}}]}),
        );
        pod["status"]["initContainerStatuses"] = json!([{"name": "first",
            "resources": {"requests": {"cpu": "300m"}}}]);
        requests::of_pod(ShareUnit::Millicores, "requests", &pod)
    };
    assert_eq!(pod(Value::Null), Ok(100));
    assert_eq!(pod(json!("Always")), Ok(300));
}

// provenance: derived from Kubernetes v1.35.0, `component-helpers/resource/helpers.go` (read
// 2026-12-05): `PodRequests` puts the pod's own resources through the same rule.
#[test]
fn resources_of_the_whole_pod_follow_the_same_rule() {
    let mut pod = pod(
        "api",
        "Running",
        json!({"containers": [],
        "resources": {"requests": {"cpu": "100m"}}}),
    );
    assert_eq!(
        requests::of_pod(ShareUnit::Millicores, "requests", &pod),
        Ok(100)
    );
    pod["status"]["resources"] = json!({"requests": {"cpu": "200m"}});
    pod["status"]["allocatedResources"] = json!({"cpu": "150m"});
    assert_eq!(
        requests::of_pod(ShareUnit::Millicores, "requests", &pod),
        Ok(200)
    );
}

fn node() -> Value {
    json!({"metadata": {"name": "n1", "labels": {"tier": "general"}},
        "status": {"allocatable": {"cpu": "4", "memory": "1Gi"}, "capacity": {"cpu": "4"}}})
}

#[test]
fn a_nodes_requests_leave_out_finished_pods() {
    let pods = vec![
        pod("a", "Running", json!({"containers": [asks("1", "256Mi")]})),
        pod(
            "b",
            "Succeeded",
            json!({"containers": [asks("2", "256Mi")]}),
        ),
    ];
    let (d, missing) = details(ResourceKind::Node, &node(), &with_pods(pods, &[]));
    assert_eq!(missing, Vec::<String>::new());
    let DetailsPart::Share(cpu) = &section(&d, "Requests").parts[0] else {
        panic!("the first part is the CPU");
    };
    assert_eq!(cpu.text(), "1 of 4 cores, 25%");
    // Both pods are on the node, so both are listed.
    assert_eq!(section(&d, "Pods").gist, "2");
}

#[test]
fn a_nodes_requests_are_a_lower_bound_when_pods_are_missing() {
    // Rule A1: the sum says "at least", has no percentage, and what is missing is named.
    let good = pod("a", "Running", json!({"containers": [asks("1", "256Mi")]}));
    let odd = pod(
        "odd",
        "Running",
        json!({"containers": [asks("lots", "1Mi")]}),
    );
    for (related, named) in [
        (
            with_pods(vec![good.clone()], &["namespace payments: forbidden"]),
            "namespace payments",
        ),
        (with_pods(vec![good, odd], &[]), "shop/odd"),
    ] {
        let (d, _) = details(ResourceKind::Node, &node(), &related);
        let requests = section(&d, "Requests");
        // The warning comes before the sums it qualifies, as in the approved mock.
        let [DetailsPart::Missing(_), DetailsPart::Share(cpu), ..] = &requests.parts[..] else {
            panic!("the warning, then the CPU");
        };
        assert_eq!(cpu.text(), "at least 1 of 4 cores");
        assert!(text_of(requests).contains(named), "{named}");
        assert_eq!(requests.tone, Some(Tone::Warn));
    }
}

#[test]
fn unreadable_pods_are_unknown_never_none() {
    let related = Related {
        pods: Err("forbidden".to_owned()),
        ..Related::default()
    };
    let (d, missing) = details(ResourceKind::Node, &node(), &related);
    assert_eq!(missing, ["Pods: forbidden"]);
    for title in ["Requests", "Pods"] {
        assert!(
            matches!(section(&d, title).parts[..], [DetailsPart::Missing(_)]),
            "{title}"
        );
    }
}

#[test]
fn failing_pods_come_first_and_are_counted() {
    let mut crash = pod("z-crash", "Running", json!({"containers": [{"name": "c"}]}));
    crash["status"]["containerStatuses"] = json!([{"name": "c", "ready": false, "restartCount": 4,
        "image": "i", "imageID": "", "state": {"waiting": {"reason": "CrashLoopBackOff"}}}]);
    let mut fine = pod("a-fine", "Running", json!({"containers": [{"name": "c"}]}));
    fine["status"]["containerStatuses"] = json!([{"name": "c", "ready": true, "restartCount": 0,
        "image": "i", "imageID": "", "state": {"running": {}}}]);
    let object = json!({"metadata": {"name": "web"}, "spec": {}});
    let (d, _) = details(
        ResourceKind::StatefulSet,
        &object,
        &with_pods(vec![fine, crash], &[]),
    );
    let pods = section(&d, "Pods");
    assert_eq!(pods.gist, "2, 1 failing");
    let DetailsPart::Pods(table) = &pods.parts[0] else {
        panic!("a pods table");
    };
    let names: Vec<&str> = table.pods.iter().map(|p| p.row.name.as_str()).collect();
    assert_eq!(names, ["z-crash", "a-fine"]);
}

#[test]
fn a_condition_is_bad_only_when_the_app_knows_it_is() {
    let gist = |list: &[(&str, &str, &str)]| {
        let all: Vec<Value> = list
            .iter()
            .map(|(t, s, r)| json!({"type": t, "status": s, "reason": r}))
            .collect();
        let object = json!({"metadata": {"name": "n"}, "status": {"conditions": all}});
        let (d, _) = details(ResourceKind::Namespace, &object, &Related::default());
        let s = section(&d, "Conditions");
        (s.gist.clone(), s.tone)
    };
    assert_eq!(
        gist(&[("Ready", "True", ""), ("DiskPressure", "False", "")]).0,
        "2, all good"
    );
    assert_eq!(
        gist(&[("DiskPressure", "True", "")]),
        ("1, 1 failing".to_owned(), Some(Tone::Bad))
    );
    assert_eq!(gist(&[("Ready", "Unknown", "")]).1, Some(Tone::Warn));
    // A finished pod is not ready, and a controller's own condition is not ours to judge.
    assert_eq!(
        gist(&[("Ready", "False", "PodCompleted")]),
        ("1".to_owned(), None)
    );
    assert_eq!(
        gist(&[("example.com/Gate", "False", "")]),
        ("1".to_owned(), None)
    );
}

#[test]
fn a_services_endpoints_say_which_pods_get_traffic() {
    // `EndpointConditions` v1: an absent `ready` counts as ready.
    let slice = json!({"metadata": {"namespace": "shop"}, "endpoints": [
        {"addresses": ["10.0.0.1"], "targetRef": {"kind": "Pod", "name": "a"}, "conditions": {}},
        {"addresses": ["10.0.0.2"], "targetRef": {"kind": "Pod", "name": "b"},
         "conditions": {"ready": false}}
    ]});
    let run = |name| pod(name, "Running", json!({"containers": [{"name": "c"}]}));
    let mut related = with_pods(vec![run("a"), run("b"), run("other")], &[]);
    related.others = Ok(vec![slice]);
    let object = json!({"metadata": {"name": "web"}, "spec": {"selector": {"app": "web"}}});
    let (d, _) = details(ResourceKind::Service, &object, &related);
    let s = section(&d, "Endpoints");
    assert_eq!(
        (s.gist.as_str(), s.tone),
        ("2, 1 not ready", Some(Tone::Bad))
    );
    let DetailsPart::Pods(table) = &s.parts[0] else {
        panic!("a pods table");
    };
    let ends: Vec<_> = table.pods.iter().map(|p| p.endpoint.clone()).collect();
    assert_eq!(
        ends,
        [
            Some((true, "10.0.0.1".to_owned())),
            Some((false, "10.0.0.2".to_owned()))
        ]
    );
}

#[test]
fn a_field_the_app_has_no_words_for_is_still_listed() {
    // Rule A9, and an empty selector selects everything, so it is not dropped.
    let object = json!({"metadata": {"name": "p", "futureMeta": "m1"},
        "spec": {"podSelector": {}, "futureField": {"deep": [1, 2]}}, "status": {"futureStatus": "s1"}});
    let (d, _) = details(ResourceKind::NetworkPolicy, &object, &Related::default());
    let all = text_of(&d);
    for part in [
        "Pod selector",
        "{} (empty)",
        "Future field",
        "deep: 1, 2",
        "m1",
        "s1",
    ] {
        assert!(all.contains(part), "{part} in {all}");
    }
    assert_eq!(d.not_set, ["labels", "annotations", "finalizers"]);
}

#[test]
fn owners_are_matched_by_uid_not_by_name() {
    let by = |uid: &str, controller: bool| json!({"metadata": {"ownerReferences": [{"uid": uid, "name": "web", "controller": controller}]}});
    let kept = owned(
        vec![by("u1", true), by("u2", true), by("u1", false)],
        &["u1".to_owned()],
    );
    assert_eq!(kept, [by("u1", true)]);
    // An owner that never got a uid owns nothing.
    let none = owned(vec![by("", true)], &[String::new()]);
    assert_eq!(none, Vec::<Value>::new());
}

#[test]
fn a_pods_use_is_its_containers_summed_or_not_reported() {
    let body = json!({"items": [
        {"metadata": {"namespace": "shop", "name": "a"}, "containers": [
            {"usage": {"cpu": "180m", "memory": "1Mi"}}, {"usage": {"cpu": "25m", "memory": "1Mi"}}]},
        {"metadata": {"namespace": "shop", "name": "b"}, "containers": [
            {"usage": {"cpu": "lots", "memory": "1Mi"}}]}
    ]});
    let usage = usage_of(&body);
    assert_eq!(
        usage.get(&("shop".to_owned(), "a".to_owned())),
        Some(&(205, 2_097_152))
    );
    assert_eq!(usage.len(), 1);
}

#[test]
fn field_names_read_as_words() {
    for (field, words) in [
        (
            "terminationGracePeriodSeconds",
            "Termination grace period seconds",
        ),
        ("podIP", "Pod IP"),
        ("clusterIPs", "Cluster IPs"),
        ("externalIPs", "External IPs"),
        ("podCIDR", "Pod CIDR"),
        ("dnsPolicy", "DNS policy"),
        ("providerID", "Provider ID"),
        ("uid", "UID"),
        ("InternalIP", "Internal IP"),
    ] {
        assert_eq!(heading(field), words);
    }
}

// provenance: derived from the approved mock (a Secret's "Used by" names the Deployment, not its
// pods) and the API types: a Deployment's pods belong to a `ReplicaSet` named after it and their
// `pod-template-hash`. A pod nothing listed made is listed itself.
#[test]
fn a_config_maps_users_are_named_once_with_how_they_use_it() {
    let uses = json!({"containers": [{"name": "c", "env": [{"name": "A",
        "valueFrom": {"configMapKeyRef": {"name": "settings", "key": "a"}}}]}],
        "volumes": [{"name": "v", "projected": {"sources": [{"configMap": {"name": "settings"}}]}}]});
    let mut made = pod("web-5d4f-x1", "Running", uses.clone());
    made["metadata"]["labels"] = json!({"pod-template-hash": "5d4f"});
    made["metadata"]["ownerReferences"] = json!([{"kind": "ReplicaSet", "name": "web-5d4f",
        "controller": true}]);
    let alone = pod("debug", "Running", uses.clone());
    let other = pod(
        "other",
        "Running",
        json!({"volumes": [{"configMap": {"name": "settings-2"}}]}),
    );
    let web = json!({"metadata": {"name": "web"}, "spec": {"template": {"spec": uses}}});
    let read = UsersRead {
        objects: vec![
            (ResourceKind::Pod, made),
            (ResourceKind::Pod, alone),
            (ResourceKind::Pod, other),
            (ResourceKind::Deployment, web),
        ],
        missing: Vec::new(),
    };
    let related = Related {
        users: read,
        ..Related::default()
    };
    let (found, missing) = details(
        ResourceKind::ConfigMap,
        &json!({"metadata": {"name": "settings"}}),
        &related,
    );
    let by = section(&found, "Used by");
    assert_eq!((by.gist.as_str(), missing.len()), ("2", 0));
    let [DetailsPart::Facts(facts)] = by.parts.as_slice() else {
        panic!("{by:?}");
    };
    let named: Vec<(&str, &str, &str)> = facts
        .iter()
        .flat_map(|f| f.lines.iter().map(move |l| (f.label.as_str(), l)))
        .filter_map(|(kind, line)| match line {
            DetailsValue::Ref { name, after, .. } => Some((kind, name.as_str(), after.as_str())),
            DetailsValue::Text(_)
            | DetailsValue::Status { .. }
            | DetailsValue::Time(_)
            | DetailsValue::Withheld { .. }
            | DetailsValue::Unset(_)
            | DetailsValue::Unknown { .. } => None,
        })
        .collect();
    let how = " (environment, volume)";
    assert_eq!(named, [("Deployment", "web", how), ("Pod", "debug", how)]);
}

#[test]
fn an_unused_config_map_says_so_and_an_unread_one_does_not() {
    // derived: rule A1, none and unknown are not the same.
    let none = details(ResourceKind::ConfigMap, &json!({}), &Related::default()).0;
    assert_eq!(section(&none, "Used by").gist, "0");
    let users = UsersRead {
        objects: Vec::new(),
        missing: vec!["Pods: forbidden".to_owned()],
    };
    let related = Related {
        users,
        ..Related::default()
    };
    let unread = details(ResourceKind::ConfigMap, &json!({}), &related).0;
    assert_eq!(section(&unread, "Used by").gist, "unknown");
}

// derived: rule D7. Chart.yaml is the chart's own text; a URL in it can still hold a password.
#[test]
fn a_releases_details_screen_addresses_that_hold_a_password() {
    let chart = json!({"name": "web", "version": "1.2.3",
        "sources": ["https://bob:hunter2@git.example.com/web", "https://example.com/web"],
        "dependencies": [{"name": "redis", "repository": "https://u:hunter2@charts.example.com"}]});
    let info = json!({"first_deployed": "2026-01-02T03:04:05Z", "deleted": "0001-01-01T00:00:00Z"});
    let found = release::build(
        &info,
        &chart,
        &json!({"owner": "helm"}),
        "sh.helm.release.v1.web.v2",
    );
    let shown = text_of(&found);
    assert!(
        !shown.contains("hunter2") && shown.contains("https://example.com/web"),
        "{shown}"
    );
    assert!(
        shown.contains("First deployed") && !shown.contains("\"Deleted\""),
        "{shown}"
    );
}
