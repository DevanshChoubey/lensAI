//! Which pods and workloads of its namespace use a Secret or a `ConfigMap`, from their specs: the
//! Secret itself is never read for it.

use super::text::{SectionExt, fact, reference, section};
use super::{Related, items, obj, str_of};
use kubecortex_core::{
    DetailsFact, DetailsPart, DetailsSection, DetailsValue, ObjectRef, ResourceKind, Tone,
};
use kubecortex_kube::k8s_openapi::serde_json::Value;

/// The kinds that can use one, what makes the others first.
pub(crate) const USERS: [ResourceKind; 6] = [
    ResourceKind::Deployment,
    ResourceKind::StatefulSet,
    ResourceKind::DaemonSet,
    ResourceKind::CronJob,
    ResourceKind::Job,
    ResourceKind::Pod,
];

/// The objects that were read, by kind, and the kinds that were not (`Jobs: forbidden`).
#[derive(Debug, Clone, Default)]
pub(crate) struct UsersRead {
    pub(crate) objects: Vec<(ResourceKind, Value)>,
    pub(crate) missing: Vec<String>,
}

/// The pod spec of an object, or of the pods it makes.
fn pod_spec(kind: ResourceKind, object: &Value) -> &Value {
    let spec = obj(object, "spec");
    let template = |spec| obj(obj(spec, "template"), "spec");
    if kind == ResourceKind::Pod {
        spec
    } else if kind == ResourceKind::CronJob {
        template(obj(obj(spec, "jobTemplate"), "spec"))
    } else {
        template(spec)
    }
}

/// Whether `value` names the object under one of `keys`, at any depth.
fn names(value: &Value, keys: &[&str], name: &str) -> bool {
    match value {
        Value::Array(list) => list.iter().any(|v| names(v, keys, name)),
        Value::Object(map) => map.iter().any(|(key, inner)| {
            let here = keys.contains(&key.as_str())
                && (str_of(inner, "name") == Some(name)
                    || str_of(inner, "secretName") == Some(name));
            here || names(inner, keys, name)
        }),
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => false,
    }
}

/// How a pod spec uses the object, in words; empty when it does not.
fn uses(of: &ObjectRef, spec: &Value) -> Vec<&'static str> {
    let keys: &[&str] = if of.kind == ResourceKind::Secret {
        &[
            "secretKeyRef",
            "secretRef",
            "secret",
            "nodePublishSecretRef",
            "azureFile",
        ]
    } else {
        &["configMapKeyRef", "configMapRef", "configMap"]
    };
    let mut how = Vec::new();
    let environment = ["containers", "initContainers", "ephemeralContainers"]
        .iter()
        .flat_map(|list| items(spec, list))
        .any(|c| {
            ["env", "envFrom"]
                .iter()
                .any(|from| names(obj(c, from), keys, &of.name))
        });
    if environment {
        how.push("environment");
    }
    if names(obj(spec, "volumes"), keys, &of.name) {
        how.push("volume");
    }
    let pulls = of.kind == ResourceKind::Secret
        && items(spec, "imagePullSecrets")
            .iter()
            .any(|s| str_of(s, "name") == Some(&of.name));
    if pulls {
        how.push("image pull");
    }
    how
}

/// What made an object: a Deployment's pods belong to its `ReplicaSet`, which is named after the
/// Deployment and the pods' `pod-template-hash`.
fn maker(object: &Value) -> Option<(String, String)> {
    let meta = obj(object, "metadata");
    let owner = items(meta, "ownerReferences")
        .iter()
        .find(|o| o.get("controller").and_then(Value::as_bool) == Some(true))?;
    let (kind, name) = (str_of(owner, "kind")?, str_of(owner, "name")?);
    let deployment = (kind == "ReplicaSet")
        .then(|| str_of(obj(meta, "labels"), "pod-template-hash"))
        .flatten()
        .and_then(|hash| name.strip_suffix(hash)?.strip_suffix('-'));
    Some(match deployment {
        Some(deployment) => ("Deployment".to_owned(), deployment.to_owned()),
        None => (kind.to_owned(), name.to_owned()),
    })
}

/// The section. An object made by one already listed is not listed again.
pub(super) fn used_by(
    of: &ObjectRef,
    related: &Related,
    scope: &mut Vec<String>,
) -> DetailsSection {
    let read = &related.users;
    let mut listed: Vec<(String, String)> = Vec::new();
    let mut facts: Vec<DetailsFact> = Vec::new();
    let mut total: usize = 0;
    for kind in USERS {
        let mut lines: Vec<(String, DetailsValue)> = Vec::new();
        for (_, object) in read.objects.iter().filter(|(k, _)| *k == kind) {
            let name = str_of(obj(object, "metadata"), "name").unwrap_or_default();
            let how = uses(of, pod_spec(kind, object));
            if how.is_empty() {
                continue;
            }
            let counted = maker(object).is_some_and(|made_by| listed.contains(&made_by));
            listed.push((kind.as_str().to_owned(), name.to_owned()));
            if !counted {
                let how = format!(" ({})", how.join(", "));
                lines.push((name.to_owned(), reference(of, kind, "", name, how)));
            }
        }
        if !lines.is_empty() {
            total = total.saturating_add(lines.len());
            lines.sort_by(|a, b| a.0.cmp(&b.0));
            facts.push(fact(
                kind.as_str(),
                lines.into_iter().map(|l| l.1).collect(),
            ));
        }
    }
    let mut parts = Vec::new();
    let partial = !read.missing.is_empty();
    if partial {
        let what = read.missing.join("; ");
        parts.push(DetailsPart::Missing(format!("Not read: {what}.")));
        scope.extend(read.missing.iter().map(|m| format!("Used by: {m}")));
    }
    if !facts.is_empty() {
        parts.push(DetailsPart::Facts(facts));
    } else if !partial {
        let none = "No pod or workload in this namespace uses it.";
        parts.push(DetailsPart::Note(none.to_owned()));
    }
    let gist = match (partial, total) {
        (true, 0) => "unknown".to_owned(),
        (true, n) => format!("at least {n}"),
        (false, n) => n.to_string(),
    };
    section("Used by", gist, parts)
        .toned(partial.then_some(Tone::Warn))
        .opened()
}
