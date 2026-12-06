//! `Api::open_terminal`, the gated node shell and the leftover debug pods (rules A4, A5, D3,
//! D4). The local terminal runs the user's shell on a pseudo-terminal.

use super::{Api, Ticket};
use crate::actions::{Confirmation, target_of};
use crate::node_shell::{DEFAULT_NODE_SHELL_IMAGE, NodeShellPlan, NodeShellSpec, spec_for};
use crate::terminal::{
    CleanupCell, DEFAULT_TERMINAL_BUFFER, ExecCommand, ExecRequest, LocalPlan, PodCleanup,
    SessionSetup, TerminalSession, run_local,
};
use kubecortex_core::{
    DryRun, NodeShellPod, ObjectRef, QueryError, QueryErrorKind, QueryResult, ResourceKind,
    TermSize, TerminalKind,
};
use std::sync::{Arc, PoisonError};

impl Api {
    /// Opens a terminal tab and returns at once; it is `Connecting` until the first byte (rule
    /// D1). A pod exec runs the command in the container. A node shell cannot be opened here:
    /// it needs [`Api::prepare_node_shell`] and [`Api::open_node_shell`], so the confirmation
    /// gate cannot be skipped. A local terminal runs the user's shell on a pseudo-terminal, with
    /// `KUBECONFIG` set so `kubectl` targets the tab's context (see
    /// [`Api::set_local_terminal`]); it is refused on a production context (rule A11), and if the
    /// shell cannot start the tab is `Failed` saying why.
    pub fn open_terminal(&self, kind: &TerminalKind, size: TermSize) -> TerminalSession {
        let failed = |message: &str, target: Option<&ObjectRef>| {
            let error = QueryError {
                kind: QueryErrorKind::Other,
                target: target.map_or_else(
                    || kubecortex_core::Target {
                        context: kind.context().clone(),
                        namespace: None,
                        kind: "Terminal".to_owned(),
                        name: None,
                    },
                    target_of,
                ),
                message: message.to_owned(),
            };
            TerminalSession::failed(
                kind.clone(),
                Arc::clone(&self.repaint),
                Arc::clone(&self.clock),
                error,
            )
        };
        match kind {
            TerminalKind::Local { context } => self.open_local(kind, context, size),
            TerminalKind::NodeShell { node } => failed(
                "a node shell must be opened with prepare_node_shell and open_node_shell, which \
                 ask for confirmation",
                Some(node),
            ),
            TerminalKind::AiCli { .. } => failed(
                "an AI CLI tab must be opened with open_ai_cli, which scopes its kubeconfig and \
                 is not offered on production",
                None,
            ),
            TerminalKind::PodExec {
                target,
                container,
                command,
            } => {
                // A11: no pod shell on production; refused before any call.
                let exec = crate::production::ChangeKind::PodExec;
                match self.a11_refusal(&target.context, target_of(target), exec) {
                    Some(error) => TerminalSession::failed(
                        kind.clone(),
                        Arc::clone(&self.repaint),
                        Arc::clone(&self.clock),
                        error,
                    ),
                    None => self.pod_exec_session(kind, target, container, command, size),
                }
            }
        }
    }

    /// A local terminal: refused on a production context (A11), else the user's shell on a
    /// pseudo-terminal with `KUBECONFIG` at the tab's context.
    fn open_local(
        &self,
        kind: &TerminalKind,
        context: &kubecortex_core::ContextId,
        size: TermSize,
    ) -> TerminalSession {
        // A11: the local shell's `kubectl` runs with the user's own rights, outside the
        // app's gate, so it is refused on production the same way the AI CLI is.
        let target = kubecortex_core::Target {
            context: context.clone(),
            namespace: None,
            kind: "Terminal".to_owned(),
            name: None,
        };
        if let Some(error) = self.a11_refusal(
            context,
            target,
            crate::production::ChangeKind::LocalTerminal,
        ) {
            return TerminalSession::failed(
                kind.clone(),
                Arc::clone(&self.repaint),
                Arc::clone(&self.clock),
                error,
            );
        }
        let config = self
            .local_terminal
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        // Windows runs PowerShell, the one shell the cluster guards are written for. A configured
        // shell that is not PowerShell is refused, not started without the guards.
        if let Some(shell) = config
            .shell
            .as_ref()
            .filter(|s| cfg!(windows) && !crate::terminal::is_powershell(s))
        {
            let message = format!(
                "{} is not a PowerShell; the local terminal on Windows runs PowerShell, the only shell with the cluster guards",
                shell.to_string_lossy()
            );
            return TerminalSession::failed(
                kind.clone(),
                Arc::clone(&self.repaint),
                Arc::clone(&self.clock),
                crate::terminal::failure(context, message),
            );
        }
        let plan = LocalPlan::resolve(&config, &config.environment_or_process(), context.clone());
        let span = tracing::info_span!("terminal", context = %context, local = true);
        TerminalSession::spawn(
            SessionSetup {
                handle: self.handle(),
                kind: kind.clone(),
                capacity: DEFAULT_TERMINAL_BUFFER,
                repaint: Arc::clone(&self.repaint),
                clock: Arc::clone(&self.clock),
                cleanup: CleanupCell::new(None),
            },
            move |io| run_local(plan, size, io),
            span,
        )
    }

