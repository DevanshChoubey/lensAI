//! What a node's pods ask for, out of what the node can give to pods (rules A1, A8).

use super::containers::is_sidecar;
use super::pods::key;
use super::text::{SectionExt, count, section};
use super::{PodsRead, items, obj, str_of};
use kubecortex_core::{
    DetailsPart, DetailsSection, ResourceShare, ShareUnit, Tone, parse_bytes, parse_cpu_millis,
};
use kubecortex_kube::k8s_openapi::serde_json::Value;

type Amount = Result<u64, String>;

fn parse(unit: ShareUnit, amount: &Value) -> Amount {
    let amount = amount.as_str().ok_or("a quantity that is not text")?;
    match unit {
        ShareUnit::Millicores => parse_cpu_millis(amount),
        ShareUnit::Bytes => parse_bytes(amount),
    }
    .map_err(|e| e.to_string())
}

fn amount(unit: ShareUnit, map: &Value) -> Result<Option<u64>, String> {
    let name = match unit {
        ShareUnit::Millicores => "cpu",
        ShareUnit::Bytes => "memory",
    };
    map.get(name).map(|a| parse(unit, a)).transpose()
}

fn add(a: u64, b: u64) -> Amount {
    a.checked_add(b)
        .ok_or_else(|| "the sum is too large".to_owned())
}

/// What counts of `asked` while something is resized in place: what the node still holds for it can
/// be more than it asks for, and what it can never be given does not count. This is the scheduler's
/// rule (Kubernetes v1.34.0, `component-helpers/resource/helpers.go`, `determineContainerReqs`).
/// `held` is the status that says what the node holds; without its `resources` only `asked` counts.
fn effective(unit: ShareUnit, asked: &Value, held: &Value, pod: &Value) -> Amount {
    let asked = amount(unit, asked)?.unwrap_or(0);
    let given = obj(held, "resources");
    if given.is_null() {
        return Ok(asked);
    }
    let given = amount(unit, obj(given, "requests"))?.unwrap_or(0);
    let allocated = amount(unit, obj(held, "allocatedResources"))?.unwrap_or(0);
    let held = given.max(allocated);
    Ok(if infeasible(pod) {
        held
    } else {
        held.max(asked)
    })
}

/// Whether the node can never give the pod the size it was changed to (`IsPodResizeInfeasible`).
fn infeasible(pod: &Value) -> bool {
    items(obj(pod, "status"), "conditions")
        .iter()
        .find(|c| str_of(c, "type") == Some("PodResizePending"))
        .is_some_and(|c| str_of(c, "reason") == Some("Infeasible"))
}

/// One container's figure. A resize changes what its requests count for; limits are the spec's.
fn of_container(unit: ShareUnit, which: &str, c: &Value, (pod, held): (&Value, &str)) -> Amount {
    let asked = obj(obj(c, "resources"), which);
    let status = items(obj(pod, "status"), held)
        .iter()
        .find(|s| str_of(s, "name") == str_of(c, "name"));
    match status {
        Some(status) if which == "requests" => effective(unit, asked, status, pod),
        Some(_) | None => Ok(amount(unit, asked)?.unwrap_or(0)),
    }
}

/// What a pod asks for in all. Its init containers run one after another before its own
/// containers start, and sidecars stay beside both, so the pod needs the larger of the two sums
/// (Kubernetes documentation, "Sidecar containers", resource sharing), plus its overhead.
/// Resources set for the whole pod count instead of its containers' (`PodSpec.resources`), by the
/// same rule while they are resized (v1.35.0, `PodRequests`).
pub(super) fn of_pod(unit: ShareUnit, which: &str, pod: &Value) -> Amount {
    let (spec, status) = (obj(pod, "spec"), obj(pod, "status"));
    let overhead = amount(unit, obj(spec, "overhead"))?.unwrap_or(0);
    let whole = obj(obj(spec, "resources"), which);
    if let Some(limit) = amount(unit, whole)? {
        let counted = if which == "requests" {
            effective(unit, whole, status, pod)?
        } else {
            limit
        };
        return add(counted, overhead);
    }
    let (mut sidecars, mut start) = (0, 0);
    for c in items(spec, "initContainers") {
        let sidecar = is_sidecar(c);
        // Nothing is resized while a container that runs once runs, so its status never counts.
        let held = if sidecar { "initContainerStatuses" } else { "" };
        let own = of_container(unit, which, c, (pod, held))?;
        if sidecar {
            sidecars = add(sidecars, own)?;
            start = start.max(sidecars);
        } else {
            start = start.max(add(sidecars, own)?);
        }
    }
    let mut running = sidecars;
    for c in items(spec, "containers") {
        let own = of_container(unit, which, c, (pod, "containerStatuses"))?;
        running = add(running, own)?;
    }
    add(running.max(start), overhead)
}

/// A finished pod holds nothing.
fn holds_resources(pod: &Value) -> bool {
    !matches!(
        str_of(obj(pod, "status"), "phase"),
        Some("Succeeded" | "Failed")
    )
}

/// The Requests section of a node.
pub(super) fn section_of(node: &Value, pods: &Result<PodsRead, String>) -> DetailsSection {
    let read = match pods {
        Ok(read) => read,
        Err(why) => {
            let part = DetailsPart::Missing(format!(
                "What the pods on this node ask for is unknown: the pods could not be read ({why})."
            ));
            return section("Requests", "unknown", vec![part])
                .toned(Some(Tone::Warn))
                .opened();
        }
    };
    let mut unread: Vec<String> = Vec::new();
    let running: Vec<&Value> = read.pods.iter().filter(|p| holds_resources(p)).collect();
    let mut shares = Vec::new();
    for (label, unit) in [("CPU", ShareUnit::Millicores), ("Memory", ShareUnit::Bytes)] {
        let mut sums = [0_u64; 2];
        for (sum, which) in sums.iter_mut().zip(["requests", "limits"]) {
            for pod in &running {
                match of_pod(unit, which, pod).and_then(|n| add(*sum, n)) {
                    Ok(total) => *sum = total,
                    Err(why) => {
                        let (namespace, name) = key(pod);
                        unread.push(format!("{namespace}/{name}: {why}"));
                    }
                }
            }
        }
        let [requested, limits] = sums;
        shares.push(ResourceShare {
            label: label.to_owned(),
            unit,
            requested,
            limits,
            allocatable: amount(unit, obj(obj(node, "status"), "allocatable"))
                .ok()
                .flatten(),
            at_least: false,
        });
    }
    unread.sort();
    unread.dedup();
    let partial = !read.missing.is_empty() || !unread.is_empty();
    for share in &mut shares {
        share.at_least = partial;
    }
    let limits: Vec<String> = shares.iter().map(ResourceShare::limits_text).collect();
    let least = if partial { "at least " } else { "" };
    let mut parts: Vec<DetailsPart> = shares.into_iter().map(DetailsPart::Share).collect();
    parts.push(DetailsPart::Note(format!(
        "Requested by {least}{}, of what the node can give to pods. Limits: {least}{}.",
        count(running.len(), "pod"),
        limits.join(", ")
    )));
    if partial {
        let all: Vec<String> = read.missing.iter().cloned().chain(unread).collect();
        // Before the sums it qualifies.
        let missing = format!("Not counted: {}.", all.join("; "));
        parts.insert(0, DetailsPart::Missing(missing));
        return section("Requests", "partial", parts)
            .toned(Some(Tone::Warn))
            .opened();
    }
    section("Requests", "", parts).opened()
}
