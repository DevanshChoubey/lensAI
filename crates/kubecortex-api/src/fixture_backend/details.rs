//! Wave 25: an object in full, for every object the scenario has a row for. A fictional object is
//! written as the API would send it and goes through the builder the cluster backend uses, so the
//! demo and the UI tests show what a cluster would. Numbers follow the scenario's rows.

use super::{Scenario, Step, fixture_epoch};
use crate::actions::target_of;
use crate::kube_backend::details::{PodsRead, Related, USERS, Usage, UsersRead, build, custom};
use crate::kube_backend::references;
use kubecortex_core::sre::{Presence, ReferenceKind};
use kubecortex_core::{
    Cell, ContainerDetail, ContainerState, DetailsTarget, Freshness, KindRow, NodeRow,
    ObjectDetails, ObjectRef, PodPhase, PodRow, QueryError, QueryErrorKind, QueryResult,
    ResourceKind, ResultScope, Snapshot, Target,
};
use kubecortex_kube::k8s_openapi::jiff::Timestamp;
use serde_json::{Value, json};
use std::time::SystemTime;

/// The rows a script delivers, and what its last report says is missing.
fn rows<T>(steps: &[Step<T>]) -> (Vec<&T>, Vec<String>) {
    let mut last = (Vec::new(), Vec::new());
    for step in steps {
        match step {
            Step::Rows(rows, scope) => {
                let missing = scope.missing().unwrap_or_default();
                last = (rows.iter().collect(), missing);
            }
            Step::Dropped
            | Step::Failed(..)
            | Step::Unsupported(_)
            | Step::Wait(_)
            | Step::Until(_) => {}
            Step::Hang => break,
        }
    }
    last
}

pub(super) fn time(at: Option<SystemTime>) -> Value {
    at.and_then(|t| Timestamp::try_from(t).ok())
        .map_or(Value::Null, |t| json!(t.to_string()))
}

/// An API word as the server sends it: these enums are named after their values, and one the app
/// does not know keeps its text.
pub(super) fn word(value: &impl serde::Serialize) -> Value {
    let known = json!(value);
    match known.as_object().and_then(|other| other.values().next()) {
        Some(text) => text.clone(),
        None => known,
    }
}

/// A made-up uid, the same each time for the same object.
pub(super) fn uid(kind: &str, name: &str) -> String {
    let n = name
        .bytes()
        .fold(u64::from(kind.len().to_le_bytes()[0]), |h, b| {
            h.wrapping_mul(1_099_511_628_211) ^ u64::from(b)
        });
    format!(
        "{:08x}-41d3-4b0e-9a55-{:012x}",
        n >> 32,
        n & 0xffff_ffff_ffff
    )
}

/// The app an object belongs to: its name without what a controller adds.
fn app_of(pod: &str) -> &str {
    let mut parts = pod.rsplitn(3, '-');
    let (_, second, first) = (parts.next(), parts.next(), parts.next());
    match (first, second) {
        (Some(app), Some(_)) => app,
        _ => pod.rsplit_once('-').map_or(pod, |(app, _)| app),
    }
}

fn meta(of: &ObjectRef, app: &str, created: Option<SystemTime>) -> Value {
    json!({
        "name": of.name,
        "namespace": of.namespace,
        "uid": uid(of.kind.as_str(), &of.name),
        "resourceVersion": super::FIXTURE_RESOURCE_VERSION,
        "creationTimestamp": time(created),
        "labels": {"app": app, "app.kubernetes.io/managed-by": "Helm"},
        "annotations": {
            "example.com/owner": "platform-team",
            "kubectl.kubernetes.io/last-applied-configuration": "{\"kind\":\"Example\"}"
        }
    })
}

