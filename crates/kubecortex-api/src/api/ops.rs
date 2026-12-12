//! `Api::prepare_object_op`, `Api::prepare_debug`, `Api::prepare_upload` and the one
//! `Api::confirm_op` (Wave 24), sharing the confirmation gate of every other change (rules A4,
//! A5, A11). `Api::copy_from` only reads, so it has no confirmation.

use super::{Api, Ticket};
use crate::actions::{Confirmation, target_of};
use crate::merge_patch::target_of_patch;
use crate::ops::copy::{self, Upload, amount, scan};
use crate::ops::{
    CopyRequest, DebugRequest, DebugStart, OpPlan, Parts, PodNow, Transfer, UploadRequest, Work,
    check_debug, next_debug_name,
};
use crate::production::ChangeKind;
use crate::terminal::{ExecFailure, classify};
use kubecortex_core::{
    ActionOutcome, ActionRisk, DryRun, GatedPatchTarget, ObjectOp, ObjectRef, OpWords, QueryError,
    QueryErrorKind, QueryResult, ResourceKind, Target, known_kind, op_words,
};
use std::sync::Arc;

fn other(target: Target, message: impl Into<String>) -> QueryError {
    QueryError {
        kind: QueryErrorKind::Other,
        target,
        message: message.into(),
    }
}

impl Api {
    /// Reads `target`, asks the server for a dry run of `op` and returns a plan to show. Changes
    /// nothing. An operation that is not offered for the kind is refused before any call.
    pub fn prepare_object_op(
        &self,
        op: ObjectOp,
        target: GatedPatchTarget,
    ) -> Ticket<Result<OpPlan, QueryError>> {
        let span = tracing::info_span!(
            "prepare_object_op", op = ?op, context = %target.context, kind = %target.kind,
            namespace = ?target.namespace, name = %target.name
        );
        let kind = match op {
            ObjectOp::Delete => ChangeKind::ObjectDelete,
            ObjectOp::Scale { .. } => ChangeKind::ScaleStatefulSet,
            ObjectOp::Restart => ChangeKind::Restart,
        };
        let shown = target_of_patch(&target);
        let refused = self
            .a11_refusal(&target.context, shown.clone(), kind)
            .or_else(|| op.refusal(&target).map(|why| other(shown.clone(), why)));
        if let Some(error) = refused {
            return self.spawn_ticket(span, async move { Err(error) });
        }
        let epoch = self.gate.epoch(&target.context);
        let protected = self.gate.is_protected(&target.context);
        let read = self.backend.prepare_object_op(op, &target);
        self.spawn_ticket(span, async move {
            let preview = read.await?;
            if preview.resource_version.is_empty() {
                return Err(other(
                    shown,
                    "the server returned the object without a resource version, so the change \
                     cannot be bound to it",
                ));
            }
            let namespace = known_kind(&target) == Some(ResourceKind::Namespace);
            Ok(OpPlan::new(Parts {
                work: Work::Object(op),
                // With this update strategy the change replaces no pod by itself.
                verb: if op == ObjectOp::Restart && preview.facts.on_delete {
                    "Mark for restart"
                } else {
                    op.verb()
                },
                risk: op.risk(),
                words: op_words(op, &target, &preview.facts),
                target,
                dry_run: preview.dry_run,
                resource_version: preview.resource_version,
                epoch,
                protected,
                always_typed: namespace && op == ObjectOp::Delete,
                kind,
                view: None,
            }))
        })
    }

    /// How many replicas a workload asks for now, to start its Scale dialog from.
    pub fn replicas_now(&self, workload: &ObjectRef) -> Ticket<Result<u32, QueryError>> {
        let span =
            tracing::info_span!("replicas_now", context = %workload.context, name = %workload.name);
        let target = target_of(workload);
        let read = self.backend.get_yaml(workload);
        self.spawn_ticket(span, async move {
            let text = match read.await {
                QueryResult::Value(read) => read.value,
                QueryResult::Unsupported { reason } => return Err(other(target, reason)),
                QueryResult::Error(error) => return Err(error),
            };
            let object: serde_yaml::Value = serde_yaml::from_str(&text).unwrap_or_default();
            object
                .get("spec")
                .and_then(|spec| spec.get("replicas")?.as_u64())
                .and_then(|n| u32::try_from(n).ok())
                .ok_or_else(|| other(target, "the server returned no replica count"))
        })
    }

    /// A pod's identity and containers, for the copy and debug dialogs.
    pub fn pod_now(&self, pod: &ObjectRef) -> Ticket<Result<PodNow, QueryError>> {
        let span = tracing::info_span!("pod_now", context = %pod.context, name = %pod.name);
        let read = self.backend.pod_now(pod);
        self.spawn_ticket(span, read)
    }

