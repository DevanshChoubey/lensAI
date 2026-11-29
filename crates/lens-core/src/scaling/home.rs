//! The scaling home (Wave 11): which tools were found, one row per workload with its scaler,
//! current, desired, min and max, and the attention list. Every word comes from a field the
//! backend read; the UI only draws it (rule C5).

use super::chain::pools_at_limit;
use super::common::{ToolRead, WorkloadRef};
use super::hpa::HpaDetail;
use super::inputs::ScalingInputs;
use super::karpenter::NodeClaimStage;
use crate::CondState;
use crate::known::Known;
use crate::operators::ManagedBy;
use serde::{Deserialize, Serialize};

/// A scaling tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ScalingTool {
    /// `autoscaling/v2` HPA, built in.
    Hpa,
    /// KEDA.
    Keda,
    /// Vertical Pod Autoscaler.
    Vpa,
    /// Karpenter.
    Karpenter,
}

impl ScalingTool {
    /// Every tool, in the order the home lists them.
    pub const ALL: [Self; 4] = [Self::Hpa, Self::Keda, Self::Vpa, Self::Karpenter];

    /// The name shown.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Hpa => "HPA",
            Self::Keda => "KEDA",
            Self::Vpa => "VPA",
            Self::Karpenter => "Karpenter",
        }
    }
}

/// One count line of a found tool, for example `ScaledObjects: 2`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CountLine {
    /// What is counted.
    pub label: String,
    /// How many.
    pub count: usize,
}

/// One tool and what reading it gave.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolStatus {
    /// The tool.
    pub tool: ScalingTool,
    /// Counts when found, otherwise why not.
    pub read: ToolRead<Vec<CountLine>>,
}

/// What scales a workload.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ScalerKind {
    /// A KEDA `ScaledObject`.
    ScaledObject,
    /// An HPA.
    Hpa,
    /// A VPA.
    Vpa,
}

/// One scaler of a workload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scaler {
    /// The kind.
    pub kind: ScalerKind,
    /// The name.
    pub name: String,
}

/// A row's status, closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RowStatus {
    /// Pods wait for a node.
    PendingPods {
        /// How many.
        count: usize,
    },
    /// The HPA reports `ScalingActive` False.
    NotActive {
        /// Reason and message as reported.
        reason: String,
    },
    /// The `ScaledObject` is paused.
    Paused,
    /// `ScalingLimited` True, `TooFewReplicas`.
    HeldAtMinimum,
    /// `ScalingLimited` True, `TooManyReplicas`.
    HeldAtMaximum,
    /// An HPA is computing a count inside its range.
    WithinRange,
    /// Only a VPA targets the workload: replicas are not scaled.
    VerticalOnly,
    /// No HPA, `ScaledObject` or VPA targets it, among kinds that could be read.
    NoAutoscaler,
    /// Whether a scaler targets it cannot be told.
    Unknown {
        /// Why.
        reason: String,
    },
}

/// One workload on the home.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScalingRow {
    /// The workload.
    pub workload: WorkloadRef,
    /// Its scalers, from `scaleTargetRef` and `targetRef` fields.
    pub scalers: Vec<Scaler>,
    /// HPA `status.currentReplicas`, else the workload's `status.replicas`.
    pub current: u32,
    /// HPA `status.desiredReplicas`; `None` with no HPA or none reported.
    pub desired: Option<u32>,
    /// HPA `spec.minReplicas`, else the `ScaledObject`'s.
    pub min: Option<u32>,
    /// HPA `spec.maxReplicas`, else the `ScaledObject`'s.
    pub max: Option<u32>,
    /// Ready replicas.
    pub ready: u32,
    /// Pending pods resolved to this workload by owner references.
    pub pending: usize,
    /// The status.
    pub status: RowStatus,
    /// Who manages the workload.
    pub managed_by: ManagedBy,
}

/// What an attention item is about, closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AttentionKind {
    /// A `NodePool` at a limit.
    NodePoolAtLimit,
    /// Pods wait for a node.
    PendingPods,
    /// An HPA is not computing a count.
    HpaNotActive,
    /// A `ScaledObject` is paused.
    ScaledObjectPaused,
    /// A `ScaledObject` is not Ready.
    ScaledObjectNotReady,
    /// A `NodeClaim` is not Ready.
    NodeClaimNotReady,
}

/// How serious.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum AttentionLevel {
    /// Needs a look.
    Warn,
    /// Is blocking something.
    Bad,
}

/// One entry of the attention list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AttentionItem {
    /// What it is about.
    pub kind: AttentionKind,
    /// How serious.
    pub level: AttentionLevel,
    /// The object, `Kind namespace/name` or `Kind name`.
    pub subject: String,
    /// The facts, from fields.
    pub detail: String,
}