/// A container with one of everything a pane draws.
fn container(app: &str, name: &str, image: &str) -> Value {
    json!({
        "name": name,
        "image": image,
        "imagePullPolicy": "IfNotPresent",
        "resources": {
            "requests": {"cpu": "250m", "memory": "256Mi"},
            "limits": {"cpu": "1", "memory": "512Mi"}
        },
        "ports": [{"containerPort": 8080, "protocol": "TCP", "name": "http"}],
        "env": [
            {"name": "LOG_LEVEL", "value": "info"},
            {"name": "DB_PASSWORD", "valueFrom": {"secretKeyRef": {"name": format!("{app}-db"), "key": "password"}}},
            {"name": "POD_IP", "valueFrom": {"fieldRef": {"fieldPath": "status.podIP"}}}
        ],
        "envFrom": [{"configMapRef": {"name": "gateway-config"}}],
        "volumeMounts": [{"name": "config", "mountPath": "/etc/app", "readOnly": true}],
        "livenessProbe": {
            "httpGet": {"path": "/healthz", "port": "http", "scheme": "HTTP"},
            "periodSeconds": 10, "failureThreshold": 3
        }
    })
}

/// Where the pods of `app` may run: only the demo's log-shipper picks its nodes, as its row says.
fn node_selector(app: &str) -> Value {
    if app == "log-shipper" {
        json!({"tier": "edge"})
    } else {
        json!({})
    }
}

fn pod_spec(app: &str, containers: &[Value], node: Option<&str>) -> Value {
    json!({
        "nodeSelector": node_selector(app),
        "nodeName": node,
        "containers": containers,
        "volumes": [{"name": "config", "configMap": {"name": "gateway-config"}}],
        "imagePullSecrets": [{"name": "registry-pull"}],
        "serviceAccountName": "default",
        "restartPolicy": "Always",
        "terminationGracePeriodSeconds": 30,
        "tolerations": [{
            "key": "node.kubernetes.io/not-ready", "operator": "Exists",
            "effect": "NoExecute", "tolerationSeconds": 300
        }]
    })
}

fn state(state: &ContainerState) -> Value {
    match state {
        ContainerState::Running { started } => json!({"running": {"startedAt": time(*started)}}),
        ContainerState::Waiting { reason, message } => {
            json!({"waiting": {"reason": reason, "message": message}})
        }
        ContainerState::Terminated {
            reason,
            exit_code,
            finished,
        } => json!({"terminated": {
            "reason": reason, "exitCode": exit_code, "finishedAt": time(*finished)
        }}),
        ContainerState::Unknown => json!({}),
    }
}

/// The containers of a pod with no scripted detail, so that its status reads as its row does.
fn containers_of(row: &PodRow) -> Vec<ContainerDetail> {
    (0..row.ready.total)
        .map(|i| {
            let ready = i < row.ready.ready;
            let name = if i == 0 {
                app_of(&row.name).to_owned()
            } else {
                format!("sidecar-{i}")
            };
            ContainerDetail {
                image: format!("registry.example.com/{name}:1.0.0"),
                name,
                ready,
                restarts: if i == 0 { row.restarts } else { 0 },
                state: if row.phase == PodPhase::Succeeded {
                    ContainerState::Terminated {
                        reason: row.status.clone(),
                        exit_code: 0,
                        finished: row.created,
                    }
                } else if ready || row.status == "Running" {
                    ContainerState::Running {
                        started: row.created,
                    }
                } else {
                    ContainerState::Waiting {
                        reason: row.status.clone(),
                        message: String::new(),
                    }
                },
                last_termination: None,
            }
        })
        .collect()
}

/// What made a pod that has no scripted detail, from its name: the kind and name, and for a
/// Deployment's pod the hash its `ReplicaSet` is named after.
fn maker_of<'a>(
    scenario: &Scenario,
    pod: &'a PodRow,
) -> Option<(&'static str, &'a str, Option<&'a str>)> {
    let (made_by, _) = pod.name.rsplit_once('-')?;
    let deployed = made_by.rsplit_once('-').filter(|(app, _)| {
        let mut all = rows(&scenario.deployments).0.into_iter();
        all.any(|d| d.namespace == pod.namespace && d.name == *app)
    });
    if let Some((_, hash)) = deployed {
        return Some(("ReplicaSet", made_by, Some(hash)));
    }
    let listed = |kind| {
        let sets = scenario.kinds.get(&kind).map_or(&[][..], Vec::as_slice);
        let mut sets = rows(sets).0.into_iter();
        sets.any(|s| s.name == made_by && s.namespace.as_ref() == Some(&pod.namespace))
    };
    if listed(ResourceKind::StatefulSet) {
        return Some(("StatefulSet", made_by, None));
    }
    listed(ResourceKind::DaemonSet).then_some(("DaemonSet", made_by, None))
}

