//! `helm rollback` and `helm uninstall`: the dry run, then the run (rules A4, A5, D7, D8).
//!
//! Helm's stderr reaches the screen once, in the error's message, cut to 2 KiB. It is never put
//! in a tracing field or a log line. Helm's stdout is never read.

use super::args::{build, dry_run_summary, validate};
use super::info::Tool;
use super::runner::{Finished, Invocation, start};
use crate::helm::release_error;
use kubecortex_core::{HelmOp, QueryError, QueryErrorKind, ReleaseRef};
use std::path::Path;
use std::time::Duration;

/// A dry run changes nothing and may be abandoned: it is cut off after this long.
pub(super) const DRY_RUN_LIMIT: Duration = Duration::from_secs(120);

/// A real run is waited for this long (KubeCortex's own limit). When it is up Helm is left running.
pub(super) const RUN_LIMIT: Duration = Duration::from_secs(600);

fn failure(release: &ReleaseRef, code: Option<i32>, stderr: &str) -> QueryError {
    let head = match code {
        Some(code) => format!("helm exited with code {code}"),
        None => "helm was ended by a signal".to_owned(),
    };
    let message = if stderr.is_empty() {
        head
    } else {
        format!("{head}: {stderr}")
    };
    release_error(release, QueryErrorKind::Other, message)
}

async fn go(
    tool: &Tool,
    release: &ReleaseRef,
    op: HelmOp,
    kubeconfig: &Path,
    dry_run: bool,
) -> Result<(), QueryError> {
    validate(release, op).map_err(|why| release_error(release, QueryErrorKind::Other, why))?;
    let args = build(release, op, tool.major, dry_run);
    let running = start(&Invocation {
        program: &tool.path,
        args: &args,
        kubeconfig: Some(kubeconfig),
        detached: !dry_run,
    })
    .map_err(|_| {
        let _ = std::fs::remove_file(kubeconfig);
        release_error(
            release,
            QueryErrorKind::Other,
            "helm could not be started (is it still on PATH and executable?)",
        )
    })?;
    let limit = if dry_run { DRY_RUN_LIMIT } else { RUN_LIMIT };
    match running.finish(limit).await {
        Finished::Exited { code: Some(0), .. } => Ok(()),
        Finished::Exited { code, stderr } => Err(failure(release, code, &stderr)),
        Finished::StillRunning if dry_run => Err(release_error(
            release,
            QueryErrorKind::ConnectionFailed,
            "the dry run did not finish in 2 minutes and was stopped (it changes nothing)",
        )),
        Finished::StillRunning => Err(release_error(
            release,
            QueryErrorKind::Other,
            "helm was still running after 10 minutes. It was not stopped, because stopping it \
             could leave the release pending. Look at the release again.",
        )),
        Finished::Lost => Err(release_error(
            release,
            QueryErrorKind::Other,
            "KubeCortex AI lost track of the helm process, so it cannot say how it ended. Look at the \
             release again.",
        )),
    }
}

/// Runs the dry run. `Ok` is the accepted summary.
pub(super) async fn dry_run(
    tool: &Tool,
    release: &ReleaseRef,
    op: HelmOp,
    kubeconfig: &Path,
) -> Result<String, QueryError> {
    go(tool, release, op, kubeconfig, true).await?;
    Ok(dry_run_summary(release, op, tool.major))
}

/// Runs the real operation. The result says only that Helm exited 0; the caller reads the
/// release again to see what happened.
pub(super) async fn run(
    tool: &Tool,
    release: &ReleaseRef,
    op: HelmOp,
    kubeconfig: &Path,
) -> Result<String, QueryError> {
    go(tool, release, op, kubeconfig, false).await?;
    Ok("helm exited normally".to_owned())
}
