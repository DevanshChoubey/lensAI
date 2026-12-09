//! Restart, OomKill and ProbeFailing.

#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote detector and type names"
)]

use super::{Cx, Draft, Sink, count, object, rows, seconds, since, text};
use crate::sre::inputs::Inputs;
use kubecortex_core::ResourceKind;
use kubecortex_core::sre::{DetectorKind as D, Input, RestartBaseline};
use std::collections::BTreeMap;

pub(super) fn detect(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    restart(cx, inputs, sink);
    oom(cx, inputs, sink);
    probes(cx, inputs, sink);
}

fn restart(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    let (pods, freshness) = match rows(&inputs.pods) {
        Ok(r) => r,
        Err(reason) => return sink.unsupported(D::Restart, &format!("pods: {reason}")),
    };
    let baselines: &[RestartBaseline] = match &inputs.restart_baselines {
        Input::Read { rows, .. } => rows,
        Input::Unsupported { .. } => &[],
    };
    for p in pods.iter().filter(|p| p.restarts > 0) {
        let pod = object(cx.context, ResourceKind::Pod, Some(&p.namespace), &p.name);
        let baseline = baselines.iter().find(|b| b.pod == pod);
        let days = baseline.map_or(0, |b| b.days_covered);
        let needed = cx.th.baseline_days;
        let (within, said) = match baseline {
            Some(b) if b.days_covered >= needed => (
                p.restarts <= b.normal_max,
                format!("normal up to {}", b.normal_max),
            ),
            Some(_) | None => (false, format!("baseline: {days} of {needed} days")),
        };
        if !within {
            sink.findings.push(
                Draft::open(D::Restart, pod, freshness)
                    .reading(count("Restarts", u64::from(p.restarts)))
                    .reading(text("Baseline", &said))
                    .build(cx),
            );
        }
    }
    sink.ran(D::Restart, Vec::new());
}

fn oom(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    let (sightings, freshness) = match rows(&inputs.oom_sightings) {
        Ok(r) => r,
        Err(reason) => return sink.unsupported(D::OomKill, reason),
    };
    let mut by_container: BTreeMap<(&kubecortex_core::ObjectRef, &str), u64> = BTreeMap::new();
    for s in sightings {
        if since(cx.now, s.at) <= cx.th.oom_window {
            *by_container
                .entry((&s.pod, s.container.as_str()))
                .or_default() += 1;
        }
    }
    for ((pod, container), kills) in by_container {
        if usize::try_from(kills).is_ok_and(|k| k >= cx.th.oom_kills) {
            sink.findings.push(
                Draft::open(D::OomKill, pod.clone(), freshness)
                    .subject(container)
                    .reading(text("Container", container))
                    .reading(count("Kills seen", kills))
                    .reading(seconds("In the last", cx.th.oom_window))
                    .build(cx),
            );
        }
    }
    sink.ran(D::OomKill, Vec::new());
}

fn probes(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    let (events, freshness) = match rows(&inputs.events) {
        Ok(r) => r,
        Err(reason) => return sink.unsupported(D::ProbeFailing, &format!("events: {reason}")),
    };
    let mut totals: BTreeMap<(&str, &str), u64> = BTreeMap::new();
    let mut unchecked = Vec::new();
    for e in events
        .iter()
        .filter(|e| e.reason == "Unhealthy" && e.involved.0 == "Pod")
    {
        let (Some(first), Some(last)) = (e.first_seen, e.last_seen) else {
            unchecked.push(format!(
                "{}/{}: Unhealthy events carry no times",
                e.namespace, e.involved.1
            ));
            continue;
        };
        if since(cx.now, last) > cx.th.probe_window {
            continue;
        }
        if since(cx.now, first) > cx.th.probe_window {
            unchecked.push(format!(
                "{}/{}: Unhealthy events began before the window, so their rate in it is not known",
                e.namespace, e.involved.1
            ));
            continue;
        }
        *totals
            .entry((e.namespace.as_str(), e.involved.1.as_str()))
            .or_default() += u64::from(e.count);
    }
    for ((ns, name), total) in totals {
        if total >= u64::from(cx.th.probe_events) {
            sink.findings.push(
                Draft::open(
                    D::ProbeFailing,
                    object(cx.context, ResourceKind::Pod, Some(ns), name),
                    freshness,
                )
                .reading(count("Probe failures", total))
                .reading(seconds("In the last", cx.th.probe_window))
                .build(cx),
            );
        }
    }
    sink.ran(D::ProbeFailing, unchecked);
}
