//! The sections only one kind has. Every remaining `spec` and `status` field follows them, so a
//! pane misses nothing the API reported.

use super::pod_spec::{container_sections, rest_of_spec, template};
use super::pods::{conditions, key, pods_section};
use super::text::{
    SectionExt, and_rest, fact, heading, inline, quantity, rest, section, text, value_or_empty,
};
use super::used_by::used_by;
use super::{Related, int, items, obj, parse_time, requests, str_of};
use kubecortex_core::{
    DetailsFact, DetailsPart, DetailsSection, DetailsValue, ObjectRef, ResourceKind, ShareUnit,
    Tone,
};
use kubecortex_kube::k8s_openapi::serde_json::Value;
use std::collections::BTreeMap;

/// A kind's sections: those before the labels, and those after.
#[derive(Default)]
pub(super) struct Sections {
    pub(super) first: Vec<DetailsSection>,
    pub(super) then: Vec<DetailsSection>,
}

pub(super) fn sections(
    of: &ObjectRef,
    object: &Value,
    related: &Related,
    missing: &mut Vec<String>,
    not_set: &mut Vec<String>,
) -> Sections {
    match of.kind {
        ResourceKind::Node => node(object, related, missing, not_set),
        ResourceKind::Pod => pod(of, object),
        ResourceKind::Deployment
        | ResourceKind::StatefulSet
        | ResourceKind::DaemonSet
        | ResourceKind::Job
        | ResourceKind::CronJob => workload(of, object, related, missing),
        ResourceKind::Service => service(object, related, missing, not_set),
        ResourceKind::ConfigMap => config_map(object, used_by(of, related, missing)),
        ResourceKind::RoleBinding | ResourceKind::ClusterRoleBinding => {
            binding(object, related, missing)
        }
        ResourceKind::PersistentVolumeClaim => claim(object, related, missing),
        // Read as metadata alone: everything else in a Secret is or describes its values.
        ResourceKind::Secret => Sections {
            first: vec![used_by(of, related, missing)],
            then: Vec::new(),
        },
        // The pane already draws these as tables, from the same object.
        ResourceKind::Ingress => general(object, &["rules", "tls"], "Settings"),
        ResourceKind::HorizontalPodAutoscaler => {
            general(object, &["metrics", "scaleTargetRef"], "Settings")
        }
        ResourceKind::StorageClass => general(object, &["parameters"], "Settings"),
        ResourceKind::Namespace
        | ResourceKind::Event
        | ResourceKind::NetworkPolicy
        | ResourceKind::PersistentVolume
        | ResourceKind::ServiceAccount => general(object, &[], "Settings"),
    }
}

fn facts_section(title: &str, facts: Vec<DetailsFact>) -> Option<DetailsSection> {
    (!facts.is_empty()).then(|| {
        section(
            title,
            facts.len().to_string(),
            vec![DetailsPart::Facts(facts)],
        )
    })
}

/// The settings a kind has no section for, its conditions and what its controller reported.
fn general(object: &Value, shown: &[&str], title: &str) -> Sections {
    let mut skip = vec!["apiVersion", "kind", "metadata", "spec", "status"];
    skip.extend(shown);
    let mut settings = rest(object, &skip);
    settings.extend(rest(obj(object, "spec"), shown));
    let status = obj(object, "status");
    Sections {
        first: facts_section(title, settings)
            .map(SectionExt::opened)
            .into_iter()
            .collect(),
        then: conditions(status)
            .into_iter()
            .chain(facts_section(
                "Reported status",
                rest(status, &["conditions"]),
            ))
            .collect(),
    }
}

fn pod(of: &ObjectRef, object: &Value) -> Sections {
    let (spec, status) = (obj(object, "spec"), obj(object, "status"));
    let reported = rest(
        status,
        &[
            "conditions",
            "containerStatuses",
            "initContainerStatuses",
            "ephemeralContainerStatuses",
            "phase",
            "podIP",
            "qosClass",
        ],
    );
    let mut then: Vec<DetailsSection> = conditions(status).into_iter().collect();
    then.extend(rest_of_spec(of, spec));
    then.extend(facts_section("Reported status", reported));
    Sections {
        first: container_sections(of, spec, status),
        then,
    }
}