    /// A pod exec session: a shell when `command` is empty, else exactly `command`.
    fn pod_exec_session(
        &self,
        kind: &TerminalKind,
        target: &ObjectRef,
        container: &str,
        command: &[String],
        size: TermSize,
    ) -> TerminalSession {
        let request = ExecRequest {
            target: target.clone(),
            container: container.to_owned(),
            command: if command.is_empty() {
                ExecCommand::Shell
            } else {
                ExecCommand::Explicit(command.to_vec())
            },
            size,
        };
        let span = tracing::info_span!(
            "terminal",
            context = %target.context,
            namespace = ?target.namespace,
            pod = %target.name,
        );
        let backend = Arc::clone(&self.backend);
        TerminalSession::spawn(
            SessionSetup {
                handle: self.handle(),
                kind: kind.clone(),
                capacity: DEFAULT_TERMINAL_BUFFER,
                repaint: Arc::clone(&self.repaint),
                clock: Arc::clone(&self.clock),
                cleanup: CleanupCell::new(None),
            },
            move |io| backend.exec(request, io),
            span,
        )
    }

    /// Sets where and how local terminals run: the program, the directory of the generated
    /// kubeconfig, the user's kubeconfig files. Applies to terminals opened afterwards. The
    /// default reads `$SHELL`, `$KUBECONFIG` and `$XDG_RUNTIME_DIR`.
    pub fn set_local_terminal(&self, config: crate::LocalTerminalConfig) {
        *self
            .local_terminal
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = config;
    }

    /// Sets the image node shells run. Applies to plans prepared afterwards. An empty value
    /// restores the default.
    pub fn set_node_shell_image(&self, image: &str) {
        let mut guard = self
            .node_shell_image
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        image.trim().clone_into(&mut guard);
    }

    /// Reads the node, then asks the server for a dry run of creating the debug pod, and returns
    /// a plan to show the user. Creates nothing. The plan is bound to the context's epoch and to
    /// the node's resource version (rule A5).
    pub fn prepare_node_shell(
        &self,
        context: ContextId,
        node: String,
    ) -> Ticket<Result<NodeShellPlan, QueryError>> {
        let span = tracing::info_span!("prepare_node_shell", context = %context, node = %node);
        let node_ref = ObjectRef {
            context: context.clone(),
            namespace: None,
            kind: ResourceKind::Node,
            name: node.clone(),
        };
        let image = {
            let guard = self
                .node_shell_image
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if guard.is_empty() {
                DEFAULT_NODE_SHELL_IMAGE.to_owned()
            } else {
                guard.clone()
            }
        };
        let epoch = self.gate.epoch(&context);
        let needs_typed_name = self.gate.is_protected(&context);
        let kind = crate::production::ChangeKind::NodeShell;
        if let Some(error) = self.a11_refusal(&context, target_of(&node_ref), kind) {
            return self.spawn_ticket(span, async move { Err(error) });
        }
        let backend = Arc::clone(&self.backend);
        self.spawn_ticket(span, async move {
            let spec = spec_for(&context, &node, &image).map_err(|message| QueryError {
                kind: QueryErrorKind::Other,
                target: target_of(&node_ref),
                message,
            })?;
            let version = match backend.get_yaml(&node_ref).await {
                QueryResult::Value(snapshot) => crate::apply::parse(&snapshot.value)
                    .ok()
                    .and_then(|doc| crate::apply::resource_version(&doc)),
                QueryResult::Unsupported { reason } => {
                    return Err(QueryError {
                        kind: QueryErrorKind::Other,
                        target: target_of(&node_ref),
                        message: format!("the node could not be read: {reason}"),
                    });
                }
                QueryResult::Error(error) => return Err(error),
            };
            let Some(version) = version else {
                return Err(QueryError {
                    kind: QueryErrorKind::Other,
                    target: target_of(&node_ref),
                    message: "the backend reported no resource version for the node, so the \
                              confirmation cannot be bound to it"
                        .to_owned(),
                });
            };
            let dry_run = backend.create_node_shell_pod(&spec, true).await?;
            Ok(NodeShellPlan::new(
                node_ref,
                version,
                spec,
                dry_run,
                epoch,
                needs_typed_name,
            ))
        })
    }

