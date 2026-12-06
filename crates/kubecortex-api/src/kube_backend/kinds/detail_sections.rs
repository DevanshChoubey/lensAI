//! The kind-specific sections of the detail panels, as pure functions of the objects read
//! (rules A1, A8, C5). Reading the objects and the secondary lists is `detail`'s job; nothing
//! here contacts a cluster, so every section is testable from hand-written objects.

use super::common::{text, unknown};
use super::network_rows::{EndpointCounts, policy_types};
use kubecortex_core::{
    Cell, ContextId, DetailSection, ObjectLink, ObjectRef, ResourceKind, SectionBody, Tone,
};
use kubecortex_kube::k8s_openapi::api::autoscaling::v2::HorizontalPodAutoscaler;
use kubecortex_kube::k8s_openapi::api::batch::v1::{CronJob, Job};
use kubecortex_kube::k8s_openapi::api::core::v1::{
    ConfigMap, PersistentVolume, PersistentVolumeClaim, Pod, Service, ServiceAccount,
};
use kubecortex_kube::k8s_openapi::api::discovery::v1::EndpointSlice;
use kubecortex_kube::k8s_openapi::api::networking::v1::{Ingress, NetworkPolicy};
use kubecortex_kube::k8s_openapi::api::rbac::v1::{ClusterRoleBinding, RoleBinding, Subject};
use kubecortex_kube::k8s_openapi::api::storage::v1::StorageClass;
use kubecortex_kube::k8s_openapi::apimachinery::pkg::util::intstr::IntOrString;
use std::time::SystemTime;

/// A section of rows.
pub(super) fn rows_section(title: &str, columns: &[&str], rows: Vec<Vec<Cell>>) -> DetailSection {
    DetailSection {
        title: title.to_owned(),
        body: SectionBody::Rows {
            columns: columns.iter().map(|c| (*c).to_owned()).collect(),
            rows,
        },
    }
}

/// A section of one sentence.
pub(super) fn note(title: &str, sentence: impl Into<String>) -> DetailSection {
    DetailSection {
        title: title.to_owned(),
        body: SectionBody::Note(sentence.into()),
    }
}

fn links(title: &str, links: Vec<ObjectLink>) -> DetailSection {
    DetailSection {
        title: title.to_owned(),
        body: SectionBody::Links(links),
    }
}

/// A link to an object of the same context.
pub(super) fn link(
    context: &ContextId,
    kind: ResourceKind,
    namespace: Option<&str>,
    name: &str,
    tone: Option<Tone>,
) -> ObjectLink {
    ObjectLink {
        target: ObjectRef {
            context: context.clone(),
            namespace: namespace.map(str::to_owned),
            kind,
            name: name.to_owned(),
        },
        label: name.to_owned(),
        tone,
        detail: None,
    }
}

/// The colour of a pod in a list of a workload's pods; `None` for a phase this does not know.
pub(super) fn pod_tone(pod: &Pod) -> Option<Tone> {
    let status = pod.status.as_ref()?;
    match status.phase.as_deref()? {
        "Running" => {
            let ready = status
                .conditions
                .iter()
                .flatten()
                .any(|c| c.type_ == "Ready" && c.status == "True");
            Some(if ready { Tone::Ok } else { Tone::Warn })
        }
        "Succeeded" => Some(Tone::Idle),
        "Pending" => Some(Tone::Warn),
        "Failed" => Some(Tone::Bad),
        _ => None,
    }
}

/// Pods as links, sorted by name. An empty list says so in words: no pods is a fact here, the
/// list having been read in full.
pub(super) fn pods_section(context: &ContextId, namespace: &str, pods: &[Pod]) -> DetailSection {
    let mut items: Vec<ObjectLink> = pods
        .iter()
        .filter_map(|p| {
            let name = p.metadata.name.as_deref()?;
            Some(link(
                context,
                ResourceKind::Pod,
                Some(namespace),
                name,
                pod_tone(p),
            ))
        })
        .collect();
    items.sort_by(|a, b| a.label.cmp(&b.label));
    if items.is_empty() {
        return note("Pods", "No pod matches the selector.");
    }
    links("Pods", items)
}

fn port_text(port: Option<&IntOrString>) -> String {
    match port {
        Some(IntOrString::Int(n)) => n.to_string(),
        Some(IntOrString::String(s)) => s.clone(),
        None => String::new(),
    }
}