    /// Checks `request` against the pod, asks the server for a dry run of adding the container
    /// and returns a plan. Changes nothing.
    pub fn prepare_debug(&self, request: DebugRequest) -> Ticket<Result<OpPlan, QueryError>> {
        let pod = request.pod.clone();
        let span = tracing::info_span!("prepare_debug", context = %pod.context, name = %pod.name);
        let kind = ChangeKind::DebugContainer;
        if let Some(error) = self.a11_refusal(&pod.context, target_of(&pod), kind) {
            return self.spawn_ticket(span, async move { Err(error) });
        }
        let epoch = self.gate.epoch(&pod.context);
        let protected = self.gate.is_protected(&pod.context);
        let backend = Arc::clone(&self.backend);
        self.spawn_ticket(span, async move {
            let now = backend.pod_now(&pod).await?;
            if let Some(why) = check_debug(&request, &now) {
                return Err(other(target_of(&pod), why));
            }
            let name = next_debug_name(&now);
            let tried = backend
                .add_debug_container(&request, &name, &now.resource_version, true)
                .await;
            let dry_run = match tried {
                ActionOutcome::Done { summary } => DryRun::Accepted { summary },
                ActionOutcome::Failed(error) if error.kind == QueryErrorKind::ConnectionFailed => {
                    return Err(error);
                }
                ActionOutcome::Failed(error) => DryRun::Rejected(error),
                ActionOutcome::Conflict {
                    message: reason, ..
                }
                | ActionOutcome::Cancelled { reason }
                | ActionOutcome::Partial { done: reason, .. } => DryRun::NotOffered { reason },
            };
            Ok(OpPlan::new(Parts {
                work: Work::Debug { request, name },
                target: pod.patch_target(),
                verb: "Add container",
                // It cannot be taken back while the pod lives.
                risk: ActionRisk::Destructive,
                words: OpWords {
                    effect: "A container is added to the pod and a shell opens in it. It cannot \
                             be removed: it stays listed in the pod until the pod is deleted."
                        .to_owned(),
                    notes: Vec::new(),
                },
                dry_run,
                resource_version: now.resource_version,
                epoch,
                protected,
                always_typed: false,
                kind,
                view: None,
            }))
        })
    }

    /// Waits until the debug container `name` runs or is known not to.
    pub fn debug_started(&self, pod: &ObjectRef, name: &str) -> Ticket<DebugStart> {
        let span = tracing::info_span!("debug_started", context = %pod.context, name = %pod.name);
        let wait = self.backend.debug_started(pod, name);
        self.spawn_ticket(span, wait)
    }

    /// Copies a file or folder out of a container. It only reads, so there is nothing to confirm;
    /// it runs a command in the pod, so a production context refuses it (rule A11).
    pub fn copy_from(&self, request: CopyRequest) -> Transfer {
        let pod = &request.pod;
        let refused = self.a11_refusal(&pod.context, target_of(pod), ChangeKind::FileCopy);
        copy::download(
            self.handle(),
            Arc::clone(&self.backend),
            Arc::clone(&self.repaint),
            request,
            refused,
        )
    }

    /// Lists the local files, checks that the container runs and has `tar`, and returns a plan.
    /// Changes nothing. Nothing is sent before [`Api::confirm_op`].
    pub fn prepare_upload(&self, request: UploadRequest) -> Ticket<Result<OpPlan, QueryError>> {
        let pod = request.pod.clone();
        let span = tracing::info_span!("prepare_upload", context = %pod.context, name = %pod.name);
        let kind = ChangeKind::FileCopy;
        if let Some(error) = self.a11_refusal(&pod.context, target_of(&pod), kind) {
            return self.spawn_ticket(span, async move { Err(error) });
        }
        let epoch = self.gate.epoch(&pod.context);
        let protected = self.gate.is_protected(&pod.context);
        let backend = Arc::clone(&self.backend);
        self.spawn_ticket(span, async move {
            let refuse = |why: String| other(target_of(&pod), why);
            if !request.into.starts_with('/') || request.into.contains('\0') {
                return Err(refuse(
                    "Write the full path of the folder in the container, starting with /".into(),
                ));
            }
            let from = request.from.clone();
            let found = tokio::task::spawn_blocking(move || scan(&from))
                .await
                .map_err(|e| refuse(e.to_string()))?
                .map_err(refuse)?;
            let now = backend.pod_now(&pod).await?;
            check_tar(backend.as_ref(), &request)
                .await
                .map_err(|e| *e)?;
            let mut notes = Vec::new();
            if found.left_out > 0 {
                notes.push(format!(
                    "{} links or special files are not copied.",
                    found.left_out
                ));
            }
            let name = request
                .from
                .file_name()
                .unwrap_or_default()
                .to_string_lossy();
            let into = &request.into;
            let effect = format!(
                "Copies {name} ({}) into {into} in the container {}. A file with the same name in \
                 {into} is replaced. The copy is lost when the container restarts, unless {into} \
                 is on a volume.",
                amount(found.files, found.bytes),
                request.container
            );
            Ok(OpPlan::new(Parts {
                work: Work::Upload(Upload {
                    request,
                    uid: now.uid,
                    found,
                }),
                target: pod.patch_target(),
                verb: "Copy",
                risk: ActionRisk::Destructive,
                words: OpWords { effect, notes },
                dry_run: DryRun::NotOffered {
                    reason: "The container is running and has tar. There is no dry run for a copy."
                        .to_owned(),
                },
                resource_version: String::new(),
                epoch,
                protected,
                always_typed: false,
                kind,
                view: None,
            }))
        })
    }