    /// Creates the debug pod and opens a root shell in it, if the gate lets the plan through.
    /// A refusal is `Err` with [`QueryErrorKind::Refused`] and the cluster is not touched.
    /// The returned session deletes the pod, exactly once, when it ends, is closed or is dropped;
    /// if the shell cannot attach, the pod is deleted at once.
    pub fn open_node_shell(
        &self,
        plan: NodeShellPlan,
        confirmation: Confirmation,
        size: TermSize,
    ) -> Ticket<Result<TerminalSession, QueryError>> {
        let span = tracing::info_span!(
            "open_node_shell",
            context = %plan.node().context,
            node = %plan.node().name,
        );
        let gate = Arc::clone(&self.gate);
        let backend = Arc::clone(&self.backend);
        let clock = Arc::clone(&self.clock);
        let repaint = Arc::clone(&self.repaint);
        let owned = Arc::clone(&self.owned_shells);
        let buffer = DEFAULT_TERMINAL_BUFFER;
        self.spawn_ticket(span, async move {
            if let Some(reason) = plan.refusal(&confirmation, &gate) {
                tracing::info!(%reason, "node shell refused");
                return Err(QueryError {
                    kind: QueryErrorKind::Refused,
                    target: target_of(plan.node()),
                    message: reason,
                });
            }
            let node = plan.node().clone();
            let spec = plan.into_spec();
            match backend.create_node_shell_pod(&spec, false).await? {
                DryRun::Accepted { .. } => {}
                DryRun::Rejected(error) => return Err(error),
                DryRun::NotOffered { reason } => {
                    return Err(QueryError {
                        kind: QueryErrorKind::Other,
                        target: target_of(&spec.pod()),
                        message: format!("the debug pod was not created: {reason}"),
                    });
                }
            }
            let pod = spec.pod();
            owned
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(pod.clone());
            let cleanup = CleanupCell::new(Some(PodCleanup {
                backend: Arc::clone(&backend),
                handle: tokio::runtime::Handle::current(),
                pod: pod.clone(),
                owned,
                repaint: Arc::clone(&repaint),
            }));
            let request = ExecRequest {
                target: pod,
                container: "shell".to_owned(),
                command: ExecCommand::Explicit(NodeShellSpec::attach_command()),
                size,
            };
            let handle = tokio::runtime::Handle::current();
            Ok(TerminalSession::spawn(
                SessionSetup {
                    handle: Some(&handle),
                    kind: TerminalKind::NodeShell { node },
                    capacity: buffer,
                    repaint,
                    clock,
                    cleanup,
                },
                move |io| backend.exec(request, io),
                tracing::Span::current(),
            ))
        })
    }

    /// Lists the debug pods an earlier session of this app left in `context`, leaving out the
    /// ones live sessions here own. Deleting one goes through [`Api::prepare`] with
    /// `Action::DeletePod` like any pod.
    pub fn leftover_node_shells(
        &self,
        context: &ContextId,
    ) -> Ticket<QueryResult<Vec<NodeShellPod>>> {
        let span = tracing::info_span!("leftover_node_shells", context = %context);
        let backend = Arc::clone(&self.backend);
        let owned = Arc::clone(&self.owned_shells);
        let clock = Arc::clone(&self.clock);
        let fut = backend.list_node_shell_pods(context);
        self.spawn_ticket(span, async move {
            let mine = owned.lock().unwrap_or_else(PoisonError::into_inner).clone();
            match fut.await {
                QueryResult::Value(mut snapshot) => {
                    snapshot.value.retain(|pod| !mine.contains(&pod.object()));
                    snapshot.freshness = kubecortex_core::Freshness::Snapshot { at: clock.now() };
                    QueryResult::Value(snapshot)
                }
                other @ (QueryResult::Unsupported { .. } | QueryResult::Error(_)) => other,
            }
        })
    }
}

use kubecortex_core::ContextId;