/// A service's ports: name, port, target port, protocol, node port.
pub(super) fn service_ports(service: &Service) -> Option<DetailSection> {
    let ports = service
        .spec
        .as_ref()?
        .ports
        .as_ref()
        .filter(|p| !p.is_empty())?;
    let rows = ports
        .iter()
        .map(|p| {
            vec![
                super::common::text_or_none(p.name.as_deref()),
                u64::try_from(p.port)
                    .map_or_else(|_| unknown("the port is negative"), Cell::Number),
                match p.target_port.as_ref() {
                    Some(t) => text(port_text(Some(t))),
                    None => Cell::None,
                },
                text(p.protocol.clone().unwrap_or_else(|| "TCP".to_owned())),
                p.node_port
                    .map_or(Cell::None, |n| Cell::Text(n.to_string())),
            ]
        })
        .collect();
    Some(rows_section(
        "Ports",
        &["Name", "Port", "Target port", "Protocol", "Node port"],
        rows,
    ))
}

/// The ready and total endpoints of the slices that name this service.
pub(super) fn endpoint_counts(slices: &[EndpointSlice]) -> Result<Option<EndpointCounts>, String> {
    let mut sum: Option<EndpointCounts> = None;
    for slice in slices {
        let c = super::watch::slice_counts(slice)?;
        let entry = sum.get_or_insert(EndpointCounts { ready: 0, total: 0 });
        entry.ready = entry.ready.saturating_add(c.ready);
        entry.total = entry.total.saturating_add(c.total);
    }
    Ok(sum)
}

/// The pods behind a service, from its `EndpointSlices`: green when ready, red when not. An
/// endpoint that does not point at a pod is counted in a sentence, not dropped silently.
pub(super) fn endpoints_sections(
    context: &ContextId,
    namespace: &str,
    slices: &[EndpointSlice],
) -> Vec<DetailSection> {
    let mut items = Vec::new();
    let mut others = 0_usize;
    for endpoint in slices.iter().flat_map(|s| s.endpoints.iter()) {
        let pod = endpoint
            .target_ref
            .as_ref()
            .filter(|r| r.kind.as_deref() == Some("Pod"))
            .and_then(|r| r.name.as_deref());
        match pod {
            Some(name) => {
                // An absent `ready` "should be interpreted as true" (`EndpointSlice` v1).
                let ready = endpoint.conditions.as_ref().and_then(|c| c.ready) != Some(false);
                let tone = if ready { Tone::Ok } else { Tone::Bad };
                let mut item = link(
                    context,
                    ResourceKind::Pod,
                    Some(namespace),
                    name,
                    Some(tone),
                );
                // The endpoint's address, as the API gave it (an `EndpointSlice` endpoint has at
                // least one; the first is the one shown).
                item.detail = endpoint.addresses.first().cloned();
                items.push(item);
            }
            None => others += 1,
        }
    }
    items.sort_by(|a, b| a.label.cmp(&b.label));
    let mut sections = Vec::new();
    if items.is_empty() && others == 0 {
        sections.push(note("Endpoints", "No endpoints."));
    }
    if !items.is_empty() {
        sections.push(links("Endpoints", items));
    }
    if others > 0 {
        sections.push(note(
            "Other endpoints",
            format!("{others} endpoints do not point at a pod."),
        ));
    }
    sections
}

/// What a Job's `Failed` condition says, when it has failed.
pub(super) fn job_failure(job: &Job) -> Option<DetailSection> {
    let failed = job
        .status
        .as_ref()?
        .conditions
        .iter()
        .flatten()
        .find(|c| c.type_ == "Failed" && c.status == "True")?;
    let reason = failed.reason.as_deref().unwrap_or("Failed");
    Some(note(
        "Failure",
        match failed.message.as_deref() {
            Some(m) => format!("{reason}: {m}"),
            None => reason.to_owned(),
        },
    ))
}

/// The result of a job as a status cell: complete, failed or still running.
fn job_result(job: &Job) -> Cell {
    let has = |kind: &str| {
        job.status
            .as_ref()
            .and_then(|s| s.conditions.as_ref())
            .is_some_and(|c| c.iter().any(|c| c.type_ == kind && c.status == "True"))
    };
    let (tone, label) = if has("Failed") {
        (Tone::Bad, "Failed")
    } else if has("Complete") {
        (Tone::Ok, "Complete")
    } else {
        (Tone::Warn, "Running")
    };
    Cell::Status {
        tone,
        label: label.to_owned(),
    }
}

