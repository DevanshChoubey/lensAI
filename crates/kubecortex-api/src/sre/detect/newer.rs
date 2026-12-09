//! The new detectors of Wave 32 that read their own input shapes (IR-5 to IR-8) or events:
//! BrokenReference, StuckDeleting, LoadBalancerNoAddress, VolumeLost, DisruptionBudgetBlocking,
//! OperatorConditionFalse, AdmissionRefused, StuckAfterScheduling. KubeletSkew is in `skew.rs`.

#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote detector and type names"
)]

use super::{Cx, Draft, Sink, count, namespace_anchor, rows, seconds, since, text, time};
use crate::sre::inputs::Inputs;
use kubecortex_core::sre::{DetectorKind as D, Presence, VolumePhase};
use kubecortex_core::{EventRow, EventType, PodPhase, ResourceKind};

pub(super) fn detect(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    broken_reference(cx, inputs, sink);
    stuck_deleting(cx, inputs, sink);
    load_balancer(cx, inputs, sink);
    volume_lost(cx, inputs, sink);
    budget(cx, inputs, sink);
    operator(cx, inputs, sink);
    aggregated_api(cx, inputs, sink);
    admission(cx, inputs, sink);
    stuck_after_scheduling(cx, inputs, sink);
}

fn broken_reference(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    let (checks, freshness) = match rows(&inputs.references) {
        Ok(r) => r,
        Err(reason) => return sink.unsupported(D::BrokenReference, reason),
    };
    let mut unchecked = Vec::new();
    for c in checks {
        let target = match &c.to_namespace {
            Some(ns) => format!("{} {ns}/{}", c.to_kind.as_str(), c.to_name),
            None => format!("{} {}", c.to_kind.as_str(), c.to_name),
        };
        match &c.presence {
            Presence::Found => {}
            Presence::Unknown { reason } => unchecked.push(format!("{target}: {reason}")),
            Presence::Missing => sink.findings.push(
                Draft::open(D::BrokenReference, c.from.clone(), freshness)
                    .subject(&target)
                    .reading(text("Missing", &target))
                    .build(cx),
            ),
        }
    }
    sink.ran(D::BrokenReference, unchecked);
}

fn stuck_deleting(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    let (objects, freshness) = match rows(&inputs.deleting) {
        Ok(r) => r,
        Err(reason) => return sink.unsupported(D::StuckDeleting, reason),
    };
    for o in objects {
        let age = since(cx.now, o.deletion_requested);
        if age >= cx.th.stuck_deleting {
            let names = if o.finalizers.is_empty() {
                "none".to_owned()
            } else {
                o.finalizers.join(", ")
            };
            sink.findings.push(
                Draft::open(D::StuckDeleting, o.object.clone(), freshness)
                    .began(Some(o.deletion_requested))
                    .reading(seconds("Deleting for", age))
                    .reading(text("Finalizers", &names))
                    .build(cx),
            );
        }
    }
    sink.ran(D::StuckDeleting, Vec::new());
}

fn load_balancer(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    let (services, freshness) = match rows(&inputs.load_balancers) {
        Ok(r) => r,
        Err(reason) => return sink.unsupported(D::LoadBalancerNoAddress, reason),
    };
    for s in services {
        let age = since(cx.now, s.created);
        if !s.has_address && age >= cx.th.load_balancer {
            sink.findings.push(
                Draft::open(D::LoadBalancerNoAddress, s.service.clone(), freshness)
                    .began(Some(s.created))
                    .reading(seconds("Without an address for", age))
                    .build(cx),
            );
        }
    }
    sink.ran(D::LoadBalancerNoAddress, Vec::new());
}

fn volume_lost(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    let (volumes, freshness) = match rows(&inputs.volumes) {
        Ok(r) => r,
        Err(reason) => return sink.unsupported(D::VolumeLost, reason),
    };
    for v in volumes {
        let lost = match &v.phase {
            VolumePhase::Failed => {
                (v.object.kind == ResourceKind::PersistentVolume).then_some("Failed")
            }
            VolumePhase::Lost => {
                (v.object.kind == ResourceKind::PersistentVolumeClaim).then_some("Lost")
            }
            VolumePhase::Pending
            | VolumePhase::Available
            | VolumePhase::Bound
            | VolumePhase::Released
            | VolumePhase::Other(_) => None,
        };
        if let Some(phase) = lost {
            sink.findings.push(
                Draft::open(D::VolumeLost, v.object.clone(), freshness)
                    .reading(text("Phase", phase))
                    .build(cx),
            );
        }
    }
    sink.ran(D::VolumeLost, Vec::new());
}

fn budget(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    let (budgets, freshness) = match rows(&inputs.budgets) {
        Ok(r) => r,
        Err(reason) => return sink.unsupported(D::DisruptionBudgetBlocking, reason),
    };
    let mut unchecked = Vec::new();
    for b in budgets.iter().filter(|b| b.disruptions_allowed == 0) {
        match b.blocked_since {
            None => unchecked.push(format!(
                "{}: allows no disruptions, no time recorded for how long",
                b.budget
            )),
            Some(at) => {
                let age = since(cx.now, at);
                if age >= cx.th.budget_blocking {
                    sink.findings.push(
                        Draft::open(D::DisruptionBudgetBlocking, b.anchor.clone(), freshness)
                            .subject(&b.budget)
                            .began(Some(at))
                            .reading(text("Disruption budget", &b.budget))
                            .reading(seconds("Allowing none for", age))
                            .build(cx),
                    );
                }
            }
        }
    }
    sink.ran(D::DisruptionBudgetBlocking, unchecked);
}

