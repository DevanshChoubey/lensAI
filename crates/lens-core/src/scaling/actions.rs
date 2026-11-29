//! The three confirmed scaling actions (Wave 11): pin replicas, KEDA pause and resume, Karpenter
//! protect and unprotect. Each is a JSON merge patch for the gated patch (`dryRun`, then bound to
//! the resource version). Pin replicas names, from the engine, who will override it.

use super::common::{ScalableKind, WorkloadRef};
use super::inputs::ScalingInputs;
use super::karpenter::DO_NOT_DISRUPT;
use super::keda::{KEDA_PAUSED, KEDA_PAUSED_REPLICAS, KedaPause};
use crate::operators::{FluxKind, ManagedBy};
use crate::{ActionRisk, ContextId, GatedPatchTarget};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Something that will write the workload's replica count after a pin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Overrider {
    /// An HPA whose `spec.scaleTargetRef` is the workload.
    Hpa {
        /// Its name.
        name: String,
        /// The `ScaledObject` that owns it (`ownerReferences`), when one does.
        owned_by_scaled_object: Option<String>,
    },
    /// A `ScaledObject` whose `spec.scaleTargetRef` is the workload.
    ScaledObject {
        /// Its name.
        name: String,
        /// Whether it is paused.
        paused: KedaPause,
    },
    /// A delivery tool that manages the workload (labels and annotations).
    ManagedBy(ManagedBy),
    /// HPAs could not be read, so whether one overrides is unknown.
    HpaUnknown {
        /// Why.
        reason: String,
    },
}

/// One patch ready for `prepare_merge_patch`.
#[derive(Debug, Clone, PartialEq)]
pub struct ScalingPatch {
    /// The object.
    pub target: GatedPatchTarget,
    /// The merge patch, without the resource version (the backend adds it).
    pub patch: Value,
    /// The button word.
    pub verb: String,
    /// The risk.
    pub risk: ActionRisk,
    /// One sentence naming what the patch does, and who may override it.
    pub effect: String,
    /// Whether a controller does the real work.
    pub controller_dependent: bool,
}

/// Who will override a pin of `workload`, from the fields that name it.
pub fn overriders(inputs: &ScalingInputs, workload: &WorkloadRef) -> Vec<Overrider> {
    let mut out = Vec::new();
    match &inputs.hpas {
        super::common::ToolRead::Read(all) => {
            for h in all
                .iter()
                .filter(|h| h.target.points_at(&h.namespace, workload))
            {
                out.push(Overrider::Hpa {
                    name: h.name.clone(),
                    owned_by_scaled_object: h.scaled_object_owner().map(|o| o.name.clone()),
                });
            }
        }
        problem @ (super::common::ToolRead::NotInstalled { .. }
        | super::common::ToolRead::NotReadable { .. }
        | super::common::ToolRead::UnsupportedVersion { .. }) => out.push(Overrider::HpaUnknown {
            reason: problem.why_not().unwrap_or_default(),
        }),
    }
    if let Some(k) = inputs.keda.value() {
        for s in k
            .scaled_objects
            .iter()
            .filter(|s| s.target.points_at(&s.namespace, workload))
        {
            out.push(Overrider::ScaledObject {
                name: s.name.clone(),
                paused: s.pause.clone(),
            });
        }
    }
    if let Some(w) = inputs.workloads.iter().find(|w| &w.workload == workload)
        && w.managed_by != ManagedBy::None
    {
        out.push(Overrider::ManagedBy(w.managed_by.clone()));
    }
    out
}

fn managed_text(m: &ManagedBy) -> String {
    match m {
        ManagedBy::ArgoCd { app } => format!("Argo CD Application {app}"),
        ManagedBy::Flux {
            kind: FluxKind::Kustomization,
            name,
        } => format!("Flux Kustomization {name}"),
        ManagedBy::Flux {
            kind: FluxKind::HelmRelease,
            name,
        } => format!("Flux HelmRelease {name}"),
        ManagedBy::Helm { release } => format!("Helm release {release}"),
        ManagedBy::None => "no delivery tool".to_owned(),
    }
}

fn override_sentence(o: &Overrider) -> String {
    match o {
        Overrider::Hpa {
            name,
            owned_by_scaled_object: Some(so),
        } => format!(
            "HPA {name}, owned by ScaledObject {so}, will write its own desired count again on its next sync."
        ),
        Overrider::Hpa {
            name,
            owned_by_scaled_object: None,
        } => {
            format!("HPA {name} will write its own desired count again on its next sync.")
        }
        Overrider::ScaledObject { name, paused } if paused.is_paused() => format!(
            "ScaledObject {name} is paused; whether it writes replicas while paused is KEDA's decision."
        ),
        Overrider::ScaledObject {
            name,
            paused:
                KedaPause::Running
                | KedaPause::Unsupported { .. }
                | KedaPause::Paused
                | KedaPause::PausedAtReplicas { .. },
        } => {
            format!("ScaledObject {name} targets this workload and may scale it again.")
        }
        Overrider::ManagedBy(m) => format!(
            "{} manages this workload and may revert the change on its next sync.",
            managed_text(m)
        ),
        Overrider::HpaUnknown { reason } => {
            format!("Whether an HPA overrides this could not be read: {reason}")
        }
    }
}