/// The most recent jobs a cron job created (owner reference), newest first, at most `limit`.
pub(super) fn recent_jobs(cron: &CronJob, jobs: &[Job], limit: usize) -> DetailSection {
    let name = cron.metadata.name.as_deref().unwrap_or_default();
    let mut mine: Vec<(&Job, Option<SystemTime>)> = jobs
        .iter()
        .filter(|j| {
            j.metadata
                .owner_references
                .iter()
                .flatten()
                .any(|o| o.kind == "CronJob" && o.name == name)
        })
        .map(|j| {
            (
                j,
                super::common::time_of(j.metadata.creation_timestamp.as_ref(), "")
                    .ok()
                    .flatten(),
            )
        })
        .collect();
    mine.sort_by(|a, b| {
        b.1.cmp(&a.1)
            .then_with(|| b.0.metadata.name.cmp(&a.0.metadata.name))
    });
    if mine.is_empty() {
        return note("Recent jobs", "This cron job has not created a job yet.");
    }
    let rows = mine
        .into_iter()
        .take(limit)
        .map(|(job, at)| {
            vec![
                text(job.metadata.name.clone().unwrap_or_default()),
                at.map_or_else(|| unknown("no creation time"), Cell::Time),
                job_result(job),
            ]
        })
        .collect();
    rows_section("Recent jobs", &["Job", "Started", "Result"], rows)
}

fn backend_text(
    backend: &kubecortex_kube::k8s_openapi::api::networking::v1::IngressBackend,
) -> String {
    match (&backend.service, &backend.resource) {
        (Some(s), _) => {
            let port = s
                .port
                .as_ref()
                .map_or_else(String::new, |p| match (&p.name, p.number) {
                    (Some(n), _) => format!(":{n}"),
                    (None, Some(n)) => format!(":{n}"),
                    (None, None) => String::new(),
                });
            format!("{}{port}", s.name)
        }
        (None, Some(r)) => format!("{}/{}", r.kind, r.name),
        (None, None) => String::new(),
    }
}

/// An ingress's rules (host, path, path type, backend) and the secrets of its TLS entries.
pub(super) fn ingress_sections(context: &ContextId, ingress: &Ingress) -> Vec<DetailSection> {
    let namespace = ingress.metadata.namespace.as_deref();
    let Some(spec) = ingress.spec.as_ref() else {
        return vec![note("Rules", "The ingress has no spec.")];
    };
    let mut rows = Vec::new();
    for rule in spec.rules.iter().flatten() {
        let host = super::common::text_or_none(rule.host.as_deref());
        for path in rule.http.iter().flat_map(|h| h.paths.iter()) {
            rows.push(vec![
                host.clone(),
                text(path.path.clone().unwrap_or_else(|| "/".to_owned())),
                text(path.path_type.clone()),
                text(backend_text(&path.backend)),
            ]);
        }
    }
    let mut out = Vec::new();
    if let Some(b) = spec.default_backend.as_ref() {
        rows.push(vec![
            Cell::None,
            text("(default)"),
            Cell::None,
            text(backend_text(b)),
        ]);
    }
    out.push(if rows.is_empty() {
        note("Rules", "The ingress has no rules.")
    } else {
        rows_section("Rules", &["Host", "Path", "Path type", "Backend"], rows)
    });
    let tls: Vec<ObjectLink> = spec
        .tls
        .iter()
        .flatten()
        .filter_map(|t| {
            let name = t.secret_name.as_deref()?;
            let mut l = link(context, ResourceKind::Secret, namespace, name, None);
            let hosts = t.hosts.iter().flatten().cloned().collect::<Vec<_>>();
            if !hosts.is_empty() {
                l.label = format!("{name} ({})", hosts.join(", "));
            }
            Some(l)
        })
        .collect();
    if !tls.is_empty() {
        out.push(links("TLS", tls));
    }
    out
}

fn kind_of_target(kind: &str) -> Option<ResourceKind> {
    match kind {
        "Deployment" => Some(ResourceKind::Deployment),
        "StatefulSet" => Some(ResourceKind::StatefulSet),
        _ => None,
    }
}

fn metric_target(
    target: &kubecortex_kube::k8s_openapi::api::autoscaling::v2::MetricTarget,
) -> String {
    if let Some(n) = target.average_utilization {
        return format!("{n}% average");
    }
    if let Some(q) = target.average_value.as_ref() {
        return format!("{} average", q.0);
    }
    target
        .value
        .as_ref()
        .map_or_else(String::new, |q| q.0.clone())
}

fn condition_tone(kind: &str, status: &str) -> Tone {
    match (kind, status) {
        ("ScalingLimited", "True") => Tone::Warn,
        ("ScalingLimited", "False") | (_, "True") => Tone::Ok,
        (_, "False") => Tone::Bad,
        _ => Tone::Warn,
    }
}

