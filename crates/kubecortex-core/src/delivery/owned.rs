//! Wave 30: the objects each declared resource of an Argo CD Application owns, for the Tree's
//! Workloads and Everything scopes (`w29TreeArgo`, `w29Visible` in `design/mock/index.html`).
//!
//! The walk follows `metadata.ownerReferences` down from each declared resource: a
//! `Deployment` owns `ReplicaSets`, which own Pods; a `CronJob` owns Jobs, which own Pods; a
//! `StatefulSet`, `DaemonSet` or Job owns Pods. Only [`OwnedKind`]s are read, and only in the
//! Application's destination namespace: a namespaced owner must live in its dependent's
//! namespace (Kubernetes "Owners and Dependents"), so nothing a declared resource there owns is
//! elsewhere. An owner reference is matched by kind and name: within one namespace that names
//! one object at a time. The walk is bounded (depth and node count) and says when it stopped;
//! a kind that could not be read is named, never drawn as having no objects (rule A1).

use super::argo::{ArgoDestination, ArgoResource};
use super::found_health::{Found, found_health, newest_job};
use crate::operators::{CustomObject, OwnerMark};
use crate::{Access, CrdKind};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;

/// The deepest an owned object sits under its declared resource (`CronJob` → Job → Pod is 2).
pub const OWNED_DEPTH: usize = 3;

/// The most owned objects the tree draws; past it the walk stops and says how many it left out.
pub const OWNED_CAP: usize = 200;

/// The kinds the walk reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum OwnedKind {
    /// `apps/v1` `ReplicaSet`.
    ReplicaSet,
    /// `batch/v1` Job.
    Job,
    /// `v1` Pod.
    Pod,
    /// `apps/v1` Deployment: read for the health of a declared one, never walked into.
    Deployment,
    /// `apps/v1` `StatefulSet`: as Deployment.
    StatefulSet,
    /// `apps/v1` `DaemonSet`: as Deployment.
    DaemonSet,
}

impl OwnedKind {
    /// Every kind read, in the order they are named.
    pub const ALL: [Self; 6] = [
        Self::ReplicaSet,
        Self::Job,
        Self::Pod,
        Self::Deployment,
        Self::StatefulSet,
        Self::DaemonSet,
    ];

    /// Whether the walk follows owner references into it (`ReplicaSet`, Job, Pod); the others are
    /// read only for the health of a declared one, and one not read is not named in `not_read`.
    pub fn walked(self) -> bool {
        match self {
            Self::ReplicaSet | Self::Job | Self::Pod => true,
            Self::Deployment | Self::StatefulSet | Self::DaemonSet => false,
        }
    }

    /// The kind as written in `kind:`.
    pub fn kind_name(self) -> &'static str {
        match self {
            Self::ReplicaSet => "ReplicaSet",
            Self::Job => "Job",
            Self::Pod => "Pod",
            Self::Deployment => "Deployment",
            Self::StatefulSet => "StatefulSet",
            Self::DaemonSet => "DaemonSet",
        }
    }

    /// The plural, as said on screen ("Pods").
    pub fn plural_words(self) -> &'static str {
        match self {
            Self::ReplicaSet => "ReplicaSets",
            Self::Job => "Jobs",
            Self::Pod => "Pods",
            Self::Deployment => "Deployments",
            Self::StatefulSet => "StatefulSets",
            Self::DaemonSet => "DaemonSets",
        }
    }

    /// The kind as the generic object watch reads it.
    pub fn crd(self) -> CrdKind {
        let (group, plural) = match self {
            Self::ReplicaSet => ("apps", "replicasets"),
            Self::Job => ("batch", "jobs"),
            Self::Pod => ("", "pods"),
            Self::Deployment => ("apps", "deployments"),
            Self::StatefulSet => ("apps", "statefulsets"),
            Self::DaemonSet => ("apps", "daemonsets"),
        };
        CrdKind {
            group: group.to_owned(),
            version: "v1".to_owned(),
            kind: self.kind_name().to_owned(),
            plural: plural.to_owned(),
            namespaced: true,
            access: Access::Listable,
        }
    }
}

/// One object of an [`OwnedKind`], with only what the tree needs (never its spec).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnedObject {
    /// Its kind.
    pub kind: OwnedKind,
    /// Its namespace.
    pub namespace: Option<String>,
    /// Its name.
    pub name: String,
    /// `metadata.ownerReferences`, as kind and name.
    pub owners: Vec<OwnerMark>,
    /// A Pod's `status.phase`, as written; `None` for other kinds or when not reported.
    pub phase: Option<String>,
    /// The health found from its own status ([`found_health`]).
    pub found: Found,
}