/// The scaling home.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScalingHome {
    /// The four tools.
    pub tools: Vec<ToolStatus>,
    /// Workloads, sorted by namespace, name, kind.
    pub rows: Vec<ScalingRow>,
    /// Things to look at.
    pub attention: Vec<AttentionItem>,
}

fn tool_status(inputs: &ScalingInputs, tool: ScalingTool) -> ToolStatus {
    let line = |label: &str, count: usize| CountLine {
        label: label.to_owned(),
        count,
    };
    let read = match tool {
        ScalingTool::Hpa => inputs.hpas.clone().map(|h| vec![line("HPAs", h.len())]),
        ScalingTool::Vpa => inputs.vpas.clone().map(|v| vec![line("VPAs", v.len())]),
        ScalingTool::Keda => inputs.keda.clone().map(|k| {
            vec![
                line("ScaledObjects", k.scaled_objects.len()),
                line("trigger authentications", k.auths.len()),
            ]
        }),
        ScalingTool::Karpenter => inputs.karpenter.clone().map(|k| {
            vec![
                line("NodePools", k.pools.len()),
                line("NodeClaims", k.claims.len()),
            ]
        }),
    };
    ToolStatus { tool, read }
}

fn row(inputs: &ScalingInputs, w: &super::inputs::WorkloadInfo) -> ScalingRow {
    let r = &w.workload;
    let hpas: Vec<&HpaDetail> = inputs.hpas.value().map_or_default(|all| {
        all.iter()
            .filter(|h| h.target.points_at(&h.namespace, r))
            .collect()
    });
    let sos: Vec<_> = inputs.keda.value().map_or_default(|k| {
        k.scaled_objects
            .iter()
            .filter(|s| s.target.points_at(&s.namespace, r))
            .collect()
    });
    let vpas: Vec<_> = inputs.vpas.value().map_or_default(|all| {
        all.iter()
            .filter(|v| v.target.points_at(&v.namespace, r))
            .collect()
    });
    let mut scalers: Vec<Scaler> = sos
        .iter()
        .map(|s| Scaler {
            kind: ScalerKind::ScaledObject,
            name: s.name.clone(),
        })
        .chain(hpas.iter().map(|h| Scaler {
            kind: ScalerKind::Hpa,
            name: h.name.clone(),
        }))
        .chain(vpas.iter().map(|v| Scaler {
            kind: ScalerKind::Vpa,
            name: v.name.clone(),
        }))
        .collect();
    scalers.sort_by(|a, b| (a.kind, &a.name).cmp(&(b.kind, &b.name)));
    let pending = inputs
        .pending
        .iter()
        .filter(|p| p.controller.as_ref() == Some(r))
        .count();
    let hpa = hpas.first();
    let so = sos.first();
    let status = status_of(inputs, &hpas, &sos, !vpas.is_empty(), pending);
    ScalingRow {
        workload: r.clone(),
        scalers,
        current: hpa
            .and_then(|h| h.current_replicas)
            .unwrap_or(w.status_replicas),
        desired: hpa.and_then(|h| h.desired_replicas),
        min: hpa.map_or_else(|| so.and_then(|s| s.min_replicas), |h| h.min_replicas),
        max: hpa.map_or_else(|| so.and_then(|s| s.max_replicas), |h| Some(h.max_replicas)),
        ready: w.ready_replicas,
        pending,
        status,
        managed_by: w.managed_by.clone(),
    }
}

fn status_of(
    inputs: &ScalingInputs,
    hpas: &[&HpaDetail],
    sos: &[&super::keda::ScaledObject],
    has_vpa: bool,
    pending: usize,
) -> RowStatus {
    if pending > 0 {
        return RowStatus::PendingPods { count: pending };
    }
    if let Some(reason) = hpas.iter().find_map(|h| h.inactive_reason()) {
        return RowStatus::NotActive { reason };
    }
    if sos.iter().any(|s| s.pause.is_paused()) {
        return RowStatus::Paused;
    }
    if hpas.iter().any(|h| h.held_at_minimum()) {
        return RowStatus::HeldAtMinimum;
    }
    if hpas.iter().any(|h| h.held_at_maximum()) {
        return RowStatus::HeldAtMaximum;
    }
    if !hpas.is_empty() {
        return RowStatus::WithinRange;
    }
    if has_vpa {
        return RowStatus::VerticalOnly;
    }
    if !sos.is_empty() {
        return RowStatus::WithinRange;
    }
    unread_reason(inputs).map_or(RowStatus::NoAutoscaler, |reason| RowStatus::Unknown {
        reason,
    })
}

