//! Workload actions of Wave 40: trigger a `CronJob` now, suspend or resume it, and set the image
//! of containers in a workload's pod template. Like [`crate::ObjectOp`] they are not part of
//! [`crate::Action`] and not serialisable, so no proposal of an MCP client carries one (rule
//! A10). On a production context they end in a pull request draft or are not offered (rule A11).
//!
//! The Job a trigger creates is built here from the `CronJob` as it was read, the way
//! `kubectl create job --from=cronjob/<name>` builds it (see [`job_from_cronjob`]).

use crate::{ActionRisk, GatedPatchTarget, ResourceKind, known_kind};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::time::SystemTime;

/// The annotation `kubectl create job --from` sets on a Job made by hand from a `CronJob`.
pub const INSTANTIATE_ANNOTATION: &str = "cronjob.kubernetes.io/instantiate";

/// The longest a Job name may be: the Job controller copies it into the `job-name` label, whose
/// value is at most 63 characters.
pub const MAX_JOB_NAME: usize = 63;

/// One container's image change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageChange {
    /// The container's name in the pod template.
    pub container: String,
    /// The image it has now, as read.
    pub from: String,
    /// The image it should have.
    pub to: String,
}

/// What to do to a workload object. Closed (rule A3). Not serialisable (rule A10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WorkloadAction {
    /// Create a Job from the `CronJob`'s `spec.jobTemplate`, named `job_name`.
    TriggerCronJob {
        /// The Job's name, fixed before the dry run (see [`manual_job_name`]).
        job_name: String,
    },
    /// Set `spec.suspend` of a `CronJob` to true.
    SuspendCronJob,
    /// Set `spec.suspend` of a `CronJob` to false.
    ResumeCronJob,
    /// Change the image of containers in `spec.template.spec.containers`.
    SetImage {
        /// The containers to change, at least one.
        changes: Vec<ImageChange>,
    },
}

/// Why a Job name cannot be made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JobNameError {
    /// `<cronjob>-manual-HHMM` is longer than a Job name may be.
    #[error(
        "the Job name {name} would be {len} characters; a Job name is at most {MAX_JOB_NAME}, \
         so a CronJob with this long a name cannot be triggered from here"
    )]
    TooLong {
        /// The name that would have been used.
        name: String,
        /// Its length.
        len: usize,
    },
    /// The clock's time cannot be written as a date.
    #[error("the clock's time cannot be written as a time of day")]
    Clock,
}

/// The name of the Job a trigger creates: `<cronjob>-manual-HHMM`, with the time of day in UTC
/// from the injected clock (rule A7), so the name does not depend on the machine's time zone.
///
/// # Errors
///
/// [`JobNameError::TooLong`] when the name would pass [`MAX_JOB_NAME`]: it is never cut short.
pub fn manual_job_name(cronjob: &str, now: SystemTime) -> Result<String, JobNameError> {
    let at = jiff::Timestamp::try_from(now).map_err(|_| JobNameError::Clock)?;
    // Seconds into the UTC day (Unix time has no leap seconds).
    let of_day = at.as_second().rem_euclid(86_400);
    let (hour, minute) = (of_day / 3600, of_day % 3600 / 60);
    let name = format!("{cronjob}-manual-{hour:02}{minute:02}");
    if name.len() > MAX_JOB_NAME {
        return Err(JobNameError::TooLong {
            len: name.len(),
            name,
        });
    }
    Ok(name)
}

/// Why a Job cannot be built from a `CronJob`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum JobShapeError {
    /// A field the Job needs is missing from what was read.
    #[error("the CronJob as read has no {0}, so a Job cannot be made from it")]
    Missing(&'static str),
}

