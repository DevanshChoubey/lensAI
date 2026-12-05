//! The pods an object runs, owns or sends traffic to, and its conditions.

use super::text::{SectionExt, section, text};
use super::{PodsRead, Related, items, obj, parse_time, str_of};
use crate::kube_backend::convert::pod_row;
use kubecortex_core::{
    DetailsPart, DetailsPod, DetailsPods, DetailsSection, DetailsValue, Tone, pod_tone,
};
use kubecortex_kube::k8s_openapi::api::core::v1::Pod;
use kubecortex_kube::k8s_openapi::serde_json::{self, Value};
use kubecortex_kube::workloads::summarise_pod;
use std::collections::BTreeMap;

/// A pod's `(namespace, name)`.
pub(super) fn key(pod: &Value) -> (String, String) {
    let meta = obj(pod, "metadata");
    let word = |k| str_of(meta, k).unwrap_or_default().to_owned();
    (word("namespace"), word("name"))
}

/// The pods in order, failing ones first, and what could not be read.
fn table(
    read: &PodsRead,
    related: &Related,
    by_namespace: bool,
    endpoints: &BTreeMap<(String, String), (bool, String)>,
    missing: &mut Vec<String>,
) -> DetailsPods {
    let mut pods = Vec::new();
    for value in &read.pods {
        let id = key(value);
        let row = serde_json::from_value::<Pod>(value.clone())
            .map_err(|_| "it is not a pod this version can read".to_owned())
            .and_then(|pod| pod_row(&summarise_pod(pod)).map_err(|e| e.problem));
        match row {
            Ok(row) => pods.push(DetailsPod {
                tone: pod_tone(&row.phase, &row.status),
                row,
                usage: related
                    .usage
                    .as_ref()
                    .ok()
                    .and_then(|all| all.get(&id))
                    .copied(),
                endpoint: endpoints.get(&id).cloned(),
            }),
            Err(why) => missing.push(format!("pod {}/{}: {why}", id.0, id.1)),
        }
    }
    pods.sort_by(|a, b| {
        let order = |p: &DetailsPod| {
            (
                p.tone != Tone::Bad,
                p.row.name.clone(),
                p.row.namespace.clone(),
            )
        };
        order(a).cmp(&order(b))
    });
    DetailsPods {
        pods,
        by_namespace,
        no_usage: related.usage.as_ref().err().cloned(),
    }
}

/// The pods section. What could not be read is named first, and makes the count a lower bound.
pub(super) fn pods_section(
    title: &str,
    read: &Result<PodsRead, String>,
    related: &Related,
    by_namespace: bool,
    endpoints: &BTreeMap<(String, String), (bool, String)>,
    scope: &mut Vec<String>,
) -> DetailsSection {
    let read = match read {
        Ok(read) => read,
        Err(why) => {
            scope.push(format!("Pods: {why}"));
            let part = DetailsPart::Missing(format!("The pods could not be read: {why}."));
            return section(title, "not read", vec![part])
                .toned(Some(Tone::Warn))
                .opened();
        }
    };
    let mut missing = read.missing.clone();
    let pods = table(read, related, by_namespace, endpoints, &mut missing);
    let failing = pods.pods.iter().filter(|p| p.tone == Tone::Bad).count();
    let total = pods.pods.len();
    let least = if missing.is_empty() { "" } else { "at least " };
    let (gist, tone) = if failing > 0 {
        (
            format!("{least}{total}, {failing} failing"),
            Some(Tone::Bad),
        )
    } else if missing.is_empty() {
        (total.to_string(), None)
    } else {
        (format!("{least}{total}"), Some(Tone::Warn))
    };
    let mut parts = Vec::new();
    if !missing.is_empty() {
        parts.push(DetailsPart::Missing(format!(
            "Not read: {}.",
            missing.join("; ")
        )));
        scope.extend(missing.into_iter().map(|m| format!("Pods: {m}")));
    }
    if total > 0 {
        parts.push(DetailsPart::Pods(pods));
    } else if parts.is_empty() {
        parts.push(DetailsPart::Note("No pods.".to_owned()));
    }
    section(title, gist, parts).toned(tone).opened()
}