impl OwnedObject {
    /// Reads one object of `kind`.
    pub fn from_object(kind: OwnedKind, o: &CustomObject) -> Self {
        let phase = match kind {
            OwnedKind::Pod => o
                .fields
                .get("status")
                .and_then(|s: &Value| s.get("phase"))
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned),
            OwnedKind::ReplicaSet
            | OwnedKind::Job
            | OwnedKind::Deployment
            | OwnedKind::StatefulSet
            | OwnedKind::DaemonSet => None,
        };
        Self {
            kind,
            namespace: o.namespace.clone(),
            name: o.name.clone(),
            owners: o.lifecycle.owners.clone(),
            phase,
            found: found_health(kind.kind_name(), &o.fields),
        }
    }
}

/// What one kind's read gave the walk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KindRead<'a> {
    /// The objects read.
    Rows(&'a [OwnedObject]),
    /// Not read: refused, failed or still reading. The kind is named, never drawn as empty.
    NotRead,
}

/// One owned object in the tree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnedNode {
    /// Its kind.
    pub kind: OwnedKind,
    /// Its name.
    pub name: String,
    /// Its owner's key, `Kind/namespace/name`.
    pub parent: String,
    /// How far under the declared resource: 1 for a direct child.
    pub depth: usize,
    /// The kind of the declared resource it sits under.
    pub root_kind: String,
    /// The declared resource's key, `Kind/namespace/name`.
    pub root: String,
    /// A Pod's phase, as reported.
    pub phase: Option<String>,
    /// The health found from its own status (owned objects get no controller verdict).
    pub found: Found,
}

impl OwnedNode {
    /// Its key, `Kind/namespace/name`.
    pub fn key(&self, namespace: &str) -> String {
        format!("{}/{namespace}/{}", self.kind.kind_name(), self.name)
    }
}

/// Why the walk did not run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OwnedRefusal {
    /// The Application deploys to another cluster: its objects are not on this one.
    OtherCluster(String),
    /// The Application names no destination namespace.
    NoNamespace,
    /// The Application names no destination cluster.
    NoCluster,
}

impl OwnedRefusal {
    /// The words for it.
    pub fn words(&self) -> String {
        match self {
            Self::OtherCluster(cluster) => format!(
                "The Application deploys to {cluster}, not this cluster, so what its resources \
                 own is not read here."
            ),
            Self::NoNamespace => "The Application names no destination namespace, so what its \
                                  resources own is not read."
                .to_owned(),
            Self::NoCluster => "The Application names no destination cluster, so what its \
                                resources own is not read."
                .to_owned(),
        }
    }
}

/// The owned objects under an Application's declared resources.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnedTree {
    /// The namespace walked.
    pub namespace: String,
    /// The owned objects, each declared resource's in turn (declared order), depth first, the
    /// children of one owner by kind then name.
    pub nodes: Vec<OwnedNode>,
    /// The walked kinds ([`OwnedKind::walked`]) that could not be read: their objects are not in
    /// `nodes`.
    pub not_read: Vec<OwnedKind>,
    /// Declared resources outside the walked namespace (or cluster-scoped): not walked.
    pub outside: u32,
    /// Owned objects left out once [`OWNED_CAP`] was reached.
    pub cut: u32,
    /// Whether a chain went deeper than [`OWNED_DEPTH`] (its lower objects are left out).
    pub too_deep: bool,
    /// The health found for declared workloads, by key `Kind/namespace/name`: a Deployment,
    /// `StatefulSet` or `DaemonSet` from its own status, a `CronJob` from its newest Job.
    pub declared_found: Vec<(String, Found)>,
}

impl OwnedTree {
    /// The health found for the declared resource with `key`, if any.
    pub fn found_of(&self, key: &str) -> Option<&Found> {
        self.declared_found
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, f)| f)
    }
}

/// The namespace whose objects an Application's declared resources own, or why none is read:
/// only an Application on this cluster (`server` `https://kubernetes.default.svc` or `name`
/// `in-cluster`) with a destination namespace is walked.
///
/// # Errors
///
/// [`OwnedRefusal`] when the Application deploys to another cluster, or names no cluster or no
/// namespace.
pub fn owned_scope(destination: &ArgoDestination) -> Result<String, OwnedRefusal> {
    let here = destination.server.as_deref() == Some(IN_CLUSTER_SERVER)
        || destination.name.as_deref() == Some(IN_CLUSTER_NAME);
    if !here {
        return Err(
            match destination
                .name
                .clone()
                .or_else(|| destination.server.clone())
            {
                Some(cluster) => OwnedRefusal::OtherCluster(cluster),
                None => OwnedRefusal::NoCluster,
            },
        );
    }
    destination
        .namespace
        .clone()
        .ok_or(OwnedRefusal::NoNamespace)
}

/// Argo CD's address for the cluster it runs in.
const IN_CLUSTER_SERVER: &str = "https://kubernetes.default.svc";
/// Argo CD's name for the cluster it runs in.
const IN_CLUSTER_NAME: &str = "in-cluster";