fn workload(
    of: &ObjectRef,
    object: &Value,
    related: &Related,
    missing: &mut Vec<String>,
) -> Sections {
    let (spec, status) = (obj(object, "spec"), obj(object, "status"));
    let cron = of.kind == ResourceKind::CronJob;
    let mut first = Vec::new();
    if !cron {
        first.push(pods_section(
            "Pods",
            &related.pods,
            related,
            false,
            &BTreeMap::new(),
            missing,
        ));
    }
    let job_spec = obj(obj(spec, "jobTemplate"), "spec");
    let mut then = vec![template(
        of,
        obj(if cron { job_spec } else { spec }, "template"),
    )];
    then.extend(conditions(status));
    if of.kind == ResourceKind::Deployment {
        then.push(replica_sets(&related.others, missing));
    }
    let jobs = matches!(of.kind, ResourceKind::Job | ResourceKind::CronJob);
    let title = if jobs {
        "Job settings"
    } else {
        "Rollout settings"
    };
    let mut settings = rest(spec, &["template", "jobTemplate"]);
    settings.extend(rest(job_spec, &["template"]));
    let job_meta = obj(obj(spec, "jobTemplate"), "metadata");
    settings.extend(
        rest(job_meta, &["creationTimestamp"])
            .into_iter()
            .map(|f| DetailsFact {
                label: format!("Job {}", f.label.to_lowercase()),
                ..f
            }),
    );
    then.extend(facts_section(title, settings));
    then.extend(facts_section(
        "Reported status",
        rest(status, &["conditions"]),
    ));
    Sections { first, then }
}

/// A Deployment's `ReplicaSet`s, newest revision first.
fn replica_sets(read: &Result<Vec<Value>, String>, missing: &mut Vec<String>) -> DetailsSection {
    let title = "ReplicaSets";
    let all = match read {
        Ok(all) => all,
        Err(why) => {
            missing.push(format!("ReplicaSets: {why}"));
            let part = DetailsPart::Missing(format!("The ReplicaSets could not be read: {why}."));
            return section(title, "not read", vec![part]).toned(Some(Tone::Warn));
        }
    };
    let revision = |rs: &Value| {
        str_of(
            obj(obj(rs, "metadata"), "annotations"),
            "deployment.kubernetes.io/revision",
        )
        .unwrap_or_default()
        .to_owned()
    };
    let mut sorted: Vec<&Value> = all.iter().collect();
    sorted.sort_by_key(|rs| std::cmp::Reverse(revision(rs).parse::<u64>().unwrap_or(0)));
    let rows = sorted
        .into_iter()
        .map(|rs| {
            let meta = obj(rs, "metadata");
            // An absent count is zero (`ReplicaSetStatus` v1 leaves zeros out).
            let n = |part: &str, k| int(obj(rs, part), k).unwrap_or(0).to_string();
            vec![
                text(str_of(meta, "name").unwrap_or_default()),
                value_or_empty(&revision(rs)),
                text(format!(
                    "{}/{}",
                    n("status", "readyReplicas"),
                    n("spec", "replicas")
                )),
                time(meta, "creationTimestamp"),
            ]
        })
        .collect::<Vec<_>>();
    if rows.is_empty() {
        return section(
            title,
            "0",
            vec![DetailsPart::Note("No ReplicaSets.".to_owned())],
        );
    }
    section(
        title,
        rows.len().to_string(),
        vec![table(&["Name", "Revision", "Ready", "Created"], rows)],
    )
}

fn time(object: &Value, field: &str) -> DetailsValue {
    str_of(object, field).and_then(parse_time).map_or_else(
        || DetailsValue::Unset("not reported".to_owned()),
        DetailsValue::Time,
    )
}

fn table(columns: &[&str], rows: Vec<Vec<DetailsValue>>) -> DetailsPart {
    DetailsPart::Table {
        columns: columns.iter().map(|c| (*c).to_owned()).collect(),
        rows,
    }
}