/// Conditions that are good news when they are true.
const GOOD: [&str; 13] = [
    "Ready",
    "Initialized",
    "ContainersReady",
    "PodScheduled",
    "PodReadyToStartContainers",
    "Available",
    "Progressing",
    "Complete",
    "SuccessCriteriaMet",
    "AbleToScale",
    "ScalingActive",
    "Established",
    "NamesAccepted",
];
/// Conditions that are bad news when they are true.
const BAD: [&str; 13] = [
    "MemoryPressure",
    "DiskPressure",
    "PIDPressure",
    "NetworkUnavailable",
    "ReplicaFailure",
    "Failed",
    "FailureTarget",
    "DisruptionTarget",
    "NamespaceDeletionDiscoveryFailure",
    "NamespaceDeletionContentFailure",
    "NamespaceDeletionGroupVersionParsingFailure",
    "ModifyVolumeError",
    "ControllerResizeError",
];
/// Goals: not reached yet is not a failure.
const GOALS: [&str; 2] = ["Complete", "SuccessCriteriaMet"];

/// A condition's colour. One the app does not know is neutral: whether true is good is its
/// controller's to say. A finished pod is not ready, which is no failure (`PodCompleted`).
fn condition_tone(kind: &str, status: &str, reason: &str) -> Tone {
    let (good, bad) = (GOOD.contains(&kind), BAD.contains(&kind));
    match status {
        "Unknown" => Tone::Warn,
        "True" if good => Tone::Ok,
        "False" if bad => Tone::Ok,
        "True" if bad => Tone::Bad,
        "False" if good && reason != "PodCompleted" && !GOALS.contains(&kind) => Tone::Bad,
        _ => Tone::Idle,
    }
}

/// The conditions table; open when one of them is not good. `None` when there are none.
pub(super) fn conditions(status: &Value) -> Option<DetailsSection> {
    let mut tones = Vec::new();
    let mut rows = Vec::new();
    for c in items(status, "conditions") {
        let word = |k| str_of(c, k).unwrap_or_default();
        let (kind, state) = (word("type"), word("status"));
        let tone = condition_tone(kind, state, word("reason"));
        tones.push(tone);
        let why: Vec<&str> = [word("reason"), word("message")]
            .into_iter()
            .filter(|w| !w.is_empty())
            .collect();
        rows.push(vec![
            text(kind),
            if state.is_empty() {
                DetailsValue::Unset("not reported".to_owned())
            } else {
                DetailsValue::Status {
                    tone,
                    label: state.to_owned(),
                }
            },
            text(why.join(": ")),
            str_of(c, "lastTransitionTime")
                .and_then(parse_time)
                .map_or_else(
                    || DetailsValue::Unset("not reported".to_owned()),
                    DetailsValue::Time,
                ),
        ]);
    }
    if rows.is_empty() {
        return None;
    }
    let of = |tone| tones.iter().filter(|t| **t == tone).count();
    let (bad, unknown) = (of(Tone::Bad), of(Tone::Warn));
    let total = tones.len();
    let (gist, tone) = if bad > 0 {
        (format!("{total}, {bad} failing"), Some(Tone::Bad))
    } else if unknown > 0 {
        (format!("{total}, {unknown} unknown"), Some(Tone::Warn))
    } else if of(Tone::Ok) == total {
        (format!("{total}, all good"), None)
    } else {
        (total.to_string(), None)
    };
    let columns = ["Condition", "Status", "Reason", "Since"]
        .map(str::to_owned)
        .to_vec();
    let s = section(
        "Conditions",
        gist,
        vec![DetailsPart::Table { columns, rows }],
    )
    .toned(tone);
    Some(if tone.is_some() { s.opened() } else { s })
}