/// Pin replicas: `spec.replicas` of `workload` to `to`. Zero is destructive (rule A4).
pub fn pin_replicas(
    context: &ContextId,
    workload: &WorkloadRef,
    from: Option<u32>,
    to: u32,
    overriders: &[Overrider],
) -> ScalingPatch {
    let kind: ScalableKind = workload.kind;
    let was = from.map_or_else(|| "its current value".to_owned(), |n| n.to_string());
    let mut effect = format!(
        "Sets spec.replicas of {} {}/{} from {was} to {to}.",
        kind.kind_name(),
        workload.namespace,
        workload.name
    );
    if overriders.is_empty() {
        effect
            .push_str(" No HPA, ScaledObject or delivery tool that names this workload was found.");
    }
    for o in overriders {
        effect.push(' ');
        effect.push_str(&override_sentence(o));
    }
    ScalingPatch {
        target: GatedPatchTarget {
            context: context.clone(),
            group: kind.group().to_owned(),
            version: kind.version().to_owned(),
            kind: kind.kind_name().to_owned(),
            plural: kind.plural().to_owned(),
            namespace: Some(workload.namespace.clone()),
            name: workload.name.clone(),
        },
        patch: json!({"spec": {"replicas": to}}),
        verb: "Pin replicas".to_owned(),
        risk: if to == 0 {
            ActionRisk::Destructive
        } else {
            ActionRisk::Write
        },
        effect,
        controller_dependent: false,
    }
}

fn keda_target(context: &ContextId, namespace: &str, name: &str) -> GatedPatchTarget {
    GatedPatchTarget {
        context: context.clone(),
        group: "keda.sh".to_owned(),
        version: "v1alpha1".to_owned(),
        kind: "ScaledObject".to_owned(),
        plural: "scaledobjects".to_owned(),
        namespace: Some(namespace.to_owned()),
        name: name.to_owned(),
    }
}

fn managed_warning(m: &ManagedBy) -> String {
    match m {
        ManagedBy::None => String::new(),
        ManagedBy::ArgoCd { .. } | ManagedBy::Flux { .. } | ManagedBy::Helm { .. } => format!(
            " {} manages this object and may revert the annotation.",
            managed_text(m)
        ),
    }
}

/// Pauses a `ScaledObject`: adds `autoscaling.keda.sh/paused: "true"`.
pub fn pause_scaled_object(
    context: &ContextId,
    namespace: &str,
    name: &str,
    managed_by: &ManagedBy,
) -> ScalingPatch {
    ScalingPatch {
        target: keda_target(context, namespace, name),
        patch: json!({"metadata": {"annotations": {KEDA_PAUSED: "true"}}}),
        verb: "Pause".to_owned(),
        risk: ActionRisk::Write,
        effect: format!(
            "Adds the annotation {KEDA_PAUSED}: \"true\" to ScaledObject {namespace}/{name}. It asks KEDA to stop scaling the workload. Reversible with Resume.{}",
            managed_warning(managed_by)
        ),
        controller_dependent: true,
    }
}

/// Resumes a `ScaledObject`: removes both pause annotations (a merge patch with `null`).
pub fn resume_scaled_object(
    context: &ContextId,
    namespace: &str,
    name: &str,
    managed_by: &ManagedBy,
) -> ScalingPatch {
    ScalingPatch {
        target: keda_target(context, namespace, name),
        patch: json!({"metadata": {"annotations": {KEDA_PAUSED: null, KEDA_PAUSED_REPLICAS: null}}}),
        verb: "Resume".to_owned(),
        risk: ActionRisk::Write,
        effect: format!(
            "Removes the annotations {KEDA_PAUSED} and {KEDA_PAUSED_REPLICAS} from ScaledObject {namespace}/{name}, which asks KEDA to scale from its triggers again.{}",
            managed_warning(managed_by)
        ),
        controller_dependent: true,
    }
}

/// What a do-not-disrupt mark is put on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProtectKind {
    /// A node.
    Node,
    /// A pod.
    Pod,
    /// A `NodeClaim`.
    NodeClaim,
}

/// Protects (`karpenter.sh/do-not-disrupt: "true"`) or unprotects (annotation removed).
pub fn protect(
    context: &ContextId,
    what: ProtectKind,
    namespace: Option<&str>,
    name: &str,
    protect: bool,
) -> ScalingPatch {
    let (group, version, kind, plural, scope) = match what {
        ProtectKind::Node => ("", "v1", "Node", "nodes", None),
        ProtectKind::Pod => ("", "v1", "Pod", "pods", namespace),
        ProtectKind::NodeClaim => ("karpenter.sh", "v1", "NodeClaim", "nodeclaims", None),
    };
    let (patch, effect) = if protect {
        (
            json!({"metadata": {"annotations": {DO_NOT_DISRUPT: "true"}}}),
            format!(
                "Adds the annotation {DO_NOT_DISRUPT}: \"true\" to {kind} {name}. Karpenter reads it when choosing what to disrupt. Reversible with Allow disruption."
            ),
        )
    } else {
        (
            json!({"metadata": {"annotations": {DO_NOT_DISRUPT: null}}}),
            format!(
                "Removes the annotation {DO_NOT_DISRUPT} from {kind} {name}, so Karpenter may choose it for disruption again."
            ),
        )
    };
    ScalingPatch {
        target: GatedPatchTarget {
            context: context.clone(),
            group: group.to_owned(),
            version: version.to_owned(),
            kind: kind.to_owned(),
            plural: plural.to_owned(),
            namespace: scope.map(str::to_owned),
            name: name.to_owned(),
        },
        patch,
        verb: if protect {
            "Protect from disruption"
        } else {
            "Allow disruption"
        }
        .to_owned(),
        risk: ActionRisk::Write,
        effect,
        controller_dependent: true,
    }
}