/// Walks the owned objects of `declared` in `namespace` from `reads`.
pub fn owned_tree(
    declared: &[ArgoResource],
    namespace: &str,
    reads: &[(OwnedKind, KindRead<'_>)],
) -> OwnedTree {
    let mut tree = OwnedTree {
        namespace: namespace.to_owned(),
        ..OwnedTree::default()
    };
    let mut pool: Vec<&OwnedObject> = Vec::new();
    for kind in OwnedKind::ALL {
        match reads.iter().find(|(k, _)| *k == kind).map(|(_, r)| *r) {
            Some(KindRead::Rows(rows)) => pool.extend(
                rows.iter()
                    .filter(|o| o.kind == kind && o.namespace.as_deref() == Some(namespace)),
            ),
            Some(KindRead::NotRead) | None if kind.walked() => tree.not_read.push(kind),
            Some(KindRead::NotRead) | None => {}
        }
    }
    let mut walk = Walk {
        pool: &pool,
        namespace,
        seen: BTreeSet::new(),
        tree,
    };
    for resource in declared {
        if resource.namespace.as_deref() != Some(namespace) {
            walk.tree.outside = walk.tree.outside.saturating_add(1);
            continue;
        }
        let root = (
            resource.kind.clone(),
            format!("{}/{namespace}/{}", resource.kind, resource.name),
        );
        if let Some(found) = declared_found(&pool, (&resource.kind, &resource.name)) {
            walk.tree.declared_found.push((root.1.clone(), found));
        }
        walk.under(&root, (&resource.kind, &resource.name), 0);
    }
    walk.tree
}

/// The health found for a declared resource of `kind` named `name` from the objects read: a
/// workload's own status, or a `CronJob`'s newest Job ("Last run <job>: ...").
fn declared_found(pool: &[&OwnedObject], (kind, name): (&str, &str)) -> Option<Found> {
    if kind == "CronJob" {
        let jobs = pool
            .iter()
            .filter(|o| o.kind == OwnedKind::Job)
            .filter(|o| {
                o.owners
                    .iter()
                    .any(|m| m.kind == "CronJob" && m.name == name)
            });
        let newest = newest_job(name, jobs.clone().map(|o| o.name.as_str()))?;
        let job = jobs.into_iter().find(|o| o.name == newest)?;
        let why = match &job.found.why {
            Some(why) => format!("Last run {newest}: {why}"),
            None => format!("Last run {newest}"),
        };
        return Some(Found {
            health: job.found.health,
            why: Some(why),
        });
    }
    pool.iter()
        .find(|o| o.kind.kind_name() == kind && o.name == name)
        .filter(|o| {
            matches!(
                o.kind,
                OwnedKind::Deployment | OwnedKind::StatefulSet | OwnedKind::DaemonSet
            )
        })
        .map(|o| o.found.clone())
}

/// The walk's state: what was read, what was drawn already, and the tree so far.
struct Walk<'a> {
    pool: &'a [&'a OwnedObject],
    namespace: &'a str,
    seen: BTreeSet<(OwnedKind, String)>,
    tree: OwnedTree,
}

impl Walk<'_> {
    /// Adds the objects `owner` owns, each followed by its own (pre-order).
    fn under(&mut self, root: &(String, String), (kind, name): (&str, &str), depth: usize) {
        let mut children: Vec<&OwnedObject> = self
            .pool
            .iter()
            .copied()
            .filter(|o| o.owners.iter().any(|m| m.kind == kind && m.name == name))
            .collect();
        if children.is_empty() {
            return;
        }
        if depth >= OWNED_DEPTH {
            self.tree.too_deep = true;
            return;
        }
        children.sort_by(|a, b| a.kind.cmp(&b.kind).then_with(|| a.name.cmp(&b.name)));
        let parent = format!("{kind}/{}/{name}", self.namespace);
        for child in children {
            // An object two owners name (or a loop of owners) is drawn once.
            if !self.seen.insert((child.kind, child.name.clone())) {
                continue;
            }
            if self.tree.nodes.len() >= OWNED_CAP {
                self.tree.cut = self.tree.cut.saturating_add(1);
                continue;
            }
            self.tree.nodes.push(OwnedNode {
                kind: child.kind,
                name: child.name.clone(),
                parent: parent.clone(),
                depth: depth.saturating_add(1),
                root_kind: root.0.clone(),
                root: root.1.clone(),
                phase: child.phase.clone(),
                found: child.found.clone(),
            });
            self.under(
                root,
                (child.kind.kind_name(), &child.name),
                depth.saturating_add(1),
            );
        }
    }
}

/// The kinds the Workloads scope keeps: a node is shown there when it and every resource above
/// it are of these kinds (the mock's `W29_WL`).
pub const WORKLOAD_KINDS: [&str; 7] = [
    "Deployment",
    "StatefulSet",
    "DaemonSet",
    "ReplicaSet",
    "CronJob",
    "Job",
    "Pod",
];

/// Whether `kind` is one of [`WORKLOAD_KINDS`].
pub fn is_workload_kind(kind: &str) -> bool {
    WORKLOAD_KINDS.contains(&kind)
}