fn pod_json(scenario: &Scenario, of: &ObjectRef, row: &PodRow) -> Value {
    let detail = scenario
        .pod_details
        .get(&(row.namespace.clone(), row.name.clone()));
    let containers = detail.map_or_else(|| containers_of(row), |d| d.containers.clone());
    let specs: Vec<Value> = containers
        .iter()
        .map(|c| container(app_of(&row.name), &c.name, &c.image))
        .collect();
    let statuses: Vec<Value> = containers
        .iter()
        .map(|c| {
            json!({
                "name": c.name, "image": c.image, "imageID": "", "ready": c.ready,
                "restartCount": c.restarts, "state": state(&c.state),
                "lastState": c.last_termination.as_ref().map_or_else(|| json!({}), state)
            })
        })
        .collect();
    let ready = if row.ready.ready == row.ready.total {
        "True"
    } else {
        "False"
    };
    let mut conditions = json!([
        {"type": "PodScheduled", "status": "True", "lastTransitionTime": time(row.created)},
        {"type": "Ready", "status": ready, "lastTransitionTime": time(row.created)}
    ]);
    let pod_ref = ObjectRef {
        context: of.context.clone(),
        namespace: Some(row.namespace.clone()),
        kind: ResourceKind::Pod,
        name: row.name.clone(),
    };
    let mut metadata = meta(&pod_ref, app_of(&row.name), row.created);
    if let Some((kind, name, hash)) = maker_of(scenario, row)
        && let Some(map) = metadata.as_object_mut()
    {
        let owner = json!([{"apiVersion": "apps/v1", "kind": kind, "name": name, "controller": true, "uid": "u"}]);
        map.insert("ownerReferences".to_owned(), owner);
        if let Some(labels) = map.get_mut("labels").and_then(Value::as_object_mut) {
            labels.extend(hash.map(|h| ("pod-template-hash".to_owned(), json!(h))));
        }
    }
    if let (Some(d), Some(map)) = (detail, metadata.as_object_mut()) {
        map.insert("labels".to_owned(), json!(d.labels));
        map.insert("annotations".to_owned(), json!(d.annotations));
        if let Some(o) = &d.owner {
            let owner = json!([{"apiVersion": "apps/v1", "kind": o.kind, "name": o.name, "controller": true, "uid": "u"}]);
            map.insert("ownerReferences".to_owned(), owner);
        }
        conditions = d
            .conditions
            .iter()
            .map(|c| {
                json!({"type": c.kind, "status": word(&c.status), "reason": c.reason,
                    "message": c.message})
            })
            .collect();
    }
    json!({
        "metadata": metadata,
        "spec": pod_spec(app_of(&row.name), &specs, row.node.as_deref()),
        "status": {"phase": word(&row.phase), "containerStatuses": statuses, "conditions": conditions}
    })
}

fn node_json(of: &ObjectRef, row: &NodeRow) -> Value {
    let conditions: Vec<Value> = row
        .conditions
        .iter()
        .map(|c| {
            json!({"type": c.kind, "status": word(&c.status), "reason": c.reason,
                "message": c.message, "lastTransitionTime": time(c.last_transition)})
        })
        .collect();
    let taints: Vec<Value> = row
        .taints
        .iter()
        .map(|t| json!({"key": t.key, "value": t.value, "effect": word(&t.effect)}))
        .collect();
    let size = json!({
        "cpu": row.allocatable_cpu_millis.map(|n| format!("{n}m")),
        "memory": row.allocatable_memory_bytes.map(|n| n.to_string()),
        "pods": row.allocatable_pods.map(|n| n.to_string())
    });
    let size: Value = size
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, v)| !v.is_null())
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect::<serde_json::Map<_, _>>()
        .into();
    let mut metadata = meta(of, "node", row.created);
    if let Some(map) = metadata.as_object_mut() {
        map.insert(
            "labels".to_owned(),
            json!({
                "kubernetes.io/hostname": row.name,
                "kubernetes.io/arch": "amd64",
                "kubernetes.io/os": "linux",
                "topology.kubernetes.io/zone": row.zone,
                "node.kubernetes.io/instance-type": "m-large",
                "tier": if row.name.starts_with("ip-10-4-2-57") { "edge" } else { "general" }
            }),
        );
    }
    json!({
        "metadata": metadata,
        "spec": {"podCIDR": "10.42.1.0/24", "taints": taints, "unschedulable": row.unschedulable},
        "status": {
            "conditions": conditions, "capacity": size, "allocatable": size,
            "addresses": [{"type": "InternalIP", "address": row.internal_ip}],
            "nodeInfo": {
                "operatingSystem": "linux", "architecture": "amd64",
                "kubeletVersion": row.kubelet_version, "containerRuntimeVersion": "containerd://2.1.4",
                "kernelVersion": "6.8.0-example", "osImage": "Example Linux 12"
            },
            "images": [{"names": ["registry.example.com/checkout-api:4.12.0"], "sizeBytes": 188_743_680}]
        }
    })
}