/// The Job `kubectl create job --from=cronjob/<name>` builds, as a manifest.
///
/// Derived from `createJobFromCronJob` in kubectl's `pkg/cmd/create/create_job.go` (read
/// 2026-12-12): the Job's namespace is the `CronJob`'s; its labels are `spec.jobTemplate`'s
/// labels; its annotations are the template's plus `cronjob.kubernetes.io/instantiate: manual`;
/// its `spec` is `spec.jobTemplate.spec` as it is; one owner reference names the `CronJob`
/// (`apiVersion batch/v1`, `kind CronJob`, its name and uid, `controller: true`, and no
/// `blockOwnerDeletion`, which would need the `cronjobs/finalizers` permission). One deliberate
/// difference: kubectl lets a template annotation of the same key replace the marker; here the
/// marker always reads `manual`, because that is what says the Job was made by hand.
///
/// # Errors
///
/// [`JobShapeError::Missing`] for a `CronJob` without a name, namespace, uid or job template.
pub fn job_from_cronjob(cronjob: &Value, job_name: &str) -> Result<Value, JobShapeError> {
    let text = |pointer: &'static str, what: &'static str| {
        cronjob
            .pointer(pointer)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or(JobShapeError::Missing(what))
    };
    let name = text("/metadata/name", "name")?;
    let namespace = text("/metadata/namespace", "namespace")?;
    let uid = text("/metadata/uid", "uid")?;
    let spec = cronjob
        .pointer("/spec/jobTemplate/spec")
        .filter(|s| s.is_object())
        .ok_or(JobShapeError::Missing("spec.jobTemplate.spec"))?;
    let template_meta = cronjob.pointer("/spec/jobTemplate/metadata");
    let mut annotations: Map<String, Value> = template_meta
        .and_then(|m| m.get("annotations"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    annotations.insert(INSTANTIATE_ANNOTATION.to_owned(), json!("manual"));
    let mut metadata = json!({
        "name": job_name,
        "namespace": namespace,
        "annotations": annotations,
        "ownerReferences": [{
            "apiVersion": "batch/v1",
            "kind": "CronJob",
            "name": name,
            "uid": uid,
            "controller": true,
        }],
    });
    if let (Some(labels), Some(map)) = (
        template_meta
            .and_then(|m| m.get("labels"))
            .filter(|l| l.is_object()),
        metadata.as_object_mut(),
    ) {
        map.insert("labels".to_owned(), labels.clone());
    }
    Ok(json!({
        "apiVersion": "batch/v1",
        "kind": "Job",
        "metadata": metadata,
        "spec": spec,
    }))
}

impl WorkloadAction {
    /// The word on the button and dialog.
    pub fn verb(&self) -> &'static str {
        match self {
            Self::TriggerCronJob { .. } => "Trigger now",
            Self::SuspendCronJob => "Suspend CronJob",
            Self::ResumeCronJob => "Resume CronJob",
            Self::SetImage { .. } => "Set image",
        }
    }

    /// What it can do to the cluster (rule A4): each is a write that another write undoes.
    pub fn risk(&self) -> ActionRisk {
        match self {
            Self::TriggerCronJob { .. }
            | Self::SuspendCronJob
            | Self::ResumeCronJob
            | Self::SetImage { .. } => ActionRisk::Write,
        }
    }

    /// Why this is not possible for `target`, or `None`. The engine checks it too, so a hidden
    /// button is never the only thing in the way.
    pub fn refusal(&self, target: &GatedPatchTarget) -> Option<String> {
        let kind = known_kind(target);
        match self {
            Self::TriggerCronJob { job_name } => {
                cronjob_only("Trigger now", target, kind).or_else(|| job_name_refusal(job_name))
            }
            Self::SuspendCronJob => cronjob_only("Suspend", target, kind),
            Self::ResumeCronJob => cronjob_only("Resume", target, kind),
            Self::SetImage { changes } => set_image_refusal(changes, target, kind),
        }
    }
}

fn cronjob_only(
    what: &str,
    target: &GatedPatchTarget,
    kind: Option<ResourceKind>,
) -> Option<String> {
    (kind != Some(ResourceKind::CronJob))
        .then(|| format!("{what} is for CronJobs, not {} objects", target.kind))
}

fn job_name_refusal(name: &str) -> Option<String> {
    let label = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    if name.is_empty() || name.len() > MAX_JOB_NAME {
        return Some(format!("a Job name is 1 to {MAX_JOB_NAME} characters"));
    }
    (!name.chars().all(label) || name.starts_with('-') || name.ends_with('-'))
        .then(|| format!("{name} is not a valid Job name (lower case letters, digits and -)"))
}

fn set_image_refusal(
    changes: &[ImageChange],
    target: &GatedPatchTarget,
    kind: Option<ResourceKind>,
) -> Option<String> {
    if !matches!(
        kind,
        Some(ResourceKind::Deployment | ResourceKind::StatefulSet | ResourceKind::DaemonSet)
    ) {
        return Some(format!(
            "Set image is for Deployments, StatefulSets and DaemonSets, not {} objects",
            target.kind
        ));
    }
    if changes.is_empty() {
        return Some("No image was changed".to_owned());
    }
    for (i, c) in changes.iter().enumerate() {
        if c.to.is_empty() || c.to.chars().any(char::is_whitespace) {
            return Some(format!(
                "The image of container {} must be written without spaces, and not empty",
                c.container
            ));
        }
        if c.to == c.from {
            return Some(format!(
                "The image of container {} is not changed",
                c.container
            ));
        }
        if changes.iter().take(i).any(|o| o.container == c.container) {
            return Some(format!("Container {} is listed twice", c.container));
        }
    }
    None
}

#[cfg(test)]
mod tests;