/// An autoscaler's target, its metric targets and its conditions.
pub(super) fn hpa_sections(
    context: &ContextId,
    hpa: &HorizontalPodAutoscaler,
) -> Vec<DetailSection> {
    let namespace = hpa.metadata.namespace.as_deref();
    let Some(spec) = hpa.spec.as_ref() else {
        return vec![note("Target", "The autoscaler has no spec.")];
    };
    let reference = &spec.scale_target_ref;
    let mut out = vec![match kind_of_target(&reference.kind) {
        Some(kind) => links(
            "Target",
            vec![link(context, kind, namespace, &reference.name, None)],
        ),
        None => note(
            "Target",
            format!("{}/{} has no detail view.", reference.kind, reference.name),
        ),
    }];
    let rows: Vec<Vec<Cell>> = spec
        .metrics
        .iter()
        .flatten()
        .map(|m| {
            let (name, target) = match (
                &m.resource,
                &m.pods,
                &m.object,
                &m.external,
                &m.container_resource,
            ) {
                (Some(r), ..) => (r.name.clone(), metric_target(&r.target)),
                (None, Some(p), ..) => (p.metric.name.clone(), metric_target(&p.target)),
                (None, None, Some(o), ..) => (o.metric.name.clone(), metric_target(&o.target)),
                (None, None, None, Some(e), _) => (e.metric.name.clone(), metric_target(&e.target)),
                (None, None, None, None, Some(c)) => (c.name.clone(), metric_target(&c.target)),
                (None, None, None, None, None) => (m.type_.clone(), String::new()),
            };
            vec![text(m.type_.clone()), text(name), text(target)]
        })
        .collect();
    if !rows.is_empty() {
        out.push(rows_section("Metrics", &["Type", "Name", "Target"], rows));
    }
    let pills: Vec<(Tone, String)> = hpa
        .status
        .iter()
        .flat_map(|s| s.conditions.iter().flatten())
        .map(|c| {
            let label = c
                .reason
                .as_deref()
                .map_or_else(|| c.type_.clone(), |r| format!("{}: {r}", c.type_));
            (condition_tone(&c.type_, &c.status), label)
        })
        .collect();
    if !pills.is_empty() {
        out.push(DetailSection {
            title: "Conditions".to_owned(),
            body: SectionBody::Pills(pills),
        });
    }
    out
}

/// The volume a claim is bound to.
pub(super) fn pvc_sections(context: &ContextId, pvc: &PersistentVolumeClaim) -> Vec<DetailSection> {
    let volume = pvc
        .spec
        .as_ref()
        .and_then(|s| s.volume_name.as_deref())
        .filter(|v| !v.is_empty());
    vec![match volume {
        Some(name) => links(
            "Volume",
            vec![link(
                context,
                ResourceKind::PersistentVolume,
                None,
                name,
                None,
            )],
        ),
        None => note("Volume", "The claim is not bound to a volume."),
    }]
}

/// The claim a volume is bound to.
pub(super) fn pv_sections(context: &ContextId, pv: &PersistentVolume) -> Vec<DetailSection> {
    let claim = pv.spec.as_ref().and_then(|s| s.claim_ref.as_ref());
    vec![
        match claim.and_then(|c| Some((c.namespace.as_deref()?, c.name.as_deref()?))) {
            Some((ns, name)) => links(
                "Claim",
                vec![link(
                    context,
                    ResourceKind::PersistentVolumeClaim,
                    Some(ns),
                    name,
                    None,
                )],
            ),
            None => note("Claim", "The volume is not bound to a claim."),
        },
    ]
}

/// A storage class's parameters, sorted by key.
pub(super) fn storage_class_sections(class: &StorageClass) -> Vec<DetailSection> {
    let rows: Vec<Vec<Cell>> = class
        .parameters
        .iter()
        .flatten()
        .map(|(k, v)| vec![text(k.clone()), text(v.clone())])
        .collect();
    vec![if rows.is_empty() {
        note("Parameters", "The class sets no parameters.")
    } else {
        rows_section("Parameters", &["Key", "Value"], rows)
    }]
}

/// A config map's keys and their sizes in bytes (values are not shown here).
pub(super) fn config_map_sections(map: &ConfigMap) -> Vec<DetailSection> {
    let size =
        |n: usize| u64::try_from(n).map_or_else(|_| unknown("too large to count"), Cell::Number);
    let mut rows: Vec<(String, usize)> = map
        .data
        .iter()
        .flatten()
        .map(|(k, v)| (k.clone(), v.len()))
        .chain(
            map.binary_data
                .iter()
                .flatten()
                .map(|(k, v)| (k.clone(), v.0.len())),
        )
        .collect();
    rows.sort();
    vec![if rows.is_empty() {
        note("Keys", "The config map has no keys.")
    } else {
        rows_section(
            "Keys",
            &["Key", "Bytes"],
            rows.into_iter()
                .map(|(k, n)| vec![text(k), size(n)])
                .collect(),
        )
    }]
}