    /// Runs a prepared plan if the gate lets it through; otherwise [`ActionOutcome::Cancelled`]
    /// and the cluster is not touched. A moved object is a conflict, never retried (rule A5).
    pub fn confirm_op(&self, plan: OpPlan, confirmation: Confirmation) -> Ticket<ActionOutcome> {
        let span = tracing::info_span!(
            "confirm_op", kind = ?plan.kind(), context = %plan.target().context,
            namespace = ?plan.target().namespace, name = %plan.target().name
        );
        let gate = Arc::clone(&self.gate);
        let backend = Arc::clone(&self.backend);
        self.spawn_ticket(span, async move {
            if let Some(reason) = plan.refusal(&confirmation, &gate) {
                tracing::info!(%reason, "confirmation refused");
                return ActionOutcome::Cancelled { reason };
            }
            let parts = plan.into_parts();
            match parts.work {
                Work::Object(op) => {
                    backend
                        .execute_object_op(op, &parts.target, &parts.resource_version)
                        .await
                }
                Work::Debug { request, name } => {
                    backend
                        .add_debug_container(&request, &name, &parts.resource_version, false)
                        .await
                }
                Work::Upload(upload) => run_upload(backend.as_ref(), upload).await,
                Work::Workload(action) => {
                    backend
                        .execute_workload_action(&action, &parts.target, &parts.resource_version)
                        .await
                }
            }
        })
    }
}

/// Runs `tar --help` in the container: the only thing read from it is whether `tar` started.
async fn check_tar(
    backend: &dyn crate::ClusterBackend,
    request: &UploadRequest,
) -> Result<(), Box<QueryError>> {
    let argv = vec!["tar".to_owned(), "--help".to_owned()];
    let failed = |text: String| Err(Box::new(other(target_of(&request.pod), text)));
    let no_tar = || failed(copy::NO_TAR.to_owned());
    let missing = |text: &str| classify("tar", text) == ExecFailure::ExecutableNotFound;
    let pipe = match backend
        .exec_pipe(&request.pod, &request.container, argv, false)
        .await
    {
        Ok(pipe) => pipe,
        Err(error) if missing(&error.message) => return no_tar(),
        Err(error) => return Err(Box::new(error)),
    };
    match copy::finish(pipe).await {
        crate::ops::ExecEnd::Exited(_) => Ok(()),
        crate::ops::ExecEnd::NotStarted(text) if missing(&text) => no_tar(),
        crate::ops::ExecEnd::NotStarted(text) => failed(text),
        crate::ops::ExecEnd::Lost => {
            failed("The container did not answer, so nothing was copied".to_owned())
        }
    }
}

/// Sends the files to the pod the user confirmed, or to none: exec has no precondition, so the
/// uid is read again first.
async fn run_upload(backend: &dyn crate::ClusterBackend, upload: Upload) -> ActionOutcome {
    let request = upload.request.clone();
    match backend.pod_now(&request.pod).await {
        Ok(now) if now.uid == upload.uid => {}
        Ok(_) => {
            return ActionOutcome::Conflict {
                confirmed_version: upload.uid,
                message: format!(
                    "{} was replaced by another pod after you opened this confirmation, so \
                     nothing was copied",
                    request.pod.name
                ),
            };
        }
        Err(error) => return ActionOutcome::Failed(error),
    }
    let argv = ["tar", "-xmf", "-", "-C", &request.into]
        .map(str::to_owned)
        .to_vec();
    match backend
        .exec_pipe(&request.pod, &request.container, argv, true)
        .await
    {
        Ok(pipe) => copy::send(upload, pipe).await,
        Err(error) => ActionOutcome::Failed(error),
    }
}
