//! Wave 30: the health KubeCortex AI finds from an object's own status, for the Tree when Argo CD
//! does not record a declared resource's health (Argo CD 3, `resourceHealthSource: appTree`) and
//! for the objects the declared resources own, which get no verdict from the controller (the
//! mock's red `w29found` chips, "Found by KubeCortex AI from the object's own status. Not the
//! controller's verdict.").
//!
//! Every rule reads the status fields the Kubernetes workload controllers write, as their API
//! reference documents them (apps/v1 `DeploymentStatus`, `StatefulSetStatus`,
//! `DaemonSetStatus`, `ReplicaSetStatus`; batch/v1 `JobStatus`, `CronJobStatus`; v1 `PodStatus`).
//! A kind without a rule, or a status the rule cannot read, is [`FoundHealth::Unknown`], never a
//! guess (rule A1).
//!
//! The read does not keep `metadata.generation`, so a spec change the controller has not observed
//! yet reads as the state before it; the counts and conditions are the controller's latest.

use super::json::{count, items, text, walk};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// What KubeCortex AI found from an object's status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FoundHealth {
    /// The status says the object does what its spec asks.
    Healthy,
    /// On its way: a rollout, a pending Pod, a running Job.
    Progressing,
    /// Failed or stuck: a rollout past its deadline, a failed Job, a crash-looping container.
    Degraded,
    /// No rule for the kind, or a status the rule cannot read.
    Unknown,
}

impl FoundHealth {
    /// The word on screen.
    pub fn word(self) -> &'static str {
        match self {
            Self::Healthy => "Healthy",
            Self::Progressing => "Progressing",
            Self::Degraded => "Degraded",
            Self::Unknown => "Unknown",
        }
    }
}

/// The health found and, when it is not plain, why (`CrashLoopBackOff, 7 restarts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    /// The health.
    pub health: FoundHealth,
    /// The status words behind it, when there are some worth saying.
    pub why: Option<String>,
}

impl Found {
    fn plain(health: FoundHealth) -> Self {
        Self { health, why: None }
    }

    fn because(health: FoundHealth, why: impl Into<String>) -> Self {
        Self {
            health,
            why: Some(why.into()),
        }
    }
}

/// The waiting reasons of a container that say it cannot run (kubelet's reasons for
/// `state.waiting.reason`).
const STUCK_WAITING: [&str; 6] = [
    "CrashLoopBackOff",
    "ImagePullBackOff",
    "ErrImagePull",
    "CreateContainerConfigError",
    "CreateContainerError",
    "InvalidImageName",
];

/// The health of an object of `kind` from its top-level `fields` (`spec`, `status`).
pub fn found_health(kind: &str, fields: &BTreeMap<String, Value>) -> Found {
    let spec = fields.get("spec");
    let Some(status) = fields.get("status") else {
        return Found::plain(FoundHealth::Unknown);
    };
    match kind {
        "Deployment" => deployment(spec, status),
        "StatefulSet" => stateful_set(spec, status),
        "DaemonSet" => daemon_set(status),
        "ReplicaSet" => replica_set(spec, status),
        "Job" => job(status),
        "Pod" => pod(status),
        // No rule. A CronJob's last run is the newest Job it owns ([`newest_job`]); its own
        // status says only when it last scheduled and succeeded, which is not enough to say
        // failed.
        _ => Found::plain(FoundHealth::Unknown),
    }
}

/// `spec.replicas`, which defaults to 1 when absent (apps/v1).
fn desired(spec: Option<&Value>) -> Option<u32> {
    match spec.and_then(|s| walk(s, &["replicas"])) {
        None => Some(1),
        Some(_) => spec.and_then(|s| count(s, &["replicas"])),
    }
}

/// A status count that the controller omits when it is zero.
fn zero_absent(status: &Value, name: &str) -> Option<u32> {
    match walk(status, &[name]) {
        None => Some(0),
        Some(_) => count(status, &[name]),
    }
}

/// The condition of `type` in `status.conditions`, as (status, reason).
fn condition<'a>(status: &'a Value, kind: &str) -> Option<(&'a str, Option<&'a str>)> {
    items(status, &["conditions"])
        .iter()
        .find(|c| text(c, &["type"]) == Some(kind))
        .and_then(|c| Some((text(c, &["status"])?, text(c, &["reason"]))))
}

/// A Deployment: past its progress deadline is Degraded (condition `Progressing` False, reason
/// `ProgressDeadlineExceeded`); fewer updated, more total or fewer available replicas than wanted
/// is a rollout in progress (the checks of `kubectl rollout status`); else Healthy.
fn deployment(spec: Option<&Value>, status: &Value) -> Found {
    if let Some(("False", Some("ProgressDeadlineExceeded"))) = condition(status, "Progressing") {
        return Found::because(FoundHealth::Degraded, "ProgressDeadlineExceeded");
    }
    let (Some(want), Some(total), Some(updated), Some(available)) = (
        desired(spec),
        zero_absent(status, "replicas"),
        zero_absent(status, "updatedReplicas"),
        zero_absent(status, "availableReplicas"),
    ) else {
        return Found::plain(FoundHealth::Unknown);
    };
    if updated < want {
        return Found::because(
            FoundHealth::Progressing,
            format!("{updated} of {want} replicas updated"),
        );
    }
    if total > updated {
        return Found::because(
            FoundHealth::Progressing,
            format!(
                "{} old replicas pending termination",
                total.saturating_sub(updated)
            ),
        );
    }
    if available < updated {
        return Found::because(
            FoundHealth::Progressing,
            format!("{available} of {updated} updated replicas available"),
        );
    }
    Found::plain(FoundHealth::Healthy)
}

