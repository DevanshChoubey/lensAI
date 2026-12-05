//! Changes the user starts on one object from its pane or menu (Wave 24): delete it, or scale or
//! restart a workload the older [`crate::Action`] does not cover. What the confirmation says is
//! worked out here from the object as it was read (rule A4: the effect names what is lost and
//! what stays).
//!
//! [`ObjectOp`] is deliberately not serialisable and not part of [`crate::Action`], so no
//! proposal of the assistant or an MCP client can carry one (rule A10).

use crate::{ActionRisk, GatedPatchTarget, ManagedBy, ManagedByReading, ResourceKind, managed_by};
use serde_json::Value;
use std::collections::BTreeMap;

/// What to do to the object. Closed (rule A3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ObjectOp {
    /// Delete it. Its dependents are deleted too (background propagation).
    Delete,
    /// Set a `StatefulSet`'s replica count.
    Scale {
        /// The new `spec.replicas`.
        replicas: u32,
    },
    /// Rolling restart of a `StatefulSet` or `DaemonSet`.
    Restart,
}

impl ObjectOp {
    /// The word on the button.
    pub fn verb(self) -> &'static str {
        match self {
            Self::Delete => "Delete",
            Self::Scale { .. } => "Scale",
            Self::Restart => "Restart",
        }
    }

    /// What it can do to the cluster (rule A4).
    pub fn risk(self) -> ActionRisk {
        match self {
            Self::Delete | Self::Scale { replicas: 0 } => ActionRisk::Destructive,
            Self::Scale { replicas: _ } | Self::Restart => ActionRisk::Write,
        }
    }

    /// Why this is not offered for `target`, or `None` when it is. The engine checks it too, so
    /// a hidden button is never the only thing in the way.
    pub fn refusal(self, target: &GatedPatchTarget) -> Option<String> {
        let kind = known_kind(target);
        match self {
            Self::Delete => delete_refusal(target, kind),
            Self::Scale { replicas } if i32::try_from(replicas).is_err() => Some(format!(
                "{replicas} replicas is more than the API accepts (at most {})",
                i32::MAX
            )),
            Self::Scale { .. } => (kind != Some(ResourceKind::StatefulSet)).then(|| {
                format!(
                    "Scale is for StatefulSets here, not {} objects",
                    target.kind
                )
            }),
            Self::Restart => (!matches!(
                kind,
                Some(ResourceKind::StatefulSet | ResourceKind::DaemonSet)
            ))
            .then(|| {
                format!(
                    "Restart is for StatefulSets and DaemonSets here, not {} objects",
                    target.kind
                )
            }),
        }
    }
}

/// The built-in kind `target` names, matched on its API group too: a custom kind called `Service`
/// in another group is not the core Service.
pub fn known_kind(target: &GatedPatchTarget) -> Option<ResourceKind> {
    ResourceKind::from_name(&target.kind).filter(|kind| kind.api_group() == target.group)
}

fn delete_refusal(target: &GatedPatchTarget, kind: Option<ResourceKind>) -> Option<String> {
    if target.group == "apiextensions.k8s.io" {
        return Some(
            "Deleting a custom resource definition is not offered: it deletes every object of \
             that kind on the cluster"
                .to_owned(),
        );
    }
    match kind? {
        ResourceKind::Node => Some(
            "Deleting a node is not offered: it removes every pod on it from the cluster"
                .to_owned(),
        ),
        ResourceKind::Pod => Some("Pods have their own delete confirmation".to_owned()),
        ResourceKind::Event => {
            Some("Deleting an event is not offered: events expire by themselves".to_owned())
        }
        ResourceKind::Namespace
        | ResourceKind::Deployment
        | ResourceKind::StatefulSet
        | ResourceKind::DaemonSet
        | ResourceKind::Job
        | ResourceKind::CronJob
        | ResourceKind::Service
        | ResourceKind::Ingress
        | ResourceKind::NetworkPolicy
        | ResourceKind::ConfigMap
        | ResourceKind::Secret
        | ResourceKind::HorizontalPodAutoscaler
        | ResourceKind::PersistentVolumeClaim
        | ResourceKind::PersistentVolume
        | ResourceKind::StorageClass
        | ResourceKind::ServiceAccount
        | ResourceKind::RoleBinding
        | ResourceKind::ClusterRoleBinding => None,
    }
}