/// A column of the row as text, as far as it is one.
fn at(row: &KindRow, column: usize) -> &str {
    match row.cells.get(column) {
        Some(Cell::Text(t) | Cell::Status { label: t, .. }) => t,
        Some(_) | None => "",
    }
}

/// The spec and data of a generic list's object, from its row.
fn kind_json(of: &ObjectRef, row: &KindRow) -> Value {
    let metadata = meta(of, &of.name, row.created);
    let template = json!({
        "metadata": {"labels": {"app": of.name}},
        "spec": pod_spec(&of.name, &[container(&of.name, &of.name, &format!("registry.example.com/{}:1.0.0", of.name))], None)
    });
    let mut object = match of.kind {
        ResourceKind::StatefulSet => json!({"spec": {
            "serviceName": at(row, 3), "podManagementPolicy": "OrderedReady",
            "updateStrategy": {"type": "RollingUpdate"}, "revisionHistoryLimit": 10, "template": template}}),
        ResourceKind::DaemonSet => json!({"spec": {
            "updateStrategy": {"type": "RollingUpdate", "rollingUpdate": {"maxUnavailable": 1}},
            "template": template}}),
        ResourceKind::Job => {
            json!({"spec": {"backoffLimit": 4, "parallelism": 1, "template": template}})
        }
        ResourceKind::CronJob => {
            json!({"spec": {"schedule": at(row, 2), "concurrencyPolicy": "Forbid",
            "jobTemplate": {"spec": {"backoffLimit": 4, "template": template}}}})
        }
        ResourceKind::Service => json!({"spec": {"type": at(row, 2), "clusterIP": at(row, 3),
            "selector": {"app": of.name}, "sessionAffinity": "None", "ipFamilies": ["IPv4"],
            "ports": [{"name": "http", "port": 80, "targetPort": "http", "protocol": "TCP"}]}}),
        ResourceKind::Ingress => json!({"spec": {"ingressClassName": at(row, 2)}}),
        ResourceKind::NetworkPolicy => {
            json!({"spec": {"podSelector": {}, "policyTypes": [at(row, 3)]}})
        }
        ResourceKind::ConfigMap => {
            let keys = match row.cells.get(2) {
                Some(Cell::Number(n)) => *n,
                Some(_) | None => 0,
            };
            let data: serde_json::Map<String, Value> = (1..=keys)
                .map(|i| (format!("setting-{i}"), json!(format!("value {i}"))))
                .collect();
            json!({ "data": data })
        }
        ResourceKind::HorizontalPodAutoscaler => json!({"spec": {"minReplicas": 2,
            "behavior": {"scaleDown": {"stabilizationWindowSeconds": 300}}}}),
        ResourceKind::PersistentVolumeClaim => json!({"spec": {"accessModes": ["ReadWriteOnce"],
            "storageClassName": at(row, 5), "volumeMode": "Filesystem"}, "status": {"phase": at(row, 2)}}),
        ResourceKind::PersistentVolume => json!({"spec": {"capacity": {"storage": at(row, 1)},
            "persistentVolumeReclaimPolicy": at(row, 3), "volumeMode": "Filesystem"}}),
        ResourceKind::StorageClass => {
            json!({"provisioner": at(row, 1), "reclaimPolicy": at(row, 2),
            "volumeBindingMode": at(row, 3)})
        }
        ResourceKind::ServiceAccount => json!({"automountServiceAccountToken": false}),
        ResourceKind::RoleBinding | ResourceKind::ClusterRoleBinding => {
            json!({"roleRef": {"kind": "ClusterRole", "name": at(row, 3)}})
        }
        ResourceKind::Pod
        | ResourceKind::Namespace
        | ResourceKind::Event
        | ResourceKind::Deployment
        | ResourceKind::Node
        | ResourceKind::Secret => json!({}),
    };
    if let Some(map) = object.as_object_mut() {
        map.insert("metadata".to_owned(), metadata);
    }
    object
}

