//! Where a production change would go (rule A11): the Argo CD Application or Flux object that
//! owns the object, else a repository the user linked to the context, else no source. Several
//! candidates are a `Pick` list in a fixed order; KubeCortex AI never chooses one. Data only: no file
//! is read and no git runs here.

use super::linked::LinkedRepo;
use kubecortex_core::{
    FluxKind, ManagedBy, ManagedByReading, ObjectMarks, ObjectRef, TrackingKnowledge, managed_by,
};
use std::collections::BTreeMap;

/// A delivery tool's object that owns the target, and the mark that says so.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum DeliverySource {
    /// An Argo CD Application.
    ArgoApplication {
        /// The Application's name.
        name: String,
        /// The label or annotation that named it, as `key=value`, for the "Found by" line.
        found_by: String,
    },
    /// A Flux Kustomization or `HelmRelease`.
    Flux {
        /// Which Flux kind.
        kind: FluxKind,
        /// Its name.
        name: String,
        /// The label that named it, as `key=value`.
        found_by: String,
    },
}

/// One place a change could be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceCandidate {
    /// A delivery tool's object owns the target.
    Delivery(DeliverySource),
    /// A file in a repository linked to the context.
    Linked {
        /// The repository.
        repo: LinkedRepo,
        /// The file the matching path rule names.
        path: String,
    },
}

/// Where a change to an object on a production context would go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitSource {
    /// Exactly one delivery tool's object owns it.
    Delivery(DeliverySource),
    /// No delivery tool owns it; exactly one linked repository rule matches it.
    Linked {
        /// The repository.
        repo: LinkedRepo,
        /// The file the rule names.
        path: String,
        /// Set when Argo CD ownership could not be checked (the tracking method was not read
        /// and the object carries the default instance label), with why (rule A1).
        unchecked: Option<String>,
    },
    /// Several candidates: the user picks one. Delivery owners when there are several, else the
    /// linked matches, in repository order then rule order. Never chosen for the user.
    Pick {
        /// The candidates, in order.
        candidates: Vec<SourceCandidate>,
    },
    /// No source is known. There is no apply fallback.
    NoSource {
        /// Set when Argo CD ownership could not be checked, with why.
        unchecked: Option<String>,
    },
}

/// The delivery owners the marks name, each once, in mark order (annotations, then labels).
fn delivery_candidates(marks: &ObjectMarks, tracking: &TrackingKnowledge) -> Vec<DeliverySource> {
    let known = match tracking {
        TrackingKnowledge::Known(method) => Some(method),
        TrackingKnowledge::Unknown { .. } => None,
    };
    let empty = BTreeMap::new();
    let mut found: Vec<DeliverySource> = Vec::new();
    let one = |key: &String, value: &String| BTreeMap::from([(key.clone(), value.clone())]);
    let from_annotations = marks
        .annotations
        .iter()
        .map(|(k, v)| (k, v, managed_by(&empty, &one(k, v), known)));
    let from_labels = marks
        .labels
        .iter()
        .map(|(k, v)| (k, v, managed_by(&one(k, v), &empty, known)));
    for (key, value, owner) in from_annotations.chain(from_labels) {
        let found_by = format!("{key}={value}");
        let source = match owner {
            ManagedBy::ArgoCd { app } => DeliverySource::ArgoApplication {
                name: app,
                found_by,
            },
            ManagedBy::Flux { kind, name } => DeliverySource::Flux {
                kind,
                name,
                found_by,
            },
            ManagedBy::Helm { .. } | ManagedBy::None => continue,
        };
        if !found.iter().any(|f| same_owner(f, &source)) {
            found.push(source);
        }
    }
    found
}

fn same_owner(a: &DeliverySource, b: &DeliverySource) -> bool {
    match (a, b) {
        (
            DeliverySource::ArgoApplication { name: x, .. },
            DeliverySource::ArgoApplication { name: y, .. },
        ) => x == y,
        (
            DeliverySource::Flux {
                kind: kx, name: x, ..
            },
            DeliverySource::Flux {
                kind: ky, name: y, ..
            },
        ) => kx == ky && x == y,
        (DeliverySource::ArgoApplication { .. }, DeliverySource::Flux { .. })
        | (DeliverySource::Flux { .. }, DeliverySource::ArgoApplication { .. }) => false,
    }
}

/// Where a change to `object` would go, from its labels and annotations (`marks`), Argo CD's
/// tracking method and the repositories linked to the object's context (`repos`, any order).
/// In order: the delivery owners; else the linked repository rules matching the object's kind,
/// namespace and name; else no source. More than one candidate at a step is a `Pick`.
pub fn find_source(
    object: &ObjectRef,
    marks: &ObjectMarks,
    tracking: &TrackingKnowledge,
    repos: &[LinkedRepo],
) -> GitSource {
    let unchecked = ManagedByReading::read(marks, tracking).unchecked;
    let mut owners = delivery_candidates(marks, tracking);
    if owners.len() > 1 {
        return GitSource::Pick {
            candidates: owners.into_iter().map(SourceCandidate::Delivery).collect(),
        };
    }
    if let Some(owner) = owners.pop() {
        return GitSource::Delivery(owner);
    }
    let mut ordered: Vec<&LinkedRepo> = repos
        .iter()
        .filter(|r| r.context == object.context)
        .collect();
    ordered.sort_by(|a, b| (a.order, &a.url).cmp(&(b.order, &b.url)));
    let mut linked: Vec<(LinkedRepo, String)> = ordered
        .into_iter()
        .flat_map(|repo| {
            repo.rules
                .iter()
                .filter(|rule| rule.matches(object))
                .map(|rule| (repo.clone(), rule.path.clone()))
        })
        .collect();
    if linked.len() > 1 {
        return GitSource::Pick {
            candidates: linked
                .into_iter()
                .map(|(repo, path)| SourceCandidate::Linked { repo, path })
                .collect(),
        };
    }
    match linked.pop() {
        Some((repo, path)) => GitSource::Linked {
            repo,
            path,
            unchecked,
        },
        None => GitSource::NoSource { unchecked },
    }
}
