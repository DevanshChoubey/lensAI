//! CrashLoop, ImagePull, PendingPod, NodeDown, NodePressure and RolloutStuck: wrappers over
//! `kubecortex_core::find_problems` (rule C5: one place derives what a failing pod, node or
//! rollout is). This module adds only the hold times of `docs/plans/wave-8.md`.

#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote detector and type names"
)]

use super::{Cx, Draft, Sink, text};
use crate::sre::inputs::Inputs;
use kubecortex_core::sre::{DetectorKind as D, Input};
use kubecortex_core::{Evidence, Problem, ProblemInputs, ProblemKind, find_problems};
use std::time::Duration;

fn evidence<T>(input: &Input<T>) -> Option<Evidence<'_, T>> {
    match input {
        Input::Read { rows, freshness } => Some(Evidence {
            rows,
            freshness: *freshness,
        }),
        Input::Unsupported { .. } => None,
    }
}

fn reason<T>(input: &Input<T>) -> &str {
    match input {
        Input::Unsupported { reason } => reason,
        Input::Read { .. } => "",
    }
}

/// The detector a problem belongs to.
pub(crate) fn detector_of(kind: &ProblemKind) -> D {
    match kind {
        ProblemKind::CrashLoop => D::CrashLoop,
        ProblemKind::ImagePull => D::ImagePull,
        ProblemKind::Pending { .. } => D::PendingPod,
        ProblemKind::NodeNotReady | ProblemKind::NodeUnreachable => D::NodeDown,
        ProblemKind::NodePressure { .. } => D::NodePressure,
        ProblemKind::RolloutStuck
        | ProblemKind::ReplicaFailure { .. }
        | ProblemKind::Unavailable => D::RolloutStuck,
    }
}

/// How long a problem must hold before it is an open finding.
fn hold_of(kind: &ProblemKind, cx: &Cx<'_>) -> Duration {
    match kind {
        ProblemKind::CrashLoop
        | ProblemKind::ImagePull
        | ProblemKind::RolloutStuck
        | ProblemKind::ReplicaFailure { .. } => Duration::ZERO,
        ProblemKind::Pending { .. } => cx.th.pending_incident,
        ProblemKind::NodeNotReady | ProblemKind::NodeUnreachable => cx.th.node_down_hold,
        ProblemKind::NodePressure { .. } => cx.th.node_pressure_hold,
        ProblemKind::Unavailable => cx.th.unavailable_hold,
    }
}

/// The detector a problem belongs to and how long it must hold before it is an open finding.
fn route(kind: &ProblemKind, cx: &Cx<'_>) -> (D, Duration) {
    (detector_of(kind), hold_of(kind, cx))
}

/// The key the finding made from `p` has: how a legacy problem row is matched to the finding that
/// grouping puts in an issue (one implementation of both, rule C5).
pub(crate) fn key_of(
    context: &kubecortex_core::ContextId,
    p: &Problem,
) -> kubecortex_core::sre::FindingKey {
    kubecortex_core::sre::FindingKey::for_subject(
        context,
        detector_of(&p.kind),
        &p.object,
        subject(&p.kind),
    )
}

pub(super) fn detect(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    let problems = find_problems(&ProblemInputs {
        context: cx.context,
        pods: evidence(&inputs.pods),
        deployments: evidence(&inputs.deployments),
        nodes: evidence(&inputs.nodes),
        events: evidence(&inputs.events),
        now: cx.now,
        pending_grace: cx.th.pending_grace,
    });
    for p in &problems {
        let (detector, hold) = route(&p.kind, cx);
        sink.findings.push(finding(cx, p, detector, hold));
    }
    // A detector ran when every input it needs was read; events only add a reason to Pending.
    let pods = matches!(inputs.pods, Input::Read { .. });
    let nodes = matches!(inputs.nodes, Input::Read { .. });
    let deployments = matches!(inputs.deployments, Input::Read { .. });
    let outcome = |sink: &mut Sink, d: D, ok: bool, why: &str| {
        if ok {
            sink.ran(d, Vec::new());
        } else {
            sink.unsupported(d, why);
        }
    };
    let pods_why = format!("pods: {}", reason(&inputs.pods));
    let nodes_why = format!("nodes: {}", reason(&inputs.nodes));
    let deployments_why = format!("deployments: {}", reason(&inputs.deployments));
    outcome(sink, D::CrashLoop, pods, &pods_why);
    outcome(sink, D::ImagePull, pods, &pods_why);
    outcome(sink, D::PendingPod, pods, &pods_why);
    outcome(sink, D::NodeDown, nodes, &nodes_why);
    outcome(sink, D::NodePressure, nodes, &nodes_why);
    outcome(sink, D::RolloutStuck, deployments, &deployments_why);
}

fn finding(cx: &Cx<'_>, p: &Problem, detector: D, hold: Duration) -> kubecortex_core::sre::Finding {
    let mut draft = Draft::open(detector, p.object.clone(), p.freshness)
        .subject(subject(&p.kind))
        .began(p.since)
        .reading(text("Why", &p.summary));
    if let ProblemKind::NodePressure { pressure } = &p.kind {
        draft = draft.reading(text("Pressure", pressure.condition_kind()));
    }
    // A finding whose hold time has not passed waits. With no time from the cluster the hold
    // cannot be checked, so the problem is reported as it is.
    if let Some(began) = p.since {
        let opens = began + hold;
        if cx.now < opens {
            draft = draft.waiting_until(opens);
        }
    }
    draft.build(cx)
}

/// Separates two problems of one detector on one object (a node's memory and disk pressure, a
/// Deployment's stalled rollout and its unavailability).
fn subject(kind: &ProblemKind) -> &'static str {
    match kind {
        ProblemKind::CrashLoop => "crash-loop",
        ProblemKind::ImagePull => "image-pull",
        ProblemKind::Pending { .. } => "pending",
        ProblemKind::NodeNotReady => "not-ready",
        ProblemKind::NodeUnreachable => "unreachable",
        ProblemKind::NodePressure { pressure } => pressure.condition_kind(),
        ProblemKind::RolloutStuck => "stalled",
        ProblemKind::ReplicaFailure { .. } => "replica-failure",
        ProblemKind::Unavailable => "unavailable",
    }
}