/// The scenario's object as the API would send it.
fn object(scenario: &Scenario, of: &ObjectRef) -> Option<Value> {
    let here = |ns: &str, name: &str| of.namespace.as_deref() == Some(ns) && of.name == name;
    match of.kind {
        ResourceKind::Pod => {
            let key = (of.namespace.clone()?, of.name.clone());
            let row = rows(&scenario.pods)
                .0
                .into_iter()
                .find(|p| here(&p.namespace, &p.name));
            let row = row.or_else(|| scenario.pod_details.get(&key).map(|d| &d.row))?;
            Some(pod_json(scenario, of, row))
        }
        ResourceKind::Node => {
            let row = rows(&scenario.nodes)
                .0
                .into_iter()
                .find(|n| n.name == of.name)?;
            Some(node_json(of, row))
        }
        ResourceKind::Deployment => {
            let row = rows(&scenario.deployments)
                .0
                .into_iter()
                .find(|d| here(&d.namespace, &d.name))?;
            let specs: Vec<Value> = row
                .images
                .iter()
                .map(|i| container(&row.name, &row.name, i))
                .collect();
            let conditions: Vec<Value> = row
                .conditions
                .iter()
                .map(|c| {
                    json!({"type": c.kind, "status": word(&c.status), "reason": c.reason,
                        "message": c.message, "lastTransitionTime": time(c.last_transition)})
                })
                .collect();
            Some(json!({
                "metadata": meta(of, &row.name, row.created),
                "spec": {"replicas": row.desired, "revisionHistoryLimit": 10, "progressDeadlineSeconds": 600,
                    "template": {"metadata": {"labels": {"app": row.name}}, "spec": pod_spec(&row.name, &specs, None)}},
                "status": {"conditions": conditions}
            }))
        }
        ResourceKind::Secret => {
            let row = rows(&scenario.secrets)
                .0
                .into_iter()
                .find(|s| here(&s.namespace, &s.name))?;
            Some(json!({ "metadata": meta(of, &row.name, row.created) }))
        }
        ResourceKind::Namespace | ResourceKind::Event => None,
        ResourceKind::StatefulSet
        | ResourceKind::DaemonSet
        | ResourceKind::Job
        | ResourceKind::CronJob
        | ResourceKind::Service
        | ResourceKind::Ingress
        | ResourceKind::NetworkPolicy
        | ResourceKind::ConfigMap
        | ResourceKind::HorizontalPodAutoscaler
        | ResourceKind::PersistentVolumeClaim
        | ResourceKind::PersistentVolume
        | ResourceKind::StorageClass
        | ResourceKind::ServiceAccount
        | ResourceKind::RoleBinding
        | ResourceKind::ClusterRoleBinding => {
            let found = rows(scenario.kinds.get(&of.kind)?).0;
            let row = found
                .into_iter()
                .find(|r| r.name == of.name && r.namespace == of.namespace)?;
            Some(kind_json(of, row))
        }
    }
}

fn endpoint_slice(of: &ObjectRef, pods: &[&PodRow]) -> Value {
    let ends: Vec<Value> = (17..)
        .zip(pods)
        .map(|(i, p)| {
            json!({"addresses": [format!("10.42.0.{i}")],
                "conditions": {"ready": p.status == "Running"},
                "targetRef": {"kind": "Pod", "name": p.name}})
        })
        .collect();
    json!({"metadata": {"namespace": of.namespace}, "endpoints": ends})
}