fn node(
    object: &Value,
    related: &Related,
    missing: &mut Vec<String>,
    not_set: &mut Vec<String>,
) -> Sections {
    let (spec, status) = (obj(object, "spec"), obj(object, "status"));
    let mut then = Vec::new();
    let taints: Vec<DetailsFact> = items(spec, "taints").iter().map(taint).collect();
    if taints.is_empty() {
        not_set.push("taints".to_owned());
    } else {
        then.push(
            section(
                "Taints",
                taints.len().to_string(),
                vec![DetailsPart::Pairs(taints)],
            )
            .opened(),
        );
    }
    then.extend(conditions(status));
    then.push(pods_section(
        "Pods",
        &related.pods,
        related,
        true,
        &BTreeMap::new(),
        missing,
    ));
    then.extend(capacity(status));
    then.push(system(spec, status));
    let images: Vec<Vec<DetailsValue>> = items(status, "images").iter().map(image).collect();
    if !images.is_empty() {
        // The kubelet reports at most 50 by default, the largest first (`nodeStatusMaxImages`).
        let parts = vec![
            table(&["Image", "Size"], images.clone()),
            DetailsPart::Note("As the kubelet reports them; it can leave some out.".to_owned()),
        ];
        then.push(section(
            "Images",
            format!("{} reported", images.len()),
            parts,
        ));
    }
    Sections {
        first: vec![requests::section_of(object, &related.pods)],
        then,
    }
}

fn capacity(status: &Value) -> Option<DetailsSection> {
    let (capacity, allocatable) = (obj(status, "capacity"), obj(status, "allocatable"));
    let rows: Vec<Vec<DetailsValue>> = capacity
        .as_object()
        .into_iter()
        .flatten()
        .map(|(resource, all)| {
            let free = str_of(allocatable, resource);
            vec![
                text(resource.clone()),
                text(quantity(resource, &inline(all))),
                free.map_or_else(
                    || DetailsValue::Unset("not reported".to_owned()),
                    |a| text(quantity(resource, a)),
                ),
            ]
        })
        .collect();
    if rows.is_empty() {
        return None;
    }
    let columns = ["Resource", "The node has", "It can give to pods"];
    Some(section("Capacity", "", vec![table(&columns, rows)]))
}

/// The machine, and every field of the node no other section shows.
fn system(spec: &Value, status: &Value) -> DetailsSection {
    let info = obj(status, "nodeInfo");
    let mut system = rest(info, &[]);
    system.extend(items(status, "addresses").iter().map(|a| {
        let word = |k| str_of(a, k).unwrap_or_default();
        fact(heading(word("type")), vec![text(word("address"))])
    }));
    system.extend(rest(spec, &["taints"]));
    system.extend(rest(
        status,
        &[
            "conditions",
            "capacity",
            "allocatable",
            "nodeInfo",
            "addresses",
            "images",
        ],
    ));
    let words = [
        str_of(info, "operatingSystem"),
        str_of(info, "architecture"),
    ];
    let words: Vec<&str> = words.into_iter().flatten().collect();
    section("System", words.join(", "), vec![DetailsPart::Facts(system)])
}

fn taint(t: &Value) -> DetailsFact {
    let word = |k| str_of(t, k).unwrap_or_default();
    let value = Some(word("value")).filter(|v| !v.is_empty());
    let line = format!(
        "{}{}",
        value.map_or_else(String::new, |v| format!("{v}, ")),
        word("effect")
    );
    let mut all = vec![text(line)];
    all.extend(
        str_of(t, "timeAdded")
            .and_then(parse_time)
            .map(DetailsValue::Time),
    );
    fact(word("key"), all)
}

fn image(i: &Value) -> Vec<DetailsValue> {
    // A name with a tag says more than one with a digest.
    let names = items(i, "names");
    let name = names
        .iter()
        .filter_map(Value::as_str)
        .find(|n| !n.contains('@'))
        .or_else(|| names.first().and_then(Value::as_str))
        .unwrap_or("no name");
    let size = int(i, "sizeBytes")
        .and_then(|n| u64::try_from(n).ok())
        .map_or_else(
            || DetailsValue::Unset("not reported".to_owned()),
            |n| text(ShareUnit::Bytes.text(n)),
        );
    vec![text(name), size]
}