/// Why a "no autoscaler" answer cannot be given: some scaler kind could not be read (an absent
/// KEDA or VPA CRD is an answer, not a gap).
fn unread_reason(inputs: &ScalingInputs) -> Option<String> {
    let gap = |name: &str, r: &dyn Fn() -> Option<String>, absent_ok: bool, absent: bool| {
        if absent_ok && absent {
            None
        } else {
            r().map(|w| format!("{name} cannot be read: {w}"))
        }
    };
    [
        gap("HPAs", &|| inputs.hpas.why_not(), false, false),
        gap(
            "VPAs",
            &|| inputs.vpas.why_not(),
            true,
            inputs.vpas.is_not_installed(),
        ),
        gap(
            "ScaledObjects",
            &|| inputs.keda.why_not(),
            true,
            inputs.keda.is_not_installed(),
        ),
    ]
    .into_iter()
    .flatten()
    .next()
}

fn attention(inputs: &ScalingInputs, rows: &[ScalingRow]) -> Vec<AttentionItem> {
    let mut out = Vec::new();
    for p in pools_at_limit(inputs) {
        out.push(AttentionItem {
            kind: AttentionKind::NodePoolAtLimit,
            level: AttentionLevel::Bad,
            subject: format!("NodePool {}", p.split(':').next().unwrap_or("")),
            detail: p,
        });
    }
    for r in rows {
        let who = format!(
            "{} {}/{}",
            r.workload.kind.kind_name(),
            r.workload.namespace,
            r.workload.name
        );
        match &r.status {
            RowStatus::PendingPods { count } => out.push(AttentionItem {
                kind: AttentionKind::PendingPods,
                level: AttentionLevel::Warn,
                subject: who,
                detail: format!("{count} pending pod(s)"),
            }),
            RowStatus::NotActive { reason } => out.push(AttentionItem {
                kind: AttentionKind::HpaNotActive,
                level: AttentionLevel::Warn,
                subject: who,
                detail: reason.clone(),
            }),
            RowStatus::Paused
            | RowStatus::HeldAtMinimum
            | RowStatus::HeldAtMaximum
            | RowStatus::WithinRange
            | RowStatus::VerticalOnly
            | RowStatus::NoAutoscaler
            | RowStatus::Unknown { .. } => {}
        }
    }
    if let Some(k) = inputs.keda.value() {
        for s in &k.scaled_objects {
            let subject = format!("ScaledObject {}/{}", s.namespace, s.name);
            if s.pause.is_paused() {
                out.push(AttentionItem {
                    kind: AttentionKind::ScaledObjectPaused,
                    level: AttentionLevel::Warn,
                    subject: subject.clone(),
                    detail: format!("paused by the annotation {}", super::keda::KEDA_PAUSED),
                });
            }
            if let Some(c) = s
                .condition("Ready")
                .filter(|c| c.status == Known::Value(CondState::False))
            {
                out.push(AttentionItem {
                    kind: AttentionKind::ScaledObjectNotReady,
                    level: AttentionLevel::Warn,
                    subject,
                    detail: format!("{}: {}", c.reason, c.message),
                });
            }
        }
    }
    out.extend(claim_attention(inputs));
    out.sort_by(|a, b| (a.kind, &a.subject).cmp(&(b.kind, &b.subject)));
    out
}

/// `NodeClaims` that are neither ready nor still launching.
fn claim_attention(inputs: &ScalingInputs) -> Vec<AttentionItem> {
    let mut out = Vec::new();
    if let Some(k) = inputs.karpenter.value() {
        for c in &k.claims {
            if let Known::Value(stage) = c.stage()
                && stage != NodeClaimStage::Ready
                && stage != NodeClaimStage::Launching
            {
                out.push(AttentionItem {
                    kind: AttentionKind::NodeClaimNotReady,
                    level: AttentionLevel::Warn,
                    subject: format!("NodeClaim {}", c.name),
                    detail: c
                        .conditions
                        .iter()
                        .find(|x| x.status != Known::Value(CondState::True))
                        .map_or_default(|x| format!("{} {}", x.kind, x.message)),
                });
            }
        }
    }
    out
}

/// Builds the home from what was read.
pub fn scaling_home(inputs: &ScalingInputs) -> ScalingHome {
    let mut rows: Vec<ScalingRow> = inputs.workloads.iter().map(|w| row(inputs, w)).collect();
    rows.sort_by(|a, b| {
        (&a.workload.namespace, &a.workload.name, a.workload.kind).cmp(&(
            &b.workload.namespace,
            &b.workload.name,
            b.workload.kind,
        ))
    });
    let attention = attention(inputs, &rows);
    ScalingHome {
        tools: ScalingTool::ALL
            .iter()
            .map(|t| tool_status(inputs, *t))
            .collect(),
        rows,
        attention,
    }
}