/// The `ReplicaSet`s the pods' names speak of, the oldest first.
fn replica_sets(pods: &[&PodRow]) -> Vec<Value> {
    let mut sets: Vec<(Option<SystemTime>, &str)> = pods
        .iter()
        .filter_map(|p| Some((p.created, p.name.rsplit_once('-')?.0)))
        .collect();
    sets.sort_unstable();
    sets.dedup_by_key(|(_, name)| *name);
    (1_u32..)
        .zip(sets)
        .map(|(i, (created, name))| {
            let mine: Vec<&&PodRow> = pods.iter().filter(|p| p.name.starts_with(name)).collect();
            let ready = mine.iter().filter(|p| p.status == "Running").count();
            json!({"metadata": {"name": name, "creationTimestamp": time(created),
                    "annotations": {"deployment.kubernetes.io/revision": i.to_string()}},
                "spec": {"replicas": mine.len()}, "status": {"readyReplicas": ready}})
        })
        .collect()
}

/// The namespace's pods and workloads, for a Secret or a `ConfigMap`.
fn users(scenario: &Scenario, of: &ObjectRef) -> UsersRead {
    let mut read = UsersRead::default();
    if !matches!(of.kind, ResourceKind::Secret | ResourceKind::ConfigMap) {
        return read;
    }
    for kind in USERS {
        let names: Vec<(Option<&String>, &String)> = if kind == ResourceKind::Pod {
            let pods = rows(&scenario.pods).0.into_iter();
            pods.map(|p| (Some(&p.namespace), &p.name)).collect()
        } else if kind == ResourceKind::Deployment {
            let all = rows(&scenario.deployments).0.into_iter();
            all.map(|d| (Some(&d.namespace), &d.name)).collect()
        } else {
            let steps = scenario.kinds.get(&kind).map_or(&[][..], Vec::as_slice);
            let all = rows(steps).0.into_iter();
            all.map(|r| (r.namespace.as_ref(), &r.name)).collect()
        };
        for (namespace, name) in names {
            let user = ObjectRef {
                context: of.context.clone(),
                namespace: namespace.cloned(),
                kind,
                name: name.clone(),
            };
            if user.namespace == of.namespace
                && let Some(found) = object(scenario, &user)
            {
                read.objects.push((kind, found));
            }
        }
    }
    read
}

/// The objects around one, from the scenario's pods. A pod belongs to the workload its name
/// starts with, which holds in a fixture.
fn related(scenario: &Scenario, of: &ObjectRef) -> Related {
    let (all, missing) = rows(&scenario.pods);
    let node = of.kind == ResourceKind::Node;
    let prefix = format!("{}-", of.name);
    let pods: Vec<&PodRow> = all
        .into_iter()
        .filter(|p| {
            if node {
                p.node.as_deref() == Some(of.name.as_str())
            } else if of.kind == ResourceKind::PersistentVolumeClaim {
                of.namespace.as_deref() == Some(&p.namespace)
                    && (of.name == p.name || of.name == format!("data-{}", p.name))
            } else {
                of.namespace.as_deref() == Some(&p.namespace) && p.name.starts_with(&prefix)
            }
        })
        .collect();
    let mut usage = Usage::new();
    for (i, p) in (0_u64..).zip(&pods) {
        if p.status == "Running" {
            usage.insert(
                (p.namespace.clone(), p.name.clone()),
                (40 + i * 7, (120 + i * 9) << 20),
            );
        }
    }
    let mut json: Vec<Value> = pods.iter().map(|p| pod_json(scenario, of, p)).collect();
    let others = if of.kind == ResourceKind::Service {
        vec![endpoint_slice(of, &pods)]
    } else if of.kind == ResourceKind::Deployment {
        replica_sets(&pods)
    } else {
        Vec::new()
    };
    if of.kind == ResourceKind::PersistentVolumeClaim {
        for p in &mut json {
            if let Some(v) = p.pointer_mut("/spec/volumes") {
                *v = json!([{"name": "data", "persistentVolumeClaim": {"claimName": of.name}}]);
            }
        }
    }
    Related {
        users: users(scenario, of),
        // A fixture that could not read some namespaces may miss any workload's pods in them.
        pods: Ok(PodsRead {
            pods: json,
            missing: if node { missing } else { Vec::new() },
        }),
        usage: if scenario.metrics.is_some() {
            Ok(usage)
        } else {
            Err("no metrics server".to_owned())
        },
        others: Ok(others),
        role: Ok(
            json!({"rules": [{"verbs": ["get", "list", "watch"], "apiGroups": [""],
            "resources": ["pods", "services"]}]}),
        ),
    }
}