fn service(
    object: &Value,
    related: &Related,
    missing: &mut Vec<String>,
    not_set: &mut Vec<String>,
) -> Sections {
    let spec = obj(object, "spec");
    let mut first = Vec::new();
    let ports: Vec<Vec<DetailsValue>> = items(spec, "ports").iter().map(service_port).collect();
    if !ports.is_empty() {
        let columns = ["Port", "Name", "Port on the pod", "Node port"];
        first.push(
            section(
                "Ports",
                ports.len().to_string(),
                vec![table(&columns, ports)],
            )
            .opened(),
        );
    }
    match &related.others {
        Ok(slices) => first.push(endpoints(slices, related, missing)),
        Err(why) => {
            missing.push(format!("Endpoints: {why}"));
            let part = DetailsPart::Missing(format!("The endpoints could not be read: {why}."));
            first.push(
                section("Endpoints", "not read", vec![part])
                    .toned(Some(Tone::Warn))
                    .opened(),
            );
        }
    }
    let selector = super::text::pairs(obj(spec, "selector"), false);
    if selector.is_empty() {
        not_set.push("selector".to_owned());
    } else {
        first.push(
            section(
                "Selector",
                selector.len().to_string(),
                vec![DetailsPart::Pairs(selector)],
            )
            .opened(),
        );
    }
    let mut then = Vec::new();
    then.extend(facts_section("Network", rest(spec, &["selector", "ports"])));
    let status = obj(object, "status");
    then.extend(conditions(status));
    then.extend(facts_section(
        "Reported status",
        rest(status, &["conditions"]),
    ));
    Sections { first, then }
}

fn service_port(p: &Value) -> Vec<DetailsValue> {
    let own = |k| match p.get(k) {
        Some(v) => text(inline(v)),
        None => DetailsValue::Unset("none".to_owned()),
    };
    let port = p.get("port").map_or_else(String::new, inline);
    // An absent target port is the service's own port (`ServicePort` v1).
    let target = if p.get("targetPort").is_some() {
        "targetPort"
    } else {
        "port"
    };
    let protocol = str_of(p, "protocol").unwrap_or("TCP");
    let shown = ["port", "protocol", "name", "targetPort", "nodePort"];
    vec![
        text(format!("{port}/{protocol}{}", and_rest(p, &shown))),
        own("name"),
        own(target),
        own("nodePort"),
    ]
}

/// The pods behind a Service, with whether each gets traffic. An absent `ready` counts as ready
/// (`EndpointConditions` v1).
fn endpoints(slices: &[Value], related: &Related, missing: &mut Vec<String>) -> DetailsSection {
    let mut behind: BTreeMap<(String, String), (bool, String)> = BTreeMap::new();
    let mut others = Vec::new();
    for slice in slices {
        let namespace = str_of(obj(slice, "metadata"), "namespace").unwrap_or_default();
        for e in items(slice, "endpoints") {
            let ready = obj(e, "conditions").get("ready").and_then(Value::as_bool) != Some(false);
            let address = items(e, "addresses")
                .iter()
                .map(inline)
                .collect::<Vec<_>>()
                .join(", ");
            let target = obj(e, "targetRef");
            if str_of(target, "kind") == Some("Pod") {
                let id = (
                    namespace.to_owned(),
                    str_of(target, "name").unwrap_or_default().to_owned(),
                );
                // A pod is listed once for each port set and address family it serves.
                let seen = behind.entry(id).or_insert_with(|| (true, String::new()));
                seen.0 &= ready;
                if !seen.1.split(", ").any(|a| a == address) {
                    if !seen.1.is_empty() {
                        seen.1.push_str(", ");
                    }
                    seen.1.push_str(&address);
                }
            } else {
                let (tone, label) = if ready {
                    (Tone::Ok, "Ready")
                } else {
                    (Tone::Bad, "Not ready")
                };
                others.push(vec![
                    text(address),
                    DetailsValue::Status {
                        tone,
                        label: label.to_owned(),
                    },
                ]);
            }
        }
    }
    let pods = related.pods.clone().map(|mut read| {
        read.pods.retain(|p| behind.contains_key(&key(p)));
        let have: Vec<_> = read.pods.iter().map(key).collect();
        let gone = behind.keys().filter(|id| !have.contains(id));
        read.missing
            .extend(gone.map(|(_, name)| format!("pod {name}: not found")));
        read
    });
    let mut s = pods_section("Endpoints", &pods, related, false, &behind, missing);
    let ready = behind.values().filter(|(ready, _)| *ready).count();
    if !others.is_empty() {
        s.parts.retain(|p| !matches!(p, DetailsPart::Note(_)));
        s.parts.push(table(&["Address", "Status"], others.clone()));
        s.gist = (behind.len() + others.len()).to_string();
    } else if behind.is_empty() {
        s.parts = vec![DetailsPart::Note("No endpoints.".to_owned())];
        "0".clone_into(&mut s.gist);
    } else {
        let total = behind.len();
        let (gist, tone) = match total - ready {
            0 => (total.to_string(), None),
            bad => (format!("{total}, {bad} not ready"), Some(Tone::Bad)),
        };
        s.gist = gist;
        s.tone = tone;
    }
    s
}