/// What the confirmation needs to know about the object, read just before the dry run.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent facts read from the object, not the states of one thing"
)]
pub struct ObjectFacts {
    /// Who manages it, from its labels and annotations.
    pub managed_by: Option<ManagedBy>,
    /// Its controller, as `Kind name`.
    pub controller: Option<String>,
    /// `metadata.finalizers`: while any is left a deleted object stays as Terminating.
    pub finalizers: Vec<String>,
    /// It is already being deleted.
    pub terminating: bool,
    /// `spec.replicas`, when set.
    pub replicas: Option<i64>,
    /// `spec.updateStrategy.type` is `OnDelete`.
    pub on_delete: bool,
    /// `spec.updateStrategy.rollingUpdate.partition`, when above zero.
    pub partition: Option<i64>,
    /// `spec.persistentVolumeClaimRetentionPolicy.whenDeleted` is `Delete`.
    pub claims_go_on_delete: bool,
    /// `spec.persistentVolumeClaimRetentionPolicy.whenScaled` is `Delete`.
    pub claims_go_on_scale: bool,
    /// `spec.persistentVolumeReclaimPolicy` of a volume.
    pub reclaim_policy: Option<String>,
}

fn strings(value: Option<&Value>) -> BTreeMap<String, String> {
    value
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(k, v)| Some((k.clone(), v.as_str()?.to_owned())))
        .collect()
}

impl ObjectFacts {
    /// Reads the facts out of an object as the API returned it.
    pub fn read(object: &Value) -> Self {
        let text = |pointer: &str| object.pointer(pointer).and_then(Value::as_str);
        let labels = strings(object.pointer("/metadata/labels"));
        let annotations = strings(object.pointer("/metadata/annotations"));
        let list = |pointer: &str| {
            object
                .pointer(pointer)
                .and_then(Value::as_array)
                .map_or_default(Vec::as_slice)
        };
        let managed = managed_by(&labels, &annotations, None);
        Self {
            managed_by: (managed != ManagedBy::None).then_some(managed),
            controller: list("/metadata/ownerReferences")
                .iter()
                .find(|r| r.get("controller").and_then(Value::as_bool) == Some(true))
                .and_then(|r| {
                    let kind = r.get("kind")?.as_str()?;
                    Some(format!("{kind} {}", r.get("name")?.as_str()?))
                }),
            finalizers: list("/metadata/finalizers")
                .iter()
                .filter_map(|f| f.as_str().map(str::to_owned))
                .collect(),
            terminating: text("/metadata/deletionTimestamp").is_some(),
            replicas: object.pointer("/spec/replicas").and_then(Value::as_i64),
            on_delete: text("/spec/updateStrategy/type") == Some("OnDelete"),
            partition: object
                .pointer("/spec/updateStrategy/rollingUpdate/partition")
                .and_then(Value::as_i64)
                .filter(|p| *p > 0),
            claims_go_on_delete: text("/spec/persistentVolumeClaimRetentionPolicy/whenDeleted")
                == Some("Delete"),
            claims_go_on_scale: text("/spec/persistentVolumeClaimRetentionPolicy/whenScaled")
                == Some("Delete"),
            reclaim_policy: text("/spec/persistentVolumeReclaimPolicy").map(str::to_owned),
        }
    }

    /// The tool that may put the object back, as the note names it.
    fn manager(&self) -> Option<&'static str> {
        match self.managed_by.as_ref()? {
            ManagedBy::ArgoCd { .. } => Some("Argo CD"),
            ManagedBy::Flux { .. } => Some("Flux"),
            ManagedBy::Helm { .. } | ManagedBy::None => None,
        }
    }
}

/// What the confirmation says: the effect, and notes under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpWords {
    /// What happens, in one or two sentences.
    pub effect: String,
    /// What else the user should know first.
    pub notes: Vec<String>,
}

/// What `op` does to `target`, given what was read about it (rule A4).
pub fn op_words(op: ObjectOp, target: &GatedPatchTarget, facts: &ObjectFacts) -> OpWords {
    let mut notes = Vec::new();
    let effect = match op {
        ObjectOp::Delete => {
            delete_notes(facts, &mut notes);
            delete_effect(target, facts)
        }
        ObjectOp::Scale { replicas } => {
            notes.extend(
                facts
                    .managed_by
                    .as_ref()
                    .and_then(ManagedByReading::warning_for),
            );
            scale_effect(replicas, facts)
        }
        ObjectOp::Restart => {
            notes.extend(
                facts
                    .managed_by
                    .as_ref()
                    .and_then(ManagedByReading::warning_for),
            );
            restart_effect(&target.kind, facts)
        }
    };
    OpWords { effect, notes }
}

fn delete_notes(facts: &ObjectFacts, notes: &mut Vec<String>) {
    if facts.terminating {
        notes.push("It is already being deleted.".to_owned());
    }
    if let Some(tool) = facts.manager() {
        notes.push(format!(
            "{tool} manages this object and may create it again. To remove it for good, remove \
             it from Git."
        ));
    }
    if let Some(ManagedBy::Helm { release }) = &facts.managed_by {
        notes.push(format!(
            "Installed by Helm release {release}. The next upgrade of the release may create it \
             again."
        ));
    }
    if let Some(owner) = &facts.controller {
        notes.push(format!("{owner} owns this object and may create it again."));
    }
    if !facts.finalizers.is_empty() {
        notes.push(format!(
            "It stays as Terminating until these finalizers are removed: {}.",
            facts.finalizers.join(", ")
        ));
    }
}

