//! Everything an object's pane shows beyond its row (Wave 25), built from the object's JSON and
//! the objects around it. `build` is pure, so the fixture backend shows what a cluster would.
//!
//! Rules: a field with no words of its own is listed under its API name (A9); what could not be
//! read is named, never drawn as empty (A1); no Secret value and no copy of one passes (D7).

mod containers;
pub(crate) mod custom;
pub(crate) mod history;
mod kinds;
mod pod_spec;
mod pods;
mod read;
pub(crate) mod release;
mod requests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_read;
mod text;
mod used_by;

use super::convert::parse_time;
use super::net_json::{int, items, obj, text as str_of};
use kubecortex_core::{
    ContextId, DetailsPart, DetailsSection, DetailsValue, ObjectDetails, ObjectRef, ResourceKind,
};
use kubecortex_kube::k8s_openapi::serde_json::Value;
pub(super) use read::object_details;
use std::collections::BTreeMap;
use text::{SectionExt, fact, known_kind, pairs, reference_in, rest, section, text};
pub(crate) use used_by::{USERS, UsersRead};

/// The pods a pane lists.
#[derive(Debug, Clone, Default)]
pub(crate) struct PodsRead {
    /// The pods that were read.
    pub(crate) pods: Vec<Value>,
    /// What was not, for example `namespace payments: forbidden`.
    pub(crate) missing: Vec<String>,
}

/// CPU millicores and memory bytes by `(namespace, pod)`.
pub(crate) type Usage = BTreeMap<(String, String), (u64, u64)>;

/// The objects around the one shown. An `Err` says why it could not be read. What a kind does not
/// use stays empty.
#[derive(Debug, Clone)]
pub(crate) struct Related {
    pub(crate) pods: Result<PodsRead, String>,
    pub(crate) usage: Result<Usage, String>,
    /// A Deployment's `ReplicaSet`s, or a Service's `EndpointSlice`s.
    pub(crate) others: Result<Vec<Value>, String>,
    /// The role a binding grants.
    pub(crate) role: Result<Value, String>,
    /// What may use a Secret or a `ConfigMap`.
    pub(crate) users: UsersRead,
}

impl Default for Related {
    fn default() -> Self {
        Self {
            pods: Ok(PodsRead::default()),
            usage: Ok(Usage::new()),
            others: Ok(Vec::new()),
            role: Ok(Value::Null),
            users: UsersRead::default(),
        }
    }
}

/// An object in full, and what could not be read for it, sorted.
pub(crate) fn build(
    of: &ObjectRef,
    object: &Value,
    related: &Related,
) -> (ObjectDetails, Vec<String>) {
    let mut missing = Vec::new();
    let mut not_set = Vec::new();
    let mut sections = kinds::sections(of, object, related, &mut missing, &mut not_set);
    let meta = obj(object, "metadata");
    let secret = of.kind == ResourceKind::Secret;
    // Labels go after what the kind puts first.
    let labels = user_pairs("Labels", pairs(obj(meta, "labels"), false));
    match labels {
        Some(labels) => {
            let at = sections.first.len();
            sections.first.insert(at, labels.opened());
        }
        None => not_set.push("labels".to_owned()),
    }
    let mut all = sections.first;
    all.extend(sections.then);
    match user_pairs("Annotations", pairs(obj(meta, "annotations"), secret)) {
        Some(annotations) => all.push(annotations),
        None => not_set.push("annotations".to_owned()),
    }
    // These always report conditions, so none is worth saying.
    let reports = [
        ResourceKind::Pod,
        ResourceKind::Node,
        ResourceKind::Deployment,
    ];
    if reports.contains(&of.kind) && !all.iter().any(|s| s.title == "Conditions") {
        not_set.push("conditions".to_owned());
    }
    all.push(identity((&of.context, of.namespace.as_ref()), meta));
    if items(meta, "finalizers").is_empty() {
        not_set.push("finalizers".to_owned());
    }
    missing.sort();
    missing.dedup();
    let details = ObjectDetails {
        sections: all,
        not_set,
    };
    (details, missing)
}

fn user_pairs(title: &str, pairs: Vec<kubecortex_core::DetailsFact>) -> Option<DetailsSection> {
    (!pairs.is_empty()).then(|| {
        section(
            title,
            pairs.len().to_string(),
            vec![DetailsPart::Pairs(pairs)],
        )
    })
}

/// Where an object is: its context and namespace.
type Place<'a> = (&'a ContextId, Option<&'a String>);

/// The object's own facts, from `metadata`.
fn identity(place: Place<'_>, meta: &Value) -> DetailsSection {
    let mut facts = Vec::new();
    for (label, key) in [
        ("Created", "creationTimestamp"),
        ("Being deleted since", "deletionTimestamp"),
    ] {
        if let Some(written) = str_of(meta, key) {
            let time = parse_time(written).map_or_else(|| text(written), DetailsValue::Time);
            facts.push(fact(label, vec![time]));
        }
    }
    let owners: Vec<DetailsValue> = items(meta, "ownerReferences")
        .iter()
        .map(|o| owner(place, o))
        .collect();
    if !owners.is_empty() {
        facts.push(fact("Owned by", owners));
    }
    facts.extend(rest(
        meta,
        &[
            "name",
            "namespace",
            "labels",
            "annotations",
            "managedFields",
            "creationTimestamp",
            "deletionTimestamp",
            "ownerReferences",
        ],
    ));
    section("Object", "", vec![DetailsPart::Facts(facts)])
}

fn owner(place: Place<'_>, o: &Value) -> DetailsValue {
    let word = |k| str_of(o, k).unwrap_or_default();
    match known_kind(word("apiVersion"), word("kind")) {
        Some(kind) => reference_in(
            place,
            kind,
            &format!("{kind} "),
            word("name"),
            String::new(),
        ),
        None => text(format!("{} {}", word("kind"), word("name"))),
    }
}
