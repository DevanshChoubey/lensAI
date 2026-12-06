//! What a pod spec says beside its containers: volumes, where it may run, and the rest.

use super::containers::{containers, gist};
use super::text::{
    SectionExt, and_rest, count, fact, heading, len, lines, reference, rest, section, text,
};
use super::{int, items, obj, str_of};
use kubecortex_core::{
    DetailsFact, DetailsPart, DetailsSection, DetailsValue, ObjectRef, ResourceKind,
};
use kubecortex_kube::k8s_openapi::serde_json::Value;

const SCHEDULING: [&str; 10] = [
    "nodeName",
    "nodeSelector",
    "tolerations",
    "affinity",
    "topologySpreadConstraints",
    "priority",
    "priorityClassName",
    "preemptionPolicy",
    "schedulerName",
    "schedulingGates",
];

const ELSEWHERE: [&str; 4] = [
    "containers",
    "initContainers",
    "ephemeralContainers",
    "volumes",
];

/// The containers of a running pod, as sections of their own.
pub(super) fn container_sections(
    of: &ObjectRef,
    spec: &Value,
    status: &Value,
) -> Vec<DetailsSection> {
    [
        ("Containers", "containers"),
        ("Init containers", "initContainers"),
        ("Debug containers", "ephemeralContainers"),
    ]
    .into_iter()
    .filter_map(|(title, field)| {
        let all = containers(of, spec, status, field);
        if all.is_empty() {
            return None;
        }
        let (words, tone) = gist(&all);
        let open = field == "containers" || tone.is_some();
        let parts = all.into_iter().map(DetailsPart::Container).collect();
        let s = section(title, words, parts).toned(tone);
        Some(if open { s.opened() } else { s })
    })
    .collect()
}

/// A workload's pod template: containers first, then the folded rest.
pub(super) fn template(of: &ObjectRef, template: &Value) -> DetailsSection {
    let spec = obj(template, "spec");
    let own = containers(of, spec, &Value::Null, "containers");
    let words = count(own.len(), "container");
    let mut parts: Vec<DetailsPart> = own.into_iter().map(DetailsPart::Container).collect();
    let init = containers(of, spec, &Value::Null, "initContainers");
    if !init.is_empty() {
        let (words, _) = gist(&init);
        let all = init.into_iter().map(DetailsPart::Container).collect();
        parts.push(DetailsPart::Section(section("Init containers", words, all)));
    }
    parts.extend(rest_of_spec(of, spec).into_iter().map(DetailsPart::Section));
    let meta = obj(template, "metadata");
    for (title, key) in [
        ("Template labels", "labels"),
        ("Template annotations", "annotations"),
    ] {
        let pairs = super::text::pairs(obj(meta, key), false);
        if !pairs.is_empty() {
            let n = pairs.len().to_string();
            parts.push(DetailsPart::Section(section(
                title,
                n,
                vec![DetailsPart::Pairs(pairs)],
            )));
        }
    }
    section("Pod template", words, parts).opened()
}

/// Volumes, Scheduling and the remaining settings, each when it holds something.
pub(super) fn rest_of_spec(of: &ObjectRef, spec: &Value) -> Vec<DetailsSection> {
    let mut out = Vec::new();
    let volumes: Vec<DetailsFact> = items(spec, "volumes")
        .iter()
        .map(|v| fact(str_of(v, "name").unwrap_or_default(), volume(of, v)))
        .collect();
    if !volumes.is_empty() {
        let n = volumes.len().to_string();
        out.push(section("Volumes", n, vec![DetailsPart::Pairs(volumes)]));
    }
    let scheduling = scheduling(of, spec);
    if !scheduling.is_empty() {
        let tolerations = len(spec, "tolerations");
        let mut words = Vec::new();
        if tolerations > 0 {
            words.push(count(tolerations, "toleration"));
        }
        if len(spec, "affinity") > 0 {
            words.push("affinity".to_owned());
        }
        out.push(section(
            "Scheduling",
            words.join(", "),
            vec![DetailsPart::Facts(scheduling)],
        ));
    }
    let shown: Vec<&str> = SCHEDULING.into_iter().chain(ELSEWHERE).collect();
    let settings = rest(spec, &shown);
    if !settings.is_empty() {
        let n = settings.len().to_string();
        out.push(section(
            "Pod settings",
            n,
            vec![DetailsPart::Facts(settings)],
        ));
    }
    out
}

/// A volume's sources, one line each.
fn volume(of: &ObjectRef, v: &Value) -> Vec<DetailsValue> {
    let sources = v
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(k, _)| *k != "name");
    let mut out: Vec<DetailsValue> = sources
        .flat_map(|(kind, source)| {
            if kind == "projected" {
                items(source, "sources")
                    .iter()
                    .filter_map(Value::as_object)
                    .flatten()
                    .map(|(kind, source)| volume_source(of, kind, source))
                    .collect()
            } else {
                vec![volume_source(of, kind, source)]
            }
        })
        .collect();
    if out.is_empty() {
        out.push(DetailsValue::Unset("no source set".to_owned()));
    }
    out
}

fn volume_source(of: &ObjectRef, kind: &str, source: &Value) -> DetailsValue {
    for (field, name_key, known) in [
        ("secret", "secretName", ResourceKind::Secret),
        ("secret", "name", ResourceKind::Secret),
        ("configMap", "name", ResourceKind::ConfigMap),
        (
            "persistentVolumeClaim",
            "claimName",
            ResourceKind::PersistentVolumeClaim,
        ),
    ] {
        if kind != field {
            continue;
        }
        if let Some(name) = str_of(source, name_key) {
            return reference(
                of,
                known,
                &format!("{known} "),
                name,
                and_rest(source, &[name_key]),
            );
        }
    }
    text(format!("{}{}", heading(kind), and_rest(source, &[])))
}

fn scheduling(of: &ObjectRef, spec: &Value) -> Vec<DetailsFact> {
    let mut out = Vec::new();
    if let Some(node) = str_of(spec, "nodeName") {
        out.push(fact(
            "Node",
            vec![reference(of, ResourceKind::Node, "", node, String::new())],
        ));
    }
    let tolerations: Vec<DetailsValue> = items(spec, "tolerations")
        .iter()
        .map(|t| text(toleration(t)))
        .collect();
    if !tolerations.is_empty() {
        out.push(fact("Tolerations", tolerations));
    }
    for key in SCHEDULING {
        if !["nodeName", "tolerations"].contains(&key)
            && let Some(value) = spec.get(key).filter(|v| !v.is_null())
        {
            out.push(fact(heading(key), lines(value)));
        }
    }
    out
}

/// `not-ready, NoExecute, for 300 s`. An absent key with `Exists` tolerates every taint, and an
/// absent effect matches every effect (`Toleration` v1).
fn toleration(t: &Value) -> String {
    let mut out = match (
        str_of(t, "key").filter(|k| !k.is_empty()),
        str_of(t, "operator"),
    ) {
        (None, _) => "every taint".to_owned(),
        (Some(key), Some("Exists")) => key.to_owned(),
        (Some(key), operator) => {
            let sign = operator.filter(|o| *o != "Equal").unwrap_or("=");
            format!("{key} {sign} {}", str_of(t, "value").unwrap_or_default())
        }
    };
    out.push_str(", ");
    out.push_str(
        str_of(t, "effect")
            .filter(|e| !e.is_empty())
            .unwrap_or("every effect"),
    );
    if let Some(seconds) = int(t, "tolerationSeconds") {
        out.push_str(", for ");
        out.push_str(&seconds.to_string());
        out.push_str(" s");
    }
    out
}