/// What a network policy does, in words: the pods it selects and what it lets through.
pub(super) fn network_policy_sections(policy: &NetworkPolicy) -> Vec<DetailSection> {
    let Some(spec) = policy.spec.as_ref() else {
        return vec![note("Effect", "The policy has no spec.")];
    };
    let types = policy_types(policy);
    let count = |rules: Option<usize>| rules.unwrap_or(0);
    let ingress = count(spec.ingress.as_ref().map(Vec::len));
    let egress = count(spec.egress.as_ref().map(Vec::len));
    let mut parts = Vec::new();
    for kind in &types {
        let (rules, word) = if kind == "Egress" {
            (egress, "egress")
        } else {
            (ingress, "ingress")
        };
        parts.push(if rules == 0 {
            format!("denies all {word} traffic to the selected pods")
        } else {
            format!("allows {word} traffic matching {rules} rule(s) and denies the rest")
        });
    }
    vec![note(
        "Effect",
        format!("For the selected pods the policy {}.", parts.join("; and ")),
    )]
}

fn subject_row(subject: &Subject) -> Vec<Cell> {
    vec![
        text(subject.kind.clone()),
        text(subject.name.clone()),
        super::common::text_or_none(subject.namespace.as_deref()),
    ]
}

/// The subjects of a binding.
pub(super) fn subjects_section(subjects: Option<&Vec<Subject>>) -> DetailSection {
    match subjects.filter(|s| !s.is_empty()) {
        Some(list) => rows_section(
            "Subjects",
            &["Kind", "Name", "Namespace"],
            list.iter().map(subject_row).collect(),
        ),
        None => note("Subjects", "The binding has no subjects."),
    }
}

/// The role bindings that name a service account as a subject: the role and which binding
/// grants it, with the count of distinct roles as the "Bound roles" cell (rule A8).
pub(super) fn bound_role_rows(
    namespace: &str,
    name: &str,
    role_bindings: &[RoleBinding],
    cluster_bindings: &[ClusterRoleBinding],
) -> (DetailSection, Cell) {
    let names = |subjects: Option<&Vec<Subject>>| {
        subjects.into_iter().flatten().any(|s| {
            s.kind == "ServiceAccount"
                && s.name == name
                && s.namespace.as_deref() == Some(namespace)
        })
    };
    let mut granted: Vec<(String, String)> = Vec::new();
    for b in role_bindings.iter().filter(|b| names(b.subjects.as_ref())) {
        let ns = b.metadata.namespace.as_deref().unwrap_or_default();
        let binding = b.metadata.name.as_deref().unwrap_or_default();
        granted.push((
            format!("{}/{}", b.role_ref.kind, b.role_ref.name),
            format!("RoleBinding {ns}/{binding}"),
        ));
    }
    for b in cluster_bindings
        .iter()
        .filter(|b| names(b.subjects.as_ref()))
    {
        let binding = b.metadata.name.as_deref().unwrap_or_default();
        granted.push((
            format!("{}/{}", b.role_ref.kind, b.role_ref.name),
            format!("ClusterRoleBinding {binding}"),
        ));
    }
    granted.sort();
    let mut roles: Vec<&str> = granted.iter().map(|(r, _)| r.as_str()).collect();
    roles.dedup();
    let count = u64::try_from(roles.len())
        .map_or_else(|_| unknown("too many roles to count"), Cell::Number);
    if granted.is_empty() {
        return (
            note(
                "Bound roles",
                "No binding names this service account as a subject.",
            ),
            count,
        );
    }
    let rows = granted
        .into_iter()
        .map(|(r, b)| vec![text(r), text(b)])
        .collect();
    (
        rows_section("Bound roles", &["Role", "Granted by"], rows),
        count,
    )
}

/// The image pull secrets a service account lists.
pub(super) fn pull_secrets_section(
    context: &ContextId,
    account: &ServiceAccount,
) -> Option<DetailSection> {
    let namespace = account.metadata.namespace.as_deref();
    let items: Vec<ObjectLink> = account
        .image_pull_secrets
        .iter()
        .flatten()
        .map(|s| link(context, ResourceKind::Secret, namespace, &s.name, None))
        .collect();
    (!items.is_empty()).then(|| links("Image pull secrets", items))
}