fn delete_effect(target: &GatedPatchTarget, facts: &ObjectFacts) -> String {
    let Some(kind) = known_kind(target) else {
        return format!(
            "The {} is deleted. What its controller created for it may be deleted too.",
            target.kind
        );
    };
    // "Nothing recreates them" is said only where nothing is known that would.
    let alone = facts.managed_by.is_none() && facts.controller.is_none();
    let workload = |what: &str| {
        let after = if alone {
            " Nothing recreates them."
        } else {
            ""
        };
        format!("The {} and its {what} are deleted.{after}", kind.as_str())
    };
    let gone = |after: &str| format!("The {} is deleted. {after}", kind.as_str());
    match kind {
        ResourceKind::Deployment | ResourceKind::DaemonSet | ResourceKind::Job => workload("pods"),
        ResourceKind::StatefulSet => {
            let claims = if facts.claims_go_on_delete {
                "Its volume claims are deleted too, as its retention policy says."
            } else {
                "Its volume claims and their data stay."
            };
            format!("{} {claims}", workload("pods"))
        }
        ResourceKind::CronJob => workload("Jobs and their pods"),
        ResourceKind::Namespace => "Everything in the namespace is deleted: its workloads, \
             Secrets, volume claims and every other object, including kinds this app does not \
             list. This cannot be undone."
            .to_owned(),
        ResourceKind::Service => gone("Clients that use its name stop reaching its pods."),
        ResourceKind::Ingress => {
            gone("Requests to its hosts and paths stop reaching its services.")
        }
        ResourceKind::NetworkPolicy => gone("The traffic it allowed or blocked changes at once."),
        ResourceKind::ConfigMap | ResourceKind::Secret => gone(
            "Running pods keep what they already loaded; a pod that needs it and starts later \
             does not start.",
        ),
        ResourceKind::HorizontalPodAutoscaler => {
            gone("The workload keeps its current replicas and no longer scales by itself.")
        }
        ResourceKind::PersistentVolumeClaim => gone(
            "If its volume's reclaim policy is Delete, the volume and its data are deleted too.",
        ),
        ResourceKind::PersistentVolume => match facts.reclaim_policy.as_deref() {
            Some("Delete") => {
                gone("Its reclaim policy is Delete, so the storage behind it may be deleted too.")
            }
            Some(_) | None => gone("A claim bound to it loses its volume."),
        },
        ResourceKind::StorageClass => {
            gone("Volumes it made stay. New claims that name it are not given a volume.")
        }
        ResourceKind::ServiceAccount => {
            gone("Pods that run as it lose access to the API, and new ones do not start.")
        }
        ResourceKind::RoleBinding | ResourceKind::ClusterRoleBinding => {
            gone("The accounts it names lose the access it gave them.")
        }
        // Not offered (`ObjectOp::refusal`); the sentence is still true.
        ResourceKind::Pod | ResourceKind::Node | ResourceKind::Event => {
            format!("The {} is deleted.", kind.as_str())
        }
    }
}

fn scale_effect(replicas: u32, facts: &ObjectFacts) -> String {
    let count = match facts.replicas {
        Some(now) => format!("Changes the replicas from {now} to {replicas}."),
        None => format!("Sets the replicas to {replicas}."),
    };
    if replicas == 0 {
        return format!(
            "{count} All its pods are deleted and nothing serves until it is scaled up again. {}",
            claims_after_scale(facts)
        );
    }
    let down = facts.replicas.is_none_or(|now| now > i64::from(replicas));
    if down {
        format!("{count} {}", claims_after_scale(facts))
    } else {
        count
    }
}

fn claims_after_scale(facts: &ObjectFacts) -> &'static str {
    if facts.claims_go_on_scale {
        "The volume claims of removed pods are deleted, as its retention policy says."
    } else {
        "The volume claims of removed pods stay."
    }
}

fn restart_effect(kind: &str, facts: &ObjectFacts) -> String {
    if facts.on_delete {
        return "The pod template is marked, but no pod is replaced now: the update strategy is \
                OnDelete, so each pod changes only when you delete it."
            .to_owned();
    }
    match facts.partition {
        Some(partition) => format!(
            "Only pods numbered {partition} and up are replaced: the {kind}'s update strategy has \
             partition {partition}."
        ),
        None => format!("Every pod is replaced, following the {kind}'s update strategy."),
    }
}

#[cfg(test)]
mod tests;