fn operator(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    let (conditions, freshness) = match rows(&inputs.operator_conditions) {
        Ok(r) => r,
        Err(reason) => return sink.unsupported(D::OperatorConditionFalse, reason),
    };
    for c in conditions {
        let age = since(cx.now, c.false_since);
        if age >= cx.th.operator_hold {
            sink.findings.push(
                Draft::open(D::OperatorConditionFalse, c.anchor.clone(), freshness)
                    .subject(&c.subject)
                    .began(Some(c.false_since))
                    .reading(text("Operator", c.operator.label()))
                    .reading(text("Resource", &c.subject))
                    .reading(text("Condition", &c.condition))
                    .reading(text("Reason", &c.reason))
                    .reading(seconds("False for", age))
                    .build(cx),
            );
        }
    }
    sink.ran(D::OperatorConditionFalse, Vec::new());
}

/// An `APIService` that has not been `Available` for the operator hold (Wave 37). The finding is
/// about the Service behind it, which is the object the cluster names in `spec.service`.
fn aggregated_api(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    let (services, freshness) = match rows(&inputs.api_services) {
        Ok(r) => r,
        Err(reason) => return sink.unsupported(D::AggregatedApiUnavailable, reason),
    };
    for s in services {
        let age = since(cx.now, s.false_since);
        if age >= cx.th.operator_hold {
            sink.findings.push(
                Draft::open(D::AggregatedApiUnavailable, s.backing.clone(), freshness)
                    .subject(&s.name)
                    .began(Some(s.false_since))
                    .reading(text("APIService", &s.name))
                    .reading(text("Reason", &s.reason))
                    .reading(text("Message", &s.message))
                    .reading(seconds("Unavailable for", age))
                    .build(cx),
            );
        }
    }
    sink.ran(D::AggregatedApiUnavailable, Vec::new());
}

/// The refusal wording the API server uses (pending K: no recorded documentation URL).
fn refusal_kind(message: &str) -> Option<&'static str> {
    if message.contains("exceeded quota") {
        Some("Quota")
    } else if message.contains("admission webhook") && message.contains("denied the request") {
        Some("Admission webhook")
    } else if message.contains("violates PodSecurity") {
        Some("Pod Security")
    } else {
        None
    }
}

fn admission(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    let (events, freshness) = match rows(&inputs.events) {
        Ok(r) => r,
        Err(reason) => return sink.unsupported(D::AdmissionRefused, reason),
    };
    for e in events.iter().filter(|e| is_refusal_candidate(e)) {
        let Some(last) = e.last_seen else { continue };
        let Some(what) = refusal_kind(&e.message) else {
            continue;
        };
        if since(cx.now, last) > cx.th.admission_recent {
            continue;
        }
        let controller = format!("{}/{}", e.involved.0, e.involved.1);
        let subject = format!("{controller}|{what}");
        sink.findings.push(
            Draft::open(
                D::AdmissionRefused,
                namespace_anchor(cx.context, &e.namespace),
                freshness,
            )
            .subject(&subject)
            .began(e.first_seen)
            .reading(text("Refused by", what))
            .reading(text("Controller", &controller))
            .reading(text("Message", &e.message))
            .reading(count("Times", u64::from(e.count)))
            .build(cx),
        );
    }
    sink.ran(D::AdmissionRefused, Vec::new());
}

fn is_refusal_candidate(e: &EventRow) -> bool {
    e.event_type == EventType::Warning && e.reason == "FailedCreate"
}

fn stuck_after_scheduling(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    let (pods, freshness) = match rows(&inputs.pods) {
        Ok(r) => r,
        Err(reason) => return sink.unsupported(D::StuckAfterScheduling, reason),
    };
    let events: &[EventRow] = rows(&inputs.events).map_or(&[], |(e, _)| e);
    let mut unchecked = Vec::new();
    for p in pods {
        let (PodPhase::Pending, Some(node)) = (&p.phase, &p.node) else {
            continue;
        };
        let Some(created) = p.created else {
            unchecked.push(format!("{}/{}: no creation time", p.namespace, p.name));
            continue;
        };
        let age = since(cx.now, created);
        if age < cx.th.scheduled_grace {
            continue;
        }
        let object = super::object(cx.context, ResourceKind::Pod, Some(&p.namespace), &p.name);
        let mut draft = Draft::open(D::StuckAfterScheduling, object, freshness)
            .began(Some(created))
            .reading(text("Node", node))
            .reading(text("Status", &p.status))
            .reading(seconds("Not started for", age));
        let latest = events
            .iter()
            .filter(|e| {
                e.event_type == EventType::Warning
                    && matches!(e.reason.as_str(), "FailedAttachVolume" | "FailedMount")
                    && e.involved == ("Pod".to_owned(), p.name.clone())
                    && e.namespace == p.namespace
            })
            .max_by_key(|e| e.last_seen);
        if let Some(e) = latest {
            draft = draft.reading(text("Event", &format!("{}: {}", e.reason, e.message)));
            if let Some(at) = e.last_seen {
                draft = draft.reading(time("Event last seen", at));
            }
        }
        sink.findings.push(draft.build(cx));
    }
    sink.ran(D::StuckAfterScheduling, unchecked);
}