fn config_map(object: &Value, used_by: DetailsSection) -> Sections {
    let mut data = super::text::pairs(obj(object, "data"), false);
    data.extend(
        obj(object, "binaryData")
            .as_object()
            .into_iter()
            .flatten()
            .map(|(key, value)| {
                let bytes = decoded_len(value.as_str().unwrap_or_default());
                let reason = "it is binary".to_owned();
                fact(key.clone(), vec![DetailsValue::Withheld { bytes, reason }])
            }),
    );
    let settings = general(object, &["data", "binaryData"], "Settings");
    let keys = if data.is_empty() {
        section(
            "Keys",
            "0",
            vec![DetailsPart::Note("The config map has no keys.".to_owned())],
        )
    } else {
        section(
            "Keys",
            data.len().to_string(),
            vec![DetailsPart::Pairs(data)],
        )
    };
    Sections {
        first: vec![keys.opened(), used_by],
        then: settings.first.into_iter().chain(settings.then).collect(),
    }
}

/// The bytes a base64 text holds: three for each four characters, less the padding.
fn decoded_len(base64: &str) -> u64 {
    let text = base64.trim_end_matches('=');
    u64::try_from(text.len().saturating_mul(3) / 4).unwrap_or(u64::MAX)
}

fn binding(object: &Value, related: &Related, missing: &mut Vec<String>) -> Sections {
    let title = "What the role allows";
    let role = match &related.role {
        Ok(role) => {
            let rules: Vec<Vec<DetailsValue>> = items(role, "rules").iter().map(rule).collect();
            if rules.is_empty() {
                section(
                    title,
                    "nothing",
                    vec![DetailsPart::Note("The role has no rules.".to_owned())],
                )
            } else {
                let columns = ["Actions", "On", "API group", "Only these names"];
                section(title, rules.len().to_string(), vec![table(&columns, rules)])
            }
        }
        Err(why) => {
            missing.push(format!("Role: {why}"));
            let part = DetailsPart::Missing(format!("The role could not be read: {why}."));
            section(title, "not read", vec![part]).toned(Some(Tone::Warn))
        }
    };
    let rest = general(object, &["subjects"], "Settings");
    Sections {
        first: vec![role.opened()],
        then: rest.first.into_iter().chain(rest.then).collect(),
    }
}

fn rule(r: &Value) -> Vec<DetailsValue> {
    let words = |key: &str, none: &str| {
        let all: Vec<String> = items(r, key)
            .iter()
            .map(|v| match v.as_str() {
                Some("") => "core".to_owned(),
                Some("*") => "all".to_owned(),
                Some(_) | None => inline(v),
            })
            .collect();
        if all.is_empty() {
            DetailsValue::Unset(none.to_owned())
        } else {
            text(all.join(", "))
        }
    };
    let on = if items(r, "resources").is_empty() {
        "nonResourceURLs"
    } else {
        "resources"
    };
    vec![
        words("verbs", "none"),
        words(on, "none"),
        words("apiGroups", "none"),
        words("resourceNames", "any"),
    ]
}

/// A claim's pods are those that mount it by name, or own it as an ephemeral volume (named
/// `<pod>-<volume>`).
pub(super) fn mounts_claim(pod: &Value, claim: &str) -> bool {
    let name = str_of(obj(pod, "metadata"), "name").unwrap_or_default();
    items(obj(pod, "spec"), "volumes").iter().any(|v| {
        str_of(obj(v, "persistentVolumeClaim"), "claimName") == Some(claim)
            || (v.get("ephemeral").is_some()
                && format!("{name}-{}", str_of(v, "name").unwrap_or_default()) == claim)
    })
}

fn claim(object: &Value, related: &Related, missing: &mut Vec<String>) -> Sections {
    let mut all = general(object, &[], "Settings");
    let name = str_of(obj(object, "metadata"), "name").unwrap_or_default();
    let pods = related.pods.clone().map(|mut read| {
        read.pods.retain(|p| mounts_claim(p, name));
        read
    });
    all.first.insert(
        0,
        pods_section("Used by", &pods, related, false, &BTreeMap::new(), missing),
    );
    all
}