/// A `StatefulSet`: every wanted replica ready and updated, and the current revision the update
/// revision, is Healthy; else a rollout in progress.
fn stateful_set(spec: Option<&Value>, status: &Value) -> Found {
    let (Some(want), Some(ready), Some(updated)) = (
        desired(spec),
        zero_absent(status, "readyReplicas"),
        zero_absent(status, "updatedReplicas"),
    ) else {
        return Found::plain(FoundHealth::Unknown);
    };
    if ready < want {
        return Found::because(
            FoundHealth::Progressing,
            format!("{ready} of {want} replicas ready"),
        );
    }
    let same_revision = text(status, &["currentRevision"]) == text(status, &["updateRevision"]);
    if updated < want || !same_revision {
        return Found::because(
            FoundHealth::Progressing,
            format!("{updated} of {want} replicas updated"),
        );
    }
    Found::plain(FoundHealth::Healthy)
}

/// A `DaemonSet`: every node that should run it runs the updated Pod and it is available.
fn daemon_set(status: &Value) -> Found {
    let (Some(want), Some(updated), Some(available)) = (
        zero_absent(status, "desiredNumberScheduled"),
        zero_absent(status, "updatedNumberScheduled"),
        zero_absent(status, "numberAvailable"),
    ) else {
        return Found::plain(FoundHealth::Unknown);
    };
    if updated < want {
        return Found::because(
            FoundHealth::Progressing,
            format!("{updated} of {want} nodes updated"),
        );
    }
    if available < want {
        return Found::because(
            FoundHealth::Progressing,
            format!("{available} of {want} nodes available"),
        );
    }
    Found::plain(FoundHealth::Healthy)
}

/// A `ReplicaSet`: as many ready replicas as wanted.
fn replica_set(spec: Option<&Value>, status: &Value) -> Found {
    let (Some(want), Some(ready)) = (desired(spec), zero_absent(status, "readyReplicas")) else {
        return Found::plain(FoundHealth::Unknown);
    };
    if ready < want {
        return Found::because(
            FoundHealth::Progressing,
            format!("{ready} of {want} pods ready"),
        );
    }
    Found::plain(FoundHealth::Healthy)
}

/// A Job: condition `Complete` True is Healthy, `Failed` True is Degraded (with its reason, such
/// as `BackoffLimitExceeded`); else it is still running.
fn job(status: &Value) -> Found {
    if let Some(("True", _)) = condition(status, "Complete") {
        return Found::plain(FoundHealth::Healthy);
    }
    if let Some(("True", reason)) = condition(status, "Failed") {
        return Found::because(
            FoundHealth::Degraded,
            format!("Failed: {}", reason.unwrap_or("no reason given")),
        );
    }
    Found::plain(FoundHealth::Progressing)
}

/// The newest of a `CronJob`'s Jobs, by name: the `CronJob` controller names each Job
/// `<cronjob>-<scheduled time in minutes since the epoch>`, so the largest number is the last
/// run. A name without that number is not compared.
pub fn newest_job<'a>(cron: &str, jobs: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
    let prefix = format!("{cron}-");
    jobs.into_iter()
        .filter_map(|name| {
            let minutes: u64 = name.strip_prefix(&prefix)?.parse().ok()?;
            Some((minutes, name))
        })
        .max_by_key(|(minutes, _)| *minutes)
        .map(|(_, name)| name)
}

/// A Pod: a container waiting for a reason that stops it running (`CrashLoopBackOff`,
/// `ImagePullBackOff`, ...) is Degraded with its restarts; phase `Failed` is Degraded,
/// `Pending` Progressing, `Succeeded` Healthy; `Running` is Healthy when every container is
/// ready, else Progressing.
fn pod(status: &Value) -> Found {
    let containers = items(status, &["containerStatuses"]);
    for c in containers {
        if let Some(reason) = text(c, &["state", "waiting", "reason"])
            && STUCK_WAITING.contains(&reason)
        {
            let restarts = count(c, &["restartCount"]).unwrap_or(0);
            let why = match restarts {
                0 => reason.to_owned(),
                1 => format!("{reason}, 1 restart"),
                n => format!("{reason}, {n} restarts"),
            };
            return Found::because(FoundHealth::Degraded, why);
        }
    }
    match text(status, &["phase"]) {
        Some("Failed") => Found::because(
            FoundHealth::Degraded,
            text(status, &["reason"]).map_or_else(|| "Phase Failed".to_owned(), str::to_owned),
        ),
        Some("Pending") => Found::because(FoundHealth::Progressing, "Pending"),
        Some("Succeeded") => Found::plain(FoundHealth::Healthy),
        Some("Running") => {
            let ready = containers
                .iter()
                .filter(|c| c.get("ready").and_then(Value::as_bool) == Some(true))
                .count();
            if !containers.is_empty() && ready == containers.len() {
                Found::plain(FoundHealth::Healthy)
            } else {
                Found::because(
                    FoundHealth::Progressing,
                    format!("{ready} of {} containers ready", containers.len()),
                )
            }
        }
        Some(_) | None => Found::plain(FoundHealth::Unknown),
    }
}
