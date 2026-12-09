//! HelmReleaseStuck, CertificateExpiry, EventSpike, RiskyConfig, VersionSupport, PvcNearFull.

#![allow(
    clippy::doc_markdown,
    reason = "docs and provenance text quote detector and type names"
)]

use super::skew::parse_minor;
use super::{Cx, Draft, Sink, count, namespace_anchor, rows, seconds, since, text, time};
use crate::sre::inputs::Inputs;
use kubecortex_core::ReleaseStatus;
use kubecortex_core::sre::{DetectorKind as D, Severity};
use std::time::Duration;

pub(super) fn detect(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    helm(cx, inputs, sink);
    certificates(cx, inputs, sink);
    spike(cx, inputs, sink);
    risky(cx, inputs, sink);
    version(cx, inputs, sink);
    sink.unsupported(
        D::PvcNearFull,
        "no kubelet volume statistics are read (interface request IR-4 was declined)",
    );
}

fn helm(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    let (releases, freshness) = match rows(&inputs.releases) {
        Ok(r) => r,
        Err(reason) => return sink.unsupported(D::HelmReleaseStuck, reason),
    };
    let mut unchecked = Vec::new();
    for r in releases {
        let pending = match &r.status {
            ReleaseStatus::Failed => false,
            ReleaseStatus::PendingInstall
            | ReleaseStatus::PendingUpgrade
            | ReleaseStatus::PendingRollback => true,
            ReleaseStatus::Unknown
            | ReleaseStatus::Deployed
            | ReleaseStatus::Uninstalled
            | ReleaseStatus::Superseded
            | ReleaseStatus::Uninstalling
            | ReleaseStatus::Other(_) => continue,
        };
        let mut draft = Draft::open(
            D::HelmReleaseStuck,
            namespace_anchor(cx.context, &r.namespace),
            freshness,
        )
        .subject(&r.name)
        .reading(text("Release", &r.name))
        .reading(text("Status", r.status.label()))
        .reading(count("Revision", u64::try_from(r.revision).unwrap_or(0)));
        if pending {
            let Some(updated) = r.updated else {
                unchecked.push(format!(
                    "{}/{}: no time recorded for how long it is pending",
                    r.namespace, r.name
                ));
                continue;
            };
            draft = draft.began(Some(updated));
            let opens = updated + cx.th.helm_pending;
            if cx.now < opens {
                draft = draft.waiting_until(opens);
            }
        } else {
            draft = draft.began(r.updated);
        }
        sink.findings.push(draft.build(cx));
    }
    sink.ran(D::HelmReleaseStuck, unchecked);
}

fn certificates(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    let (certs, freshness) = match rows(&inputs.certificates) {
        Ok(r) => r,
        Err(reason) => return sink.unsupported(D::CertificateExpiry, reason),
    };
    for c in certs {
        let Some(not_after) = c.not_after else {
            continue;
        };
        let left_secs: i64 = match not_after.duration_since(cx.now) {
            Ok(d) => i64::try_from(d.as_secs()).unwrap_or(i64::MAX),
            Err(e) => -i64::try_from(e.duration().as_secs()).unwrap_or(i64::MAX),
        };
        let window = i64::try_from(cx.th.certificate_window.as_secs()).unwrap_or(i64::MAX);
        if left_secs > window {
            continue;
        }
        let high = i64::try_from(cx.th.certificate_high.as_secs()).unwrap_or(i64::MAX);
        let severity = if left_secs <= high {
            Severity::High
        } else {
            Severity::Medium
        };
        sink.findings.push(
            Draft::open(D::CertificateExpiry, c.certificate.clone(), freshness)
                .severity(severity)
                .reading(time("Not after", not_after))
                .reading(super::Reading {
                    what: "Days left".to_owned(),
                    value: kubecortex_core::sre::ReadingValue::Int(left_secs.div_euclid(86_400)),
                    unit: kubecortex_core::sre::ReadingUnit::Days,
                })
                .build(cx),
        );
    }
    sink.ran(D::CertificateExpiry, Vec::new());
}

fn spike(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    let (rates, freshness) = match rows(&inputs.event_rates) {
        Ok(r) => r,
        Err(reason) => return sink.unsupported(D::EventSpike, reason),
    };
    let mut unchecked = Vec::new();
    for r in rates {
        let Some(bound) = r.upper_bound_per_hour else {
            unchecked.push(format!("{}: no baseline yet", r.anchor.name));
            continue;
        };
        let limit = u64::from(bound) * u64::from(cx.th.spike_factor);
        if u64::from(r.warnings_last_hour) > limit && r.warnings_last_hour >= cx.th.spike_floor {
            sink.findings.push(
                Draft::open(D::EventSpike, r.anchor.clone(), freshness)
                    .reading(count(
                        "Warnings in the last hour",
                        u64::from(r.warnings_last_hour),
                    ))
                    .reading(count("Baseline upper bound per hour", u64::from(bound)))
                    .build(cx),
            );
        }
    }
    sink.ran(D::EventSpike, unchecked);
}

fn risky(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    let (configs, freshness) = match rows(&inputs.workload_config) {
        Ok(r) => r,
        Err(reason) => return sink.unsupported(D::RiskyConfig, reason),
    };
    for c in configs {
        let mut draft = Draft::open(D::RiskyConfig, c.workload.clone(), freshness);
        let mut any = false;
        if c.replicas == 1 {
            draft = draft.reading(text("Replicas", "one"));
            any = true;
        }
        if c.has_pdb == Some(false) {
            draft = draft.reading(text("Disruption budget", "none"));
            any = true;
        }
        if !c.containers_without_limit.is_empty() {
            draft = draft.reading(text(
                "Without a limit",
                &c.containers_without_limit.join(", "),
            ));
            any = true;
        }
        if any {
            sink.findings.push(draft.build(cx));
        }
    }
    sink.ran(D::RiskyConfig, Vec::new());
}

fn version(cx: &Cx<'_>, inputs: &Inputs, sink: &mut Sink) {
    let entries = match rows(&inputs.support_table) {
        Ok(([], _)) => return sink.unsupported(D::VersionSupport, "no support table is shipped"),
        Ok((e, f)) => (e, f),
        Err(reason) => {
            return sink.unsupported(D::VersionSupport, &format!("support table: {reason}"));
        }
    };
    let server = match rows(&inputs.server_version) {
        Ok(([v, ..], _)) => v,
        Ok(([], _)) => {
            return sink.unsupported(D::VersionSupport, "the API server's version was not given");
        }
        Err(reason) => {
            return sink.unsupported(D::VersionSupport, &format!("server version: {reason}"));
        }
    };
    let Some((major, minor)) = parse_minor(server) else {
        return sink.unsupported(
            D::VersionSupport,
            "the API server's version could not be read",
        );
    };
    let (table, freshness) = entries;
    let Some(entry) = table.iter().find(|e| e.major == major && e.minor == minor) else {
        return sink.ran(
            D::VersionSupport,
            vec![format!(
                "{major}.{minor}: the table has no entry, so its support is unknown"
            )],
        );
    };
    let left = entry
        .end_of_support
        .duration_since(cx.now)
        .unwrap_or(Duration::ZERO);
    if left <= cx.th.version_window {
        let _ = since(cx.now, cx.now);
        sink.findings.push(
            Draft::open(
                D::VersionSupport,
                namespace_anchor(cx.context, "kube-system"),
                freshness,
            )
            .subject("control-plane")
            .reading(text("Version", server))
            .reading(time("End of support", entry.end_of_support))
            .reading(seconds("Left", left))
            .build(cx),
        );
    }
    sink.ran(D::VersionSupport, Vec::new());
}