/// What a message about the object names.
pub(super) fn target(of: &DetailsTarget) -> Target {
    match of {
        DetailsTarget::Object(of) => target_of(of),
        DetailsTarget::Custom(of) => custom::target(of),
    }
}

/// An object in full.
pub(super) fn object_details(
    scenario: &Scenario,
    of: &DetailsTarget,
) -> QueryResult<ObjectDetails> {
    match of {
        DetailsTarget::Object(of) => built_in(scenario, of),
        DetailsTarget::Custom(of) => super::details_custom::custom_details(scenario, of),
    }
}

/// Whether the scenario holds an object of `kind` in `namespace`, or `None` when it has no rows of
/// that kind to say (an unscripted kind is unknown, never missing: rule A1).
fn holds(scenario: &Scenario, kind: ReferenceKind, namespace: &str, name: &str) -> Option<bool> {
    if scenario
        .problems
        .present
        .iter()
        .any(|(k, ns, n)| *k == kind && ns == namespace && n == name)
    {
        return Some(true);
    }
    let wanted = match kind {
        ReferenceKind::Secret => {
            let found = rows(&scenario.secrets).0;
            return (!found.is_empty()).then(|| {
                found
                    .iter()
                    .any(|s| s.namespace == namespace && s.name == name)
            });
        }
        // Every namespace has a `default` ServiceAccount (Kubernetes docs, "Service Accounts").
        ReferenceKind::ServiceAccount if name == "default" => return Some(true),
        ReferenceKind::ConfigMap => ResourceKind::ConfigMap,
        ReferenceKind::ServiceAccount => ResourceKind::ServiceAccount,
        ReferenceKind::Service => ResourceKind::Service,
        ReferenceKind::StorageClass | ReferenceKind::Role => return None,
    };
    let steps = scenario.kinds.get(&wanted)?;
    let found = rows(steps).0;
    (!found.is_empty()).then(|| {
        found
            .iter()
            .any(|r| r.namespace.as_deref() == Some(namespace) && r.name == name)
    })
}

/// The References section, from what the scenario holds.
fn references(
    scenario: &Scenario,
    of: &ObjectRef,
    object: &Value,
) -> Option<kubecortex_core::DetailsSection> {
    if !references::has_references(of.kind) {
        return None;
    }
    let namespace = of.namespace.as_deref()?;
    let refs = references::extract(of.kind, object);
    if refs.is_empty() {
        return None;
    }
    let found = refs
        .iter()
        .map(|r| {
            let presence = match holds(scenario, r.kind, namespace, &r.name) {
                Some(true) => Presence::Found,
                Some(false) => Presence::Missing,
                None => Presence::Unknown {
                    reason: "the fixture has no list of these".to_owned(),
                },
            };
            ((r.kind, r.name.clone()), presence)
        })
        .collect();
    Some(references::section_of(&refs, &found))
}

