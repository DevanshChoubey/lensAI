//! Rows for the workload lists: `StatefulSets`, `DaemonSets`, Jobs and `CronJobs`. Columns are the
//! mock's `KINDS` (`design/mock/index.html`), in `KindList::columns` order.

use super::common::{
    Meta, age_cell, count_cell, name_cell, namespace_cell, non_negative, progress_cell,
    status_cell, text, text_or_none, time_of, unknown,
};
use kubecortex_core::{Cell, Tone};
use kubecortex_kube::k8s_openapi::api::apps::v1::{DaemonSet, StatefulSet};
use kubecortex_kube::k8s_openapi::api::batch::v1::{CronJob, Job, JobCondition};
use std::time::SystemTime;

const NOT_REPORTED: &str = "the controller has not reported status yet";

/// `StatefulSets`: Name, Namespace, Ready, Service, Age.
pub(super) fn stateful_set_cells(sts: &StatefulSet, m: &Meta) -> Result<Vec<Cell>, String> {
    let spec = sts.spec.as_ref().ok_or("it has no spec")?;
    // `spec.replicas` "Defaults to 1" (StatefulSet v1 reference), so absent means 1.
    let want = non_negative(spec.replicas, 1, "spec.replicas")?;
    let ready = match sts.status.as_ref() {
        None => unknown(NOT_REPORTED),
        Some(status) => count_cell(
            non_negative(status.ready_replicas, 0, "readyReplicas")?,
            want,
        ),
    };
    Ok(vec![
        name_cell(m),
        namespace_cell(m),
        ready,
        text_or_none(spec.service_name.as_deref()),
        age_cell(m),
    ])
}

/// `DaemonSets`: Name, Namespace, Desired, Ready, Node selector, Age.
pub(super) fn daemon_set_cells(ds: &DaemonSet, m: &Meta) -> Result<Vec<Cell>, String> {
    let spec = ds.spec.as_ref().ok_or("it has no spec")?;
    let (desired, ready) = match ds.status.as_ref() {
        None => (unknown(NOT_REPORTED), unknown(NOT_REPORTED)),
        Some(status) => {
            let desired = non_negative(
                Some(status.desired_number_scheduled),
                0,
                "desiredNumberScheduled",
            )?;
            let ready = non_negative(Some(status.number_ready), 0, "numberReady")?;
            (Cell::Number(u64::from(desired)), count_cell(ready, desired))
        }
    };
    let selector = spec
        .template
        .spec
        .as_ref()
        .and_then(|pod| pod.node_selector.as_ref())
        .filter(|labels| !labels.is_empty())
        .map(|labels| {
            labels
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(", ")
        });
    Ok(vec![
        name_cell(m),
        namespace_cell(m),
        desired,
        ready,
        text(selector.unwrap_or_else(|| "all nodes".to_owned())),
        age_cell(m),
    ])
}

/// How a job stands, from its conditions and counts.
pub(super) struct JobState {
    pub(super) label: &'static str,
    pub(super) tone: Tone,
}

fn condition_true(job: &Job, kind: &str) -> bool {
    job.status
        .as_ref()
        .and_then(|s| s.conditions.as_ref())
        .is_some_and(|list| list.iter().any(|c| c.type_ == kind && c.status == "True"))
}

/// The job's state: Complete, Failed, Suspended, Running or Pending. The conditions decide; a
/// job with none of them is Running when pods are active and Pending otherwise.
pub(super) fn job_state(job: &Job) -> JobState {
    let active = job.status.as_ref().and_then(|s| s.active).unwrap_or(0);
    let suspended = job.spec.as_ref().and_then(|s| s.suspend).unwrap_or(false);
    let (label, tone) = if condition_true(job, "Complete") {
        ("Complete", Tone::Ok)
    } else if condition_true(job, "Failed") {
        ("Failed", Tone::Bad)
    } else if suspended || condition_true(job, "Suspended") {
        ("Suspended", Tone::Idle)
    } else if active > 0 {
        ("Running", Tone::Ok)
    } else {
        ("Pending", Tone::Warn)
    };
    JobState { label, tone }
}

fn terminal_time(conditions: &[JobCondition]) -> Result<Option<SystemTime>, String> {
    for c in conditions {
        if (c.type_ == "Complete" || c.type_ == "Failed") && c.status == "True" {
            return time_of(c.last_transition_time.as_ref(), "condition transition time");
        }
    }
    Ok(None)
}

/// How long the job ran: from `status.startTime` to `completionTime`, or to the time the job
/// failed (a failed job has no completion time). `None` while it is running or not started.
fn job_duration(job: &Job) -> Result<Cell, String> {
    let Some(status) = job.status.as_ref() else {
        return Ok(Cell::None);
    };
    let start = time_of(status.start_time.as_ref(), "startTime")?;
    let conditions = status.conditions.as_deref().unwrap_or_default();
    let end = match time_of(status.completion_time.as_ref(), "completionTime")? {
        Some(done) => Some(done),
        None => terminal_time(conditions)?,
    };
    let (Some(start), Some(end)) = (start, end) else {
        return Ok(Cell::None);
    };
    Ok(end.duration_since(start).map_or_else(
        |_| unknown("the job ended before it started"),
        Cell::Duration,
    ))
}

/// Jobs: Name, Namespace, Completions, Duration, Status, Age.
pub(super) fn job_cells(job: &Job, m: &Meta) -> Result<Vec<Cell>, String> {
    let spec = job.spec.as_ref().ok_or("it has no spec")?;
    let state = job_state(job);
    let failed = state.tone == Tone::Bad;
    let completions = match (job.status.as_ref(), spec.completions) {
        (None, _) => unknown(NOT_REPORTED),
        (Some(status), Some(want)) => {
            let want = non_negative(Some(want), 0, "spec.completions")?;
            progress_cell(
                non_negative(status.succeeded, 0, "succeeded")?,
                want,
                failed,
            )
        }
        // A work-queue job has no fixed number of completions: only the count so far is true.
        (Some(status), None) => text(format!(
            "{} succeeded",
            non_negative(status.succeeded, 0, "succeeded")?
        )),
    };
    Ok(vec![
        name_cell(m),
        namespace_cell(m),
        completions,
        job_duration(job)?,
        status_cell(state.tone, state.label),
        age_cell(m),
    ])
}

/// `CronJobs`: Name, Namespace, Schedule, Suspended, Last run, Next run.
///
/// Next run needs the schedule evaluated in the job's time zone; no cron evaluator is built, so
/// it is `Unknown` rather than a guess (rule A1). A suspended job has no next run.
pub(super) fn cron_job_cells(cron: &CronJob, m: &Meta) -> Result<Vec<Cell>, String> {
    let spec = cron.spec.as_ref().ok_or("it has no spec")?;
    let suspended = spec.suspend.unwrap_or(false);
    let last_run = match cron.status.as_ref() {
        None => Cell::None,
        Some(status) => time_of(status.last_schedule_time.as_ref(), "lastScheduleTime")?
            .map_or(Cell::None, Cell::Time),
    };
    let next_run = if suspended {
        text("suspended")
    } else {
        unknown("the next run is not computed from the cron schedule")
    };
    Ok(vec![
        name_cell(m),
        namespace_cell(m),
        text(spec.schedule.clone()),
        text(if suspended { "Yes" } else { "No" }),
        last_run,
        next_run,
    ])
}
