//! What the user starts on one object or pod (Wave 24): delete it, scale or restart a workload,
//! add a debug container to a pod, copy files. Every change is an [`OpPlan`], prepared with the
//! server's dry run where one exists and confirmed through the one gate (rules A4, A5, A11).
//!
//! None of it can be proposed: `McpChange` and the assistant's proposals have no form for it
//! (rule A10).

pub(crate) mod copy;
mod debug;
mod plan;

pub use copy::{
    Clash, ClashAnswer, CopyEnd, CopyRequest, CopyView, Skipped, Transfer, UploadRequest,
    size_words,
};
pub use debug::{DEFAULT_DEBUG_IMAGE, DebugRequest, DebugStart};
pub(crate) use debug::{check_request as check_debug, next_name as next_debug_name};
pub use plan::OpPlan;
pub(crate) use plan::{Parts, Work};

use kubecortex_core::{DryRun, ObjectFacts};
use std::any::Any;
use tokio::io::{AsyncRead, AsyncWrite};

/// What reading an object before a change to it found, with the dry run made at that version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpPreview {
    /// The version the dry run saw; the real call is bound to it (rule A5).
    pub resource_version: String,
    /// What the confirmation's words are worked out from.
    pub facts: ObjectFacts,
    /// What the server said.
    pub dry_run: DryRun,
}

/// One container of a pod, as the copy and debug dialogs offer it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodContainer {
    /// Its name.
    pub name: String,
    /// Whether it runs now.
    pub running: bool,
}

/// A pod as a copy or a debug container needs it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PodNow {
    /// `metadata.uid`: a pod recreated under the same name is another pod.
    pub uid: String,
    /// `metadata.resourceVersion`.
    pub resource_version: String,
    /// Its containers, in the pod's order; sidecars (restartable init containers) after them.
    pub containers: Vec<PodContainer>,
    /// The names of the debug containers it already has. A name is never reused.
    pub debug_containers: Vec<String>,
}

/// How a command in a container ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExecEnd {
    /// It ran and exited with this code.
    Exited(i32),
    /// The runtime could not start it; its own words.
    NotStarted(String),
    /// No status arrived: the connection dropped.
    Lost,
}

/// A command running in a container without a terminal, with its streams apart. Dropping it
/// closes the connection (rule D4).
pub struct ExecPipe {
    /// The command's output.
    pub stdout: Box<dyn AsyncRead + Send + Unpin>,
    /// The command's error output.
    pub stderr: Box<dyn AsyncRead + Send + Unpin>,
    /// The command's input, when it was asked for.
    pub stdin: Option<Box<dyn AsyncWrite + Send + Unpin>>,
    /// Resolves when the command ended.
    pub end: crate::BoxFuture<ExecEnd>,
    /// Keeps the connection open.
    pub guard: Box<dyn Any + Send>,
}

/// The trait methods, with defaults that answer "not wired yet" (rule A1), kept here so the
/// shared `backend.rs` gains one line.
macro_rules! op_trait_methods {
    () => {
        /// Wave 24: reads `target` and asks the server for a dry run of `op` at the version read.
        /// A server that refuses is `Ok` with `DryRun::Rejected`; not reaching it is the `Err`.
        fn prepare_object_op(
            &self,
            _op: kubecortex_core::ObjectOp,
            target: &kubecortex_core::GatedPatchTarget,
        ) -> BoxFuture<Result<crate::ops::OpPreview, kubecortex_core::QueryError>> {
            let error = crate::ops::not_wired_error(crate::merge_patch::target_of_patch(target));
            Box::pin(async move { Err(error) })
        }

        /// Wave 24: sends `op` for real, bound to `resource_version`. Only `Api::confirm_op`
        /// calls it, after its gate passed.
        fn execute_object_op(
            &self,
            _op: kubecortex_core::ObjectOp,
            _target: &kubecortex_core::GatedPatchTarget,
            _resource_version: &str,
        ) -> BoxFuture<kubecortex_core::ActionOutcome> {
            Box::pin(async {
                kubecortex_core::ActionOutcome::Cancelled {
                    reason: "not wired yet".to_owned(),
                }
            })
        }

        /// Wave 24: the pods a `Deployment`, `StatefulSet`, `DaemonSet` or `Job` controls, with
        /// their containers, for its merged log stream.
        fn workload_log_pods(
            &self,
            workload: &kubecortex_core::ObjectRef,
        ) -> BoxFuture<Result<Vec<crate::workload_logs::LogPod>, kubecortex_core::QueryError>> {
            let error = crate::ops::not_wired_error(crate::actions::target_of(workload));
            Box::pin(async move { Err(error) })
        }

        /// Wave 24: what the pods of one namespace (or of all) use now, from `metrics.k8s.io`.
        fn pods_usage(
            &self,
            _context: &ContextId,
            _scope: kubecortex_core::ReadScope,
        ) -> BoxFuture<QueryResult<Vec<kubecortex_core::PodUsage>>> {
            not_wired()
        }

        /// Wave 24: reads a pod's identity and containers.
        fn pod_now(
            &self,
            pod: &kubecortex_core::ObjectRef,
        ) -> BoxFuture<Result<crate::ops::PodNow, kubecortex_core::QueryError>> {
            let error = crate::ops::not_wired_error(crate::actions::target_of(pod));
            Box::pin(async move { Err(error) })
        }

        /// Wave 24: starts `argv` (never a shell line) in a container, without a terminal.
        fn exec_pipe(
            &self,
            pod: &kubecortex_core::ObjectRef,
            _container: &str,
            _argv: Vec<String>,
            _stdin: bool,
        ) -> BoxFuture<Result<crate::ops::ExecPipe, kubecortex_core::QueryError>> {
            let error = crate::ops::not_wired_error(crate::actions::target_of(pod));
            Box::pin(async move { Err(error) })
        }

        /// Wave 24: adds the debug container `name` to a pod, bound to `resource_version`; with
        /// `dry_run` the server only says whether it would.
        fn add_debug_container(
            &self,
            request: &crate::ops::DebugRequest,
            _name: &str,
            _resource_version: &str,
            _dry_run: bool,
        ) -> BoxFuture<kubecortex_core::ActionOutcome> {
            let error = crate::ops::not_wired_error(crate::actions::target_of(&request.pod));
            Box::pin(async move { kubecortex_core::ActionOutcome::Failed(error) })
        }

        /// Wave 24: waits until a debug container runs, or can be told not to.
        fn debug_started(
            &self,
            pod: &kubecortex_core::ObjectRef,
            _container: &str,
        ) -> BoxFuture<crate::ops::DebugStart> {
            let error = crate::ops::not_wired_error(crate::actions::target_of(pod));
            Box::pin(async move { crate::ops::DebugStart::Failed(error.message) })
        }
    };
}
pub(crate) use op_trait_methods;

/// The error of a backend that does not serve these methods.
pub(crate) fn not_wired_error(target: kubecortex_core::Target) -> kubecortex_core::QueryError {
    kubecortex_core::QueryError {
        kind: kubecortex_core::QueryErrorKind::Other,
        target,
        message: "not wired yet".to_owned(),
    }
}