/// An object of a built-in kind. One with no row is an error, as a deleted object is.
fn built_in(scenario: &Scenario, of: &ObjectRef) -> QueryResult<ObjectDetails> {
    let Some(object) = object(scenario, of) else {
        return QueryResult::Error(QueryError {
            kind: QueryErrorKind::Other,
            target: target_of(of),
            message: format!("no {} {} in the fixture", of.kind, of.name),
        });
    };
    let (mut value, missing) = build(of, &object, &related(scenario, of));
    let mut at = usize::from(!value.sections.is_empty());
    if let Some(refs) = references(scenario, of, &object) {
        value.sections.insert(at, refs);
        at += 1;
    }
    // What the scenario says the cluster keeps of its past; an object it says nothing of has no
    // History section, as the demo's other panes did before Wave 37.
    if let Some((_, reads)) = scenario
        .problems
        .history
        .iter()
        .find(|(o, _)| o.kind == of.kind && o.namespace == of.namespace && o.name == of.name)
    {
        let past = crate::kube_backend::details::history::section_of(of, &object, reads);
        value.sections.insert(at.min(value.sections.len()), past);
    }
    QueryResult::Value(Snapshot {
        value,
        freshness: Freshness::Snapshot {
            at: fixture_epoch(),
        },
        scope: if missing.is_empty() {
            ResultScope::Complete
        } else {
            ResultScope::Partial { missing }
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use kubecortex_core::{ContextId, DetailsPart};
    use std::time::Duration;

    #[test]
    fn a_deployment_of_the_demo_lists_its_references_from_what_the_scenario_holds() {
        // provenance: derived by reading the demo's inputs (not our output): the pod template
        // above names the ServiceAccount `default` (every namespace has one, Kubernetes docs
        // "Service Accounts"), Secret `payments-gateway-db` (env `DB_PASSWORD`), and ConfigMap
        // `gateway-config` twice (envFrom and a volume) and the image pull Secret `registry-pull`;
        // the demo lists a Secret `payments-gateway-db` and a ConfigMap `gateway-config` in
        // namespace `payments`, and `registry-pull` only in `checkout` (`demo_kinds::secrets`),
        // so exactly that one is missing here.
        let contexts = super::super::demo::contexts(Duration::from_secs(20));
        let (info, scenario) = contexts
            .iter()
            .find(|(i, _)| i.id.0 == "staging-eu")
            .expect("staging");
        // Only what the demo's lists show: the extra objects the scenario says exist (so the
        // panes of the demo read "all found") are left out of this derivation.
        let mut scenario = scenario.clone();
        scenario.problems.present.clear();
        let scenario = &scenario;
        let of = ObjectRef {
            context: info.id.clone(),
            namespace: Some("payments".to_owned()),
            kind: ResourceKind::Deployment,
            name: "payments-gateway".to_owned(),
        };
        let QueryResult::Value(found) = built_in(scenario, &of) else {
            panic!("no details");
        };
        let refs = found
            .value
            .sections
            .iter()
            .find(|s| s.title == "References")
            .expect("a References section");
        assert_eq!(refs.gist, "1 missing");
        assert!(refs.parts.iter().any(|p| matches!(p,
            kubecortex_core::DetailsPart::Note(n) if n.starts_with("Secret registry-pull does not exist"))));
    }

    #[test]
    fn every_row_of_the_demo_has_details_and_its_pods_read_as_their_rows() {
        // provenance: derived: the Pods screen and a pane's Pods section show the same pod, so
        // the same ready count, restarts and status word.
        let contexts = super::super::demo::contexts(Duration::from_secs(20));
        let (info, scenario) = contexts
            .iter()
            .find(|(i, _)| i.id.0 == "staging-eu")
            .expect("staging");
        let id: &ContextId = &info.id;
        let of = |kind, namespace: Option<String>, name: &str| ObjectRef {
            context: id.clone(),
            namespace,
            kind,
            name: name.to_owned(),
        };
        let mut all = Vec::new();
        for p in rows(&scenario.pods).0 {
            all.push(of(ResourceKind::Pod, Some(p.namespace.clone()), &p.name));
        }
        for (kind, steps) in &scenario.kinds {
            for r in rows(steps).0 {
                all.push(of(*kind, r.namespace.clone(), &r.name));
            }
        }
        for s in rows(&scenario.secrets).0 {
            all.push(of(ResourceKind::Secret, Some(s.namespace.clone()), &s.name));
        }
        let mut seen = 0;
        for n in rows(&scenario.nodes).0 {
            let node = of(ResourceKind::Node, None, &n.name);
            let QueryResult::Value(found) = built_in(scenario, &node) else {
                panic!("{} has no details", n.name);
            };
            for part in found.value.sections.iter().flat_map(|s| &s.parts) {
                let DetailsPart::Pods(table) = part else {
                    continue;
                };
                for p in &table.pods {
                    seen += 1;
                    let row = rows(&scenario.pods)
                        .0
                        .into_iter()
                        .find(|r| r.name == p.row.name);
                    assert_eq!(Some(&p.row), row);
                }
            }
        }
        assert!(seen > 0);
        for target in &all {
            let found = built_in(scenario, target);
            assert!(
                matches!(found, QueryResult::Value(_)),
                "{target:?}: {found:?}"
            );
        }
    }
}
