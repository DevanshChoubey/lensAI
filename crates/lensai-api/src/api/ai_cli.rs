//! The AI CLI handoff (decision P7): the user's own AI command-line tool, opened in the dock
//! terminal with a kubeconfig scoped to one context. The tool is outside the app's gate (A4,
//! A10 do not reach it); the app scopes its kubeconfig, never offers it on a production
//! (protected) context, and never downloads anything.

use super::{Api, Ticket};
use crate::ai_cli::{
    AI_CLI_NOT_ON_PRODUCTION, AiCliError, PrivateFile, StarterInput, find_on_path,
    mcp_client_config, plan_launch, scoped_kubeconfig_text, starter_prompt,
};
use crate::assistant::{LiveReads, ReadArgs, ReadDeps, ReadResult, ReadSource, ReadTool};
use crate::mcp::state::locked;
use crate::terminal::{
    CleanupCell, DEFAULT_TERMINAL_BUFFER, LocalPlan, SessionSetup, TerminalSession, run_local,
};
use lensai_core::{
    AiCliTool, ContextId, McpClientId, ObjectRef, ResourceKind, TermSize, TermState, TerminalKind,
};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, PoisonError};

/// What to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiCliRequest {
    /// The tool, from the user's settings.
    pub tool: AiCliTool,
    /// The one context the tool gets.
    pub context: ContextId,
    /// The starter prompt (from [`Api::ai_cli_starter`]), or empty.
    pub prompt: String,
    /// Give the tool an MCP config for this client, pointing at the bridge.
    pub mcp: Option<AiCliMcp>,
}

/// The MCP part of a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiCliMcp {
    /// The registered client whose token goes in the config.
    pub client: McpClientId,
    /// The `lensai-mcp-bridge` program.
    pub bridge: PathBuf,
}

impl Api {
    /// Replaces the user's AI CLI tools (kept in memory for this run).
    pub fn set_ai_cli_tools(&self, tools: Vec<AiCliTool>) {
        *self
            .ai_cli_tools
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = tools;
    }

    /// The user's AI CLI tools.
    pub fn ai_cli_tools(&self) -> Vec<AiCliTool> {
        self.ai_cli_tools
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Whether the tool's program is on `PATH`. A check only: nothing is run or fetched.
    pub fn ai_cli_installed(tool: &AiCliTool) -> bool {
        let path = std::env::var_os("PATH");
        tool.command
            .first()
            .is_some_and(|p| find_on_path(p, path.as_deref()).is_some())
    }

    /// The starter prompt for `object`: its status, recent events and problems, through the
    /// assistant's reads (masked, no Secret values).
    pub fn ai_cli_starter(&self, object: &ObjectRef) -> Ticket<String> {
        let reads = LiveReads::default();
        reads.bind(ReadDeps {
            backend: Arc::clone(&self.backend),
            clock: Arc::clone(&self.clock),
        });
        let object = object.clone();
        let span = tracing::info_span!("ai_cli_starter", context = %object.context);
        self.spawn_ticket(span, async move {
            let lines = |tool: ReadTool, name: Option<String>| {
                let args = ReadArgs {
                    namespace: object.namespace.clone(),
                    name,
                };
                reads.read(tool, args, object.context.clone())
            };
            let status_tool = match object.kind {
                ResourceKind::Pod => ReadTool::Pod,
                ResourceKind::Deployment | ResourceKind::StatefulSet | ResourceKind::DaemonSet => {
                    ReadTool::Workload
                }
                ResourceKind::Namespace
                | ResourceKind::Event
                | ResourceKind::Node
                | ResourceKind::Job
                | ResourceKind::CronJob
                | ResourceKind::Service
                | ResourceKind::Ingress
                | ResourceKind::NetworkPolicy
                | ResourceKind::ConfigMap
                | ResourceKind::Secret
                | ResourceKind::HorizontalPodAutoscaler
                | ResourceKind::PersistentVolumeClaim
                | ResourceKind::PersistentVolume
                | ResourceKind::StorageClass
                | ResourceKind::ServiceAccount
                | ResourceKind::RoleBinding
                | ResourceKind::ClusterRoleBinding => ReadTool::Pods,
            };
            let name = Some(object.name.clone());
            let status = rows(lines(status_tool, name.clone()).await, None);
            let events = rows(lines(ReadTool::Events, None).await, Some(&object.name));
            let problems = rows(lines(ReadTool::Problems, None).await, Some(&object.name));
            starter_prompt(&StarterInput {
                object,
                status,
                events,
                problems,
            })
        })
    }

    /// Opens the tool in a dock terminal on `request.context`, with only that context in its
    /// kubeconfig. Not offered on a production (protected) context: the tool runs with the
    /// user's own rights, outside the app's gate, so it cannot be held to pull-request-only.
    ///
    /// # Errors
    ///
    /// [`AiCliError`]: a production context ([`AiCliError::Unsupported`]), not on `PATH`, no
    /// such context, or a file could not be written.
    pub fn open_ai_cli(
        &self,
        request: &AiCliRequest,
        size: TermSize,
    ) -> Result<TerminalSession, AiCliError> {
        let context = &request.context;
        let handoff = crate::production::ChangeKind::AiCliHandoff;
        let protected = self.gate.is_protected(context);
        if crate::production::refusal(protected, context, handoff).is_some() {
            // The handoff keeps its own words, which name why it cannot be held to A11.
            return Err(AiCliError::Unsupported {
                reason: AI_CLI_NOT_ON_PRODUCTION.to_owned(),
            });
        }
        let config = self
            .local_terminal
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let base = LocalPlan::resolve(&config, &config.environment_or_process(), context.clone());
        let text = scoped_kubeconfig_text(&base.user_kubeconfigs, context.as_str())?;
        let kube = PrivateFile::create(&base.runtime_dir, "kubeconfig", text.as_bytes())?;
        let mcp = match &request.mcp {
            Some(m) => Some(self.mcp_config_file(m, &base.runtime_dir)?),
            None => None,
        };
        let launch = plan_launch(
            &request.tool,
            std::env::var_os("PATH").as_deref(),
            context.as_str(),
            &request.prompt,
            kube.path(),
            mcp.as_ref().map(PrivateFile::path),
        )?;
        let plan = LocalPlan {
            context: context.clone(),
            program: OsString::from(launch.program),
            args: launch.args.into_iter().map(OsString::from).collect(),
            cwd: base.cwd,
            runtime_dir: base.runtime_dir,
            user_kubeconfigs: vec![launch.kubeconfig],
            env: base.env,
        };
        let span = tracing::info_span!("ai_cli", context = %context, tool = %request.tool.name);
        Ok(TerminalSession::spawn(
            SessionSetup {
                handle: self.handle(),
                kind: TerminalKind::Local {
                    context: context.clone(),
                },
                capacity: DEFAULT_TERMINAL_BUFFER,
                repaint: Arc::clone(&self.repaint),
                clock: Arc::clone(&self.clock),
                cleanup: CleanupCell::new(None),
            },
            move |io| {
                Box::pin(async move {
                    let ran = run_local(plan, size, io).await;
                    // The scoped kubeconfig and MCP config go when the session ends.
                    drop((kube, mcp));
                    ran
                })
            },
            span,
        ))
    }

    fn mcp_config_file(
        &self,
        m: &AiCliMcp,
        dir: &std::path::Path,
    ) -> Result<PrivateFile, AiCliError> {
        let core = &self.mcp.core;
        let socket = locked(&core.listening)
            .socket
            .clone()
            .ok_or(AiCliError::McpNotRunning)?;
        let token = locked(&core.clients)
            .get(&m.client)
            .map(|c| c.token.duplicate())
            .ok_or(AiCliError::McpNotRunning)?;
        let text = mcp_client_config(&m.bridge, &socket, token.expose());
        PrivateFile::create(dir, "json", text.as_bytes())
    }

    /// How an AI CLI session ended, once it has: [`AiCliError::ToolExited`] with the terminal's
    /// reason. `None` while it runs.
    pub fn ai_cli_ended(tool: &str, state: &TermState) -> Option<AiCliError> {
        let reason = match state {
            TermState::Connecting | TermState::Open => return None,
            TermState::Ended { reason, .. } => reason.clone(),
            TermState::Failed(e) => crate::assistant::failure(e),
            TermState::NoShell(_) => "no shell".to_owned(),
        };
        Some(AiCliError::ToolExited {
            tool: tool.to_owned(),
            reason,
        })
    }
}

/// The lines of a read, those naming `about` when given; none when the read failed.
fn rows(read: Result<crate::assistant::ReadOutput, String>, about: Option<&str>) -> Vec<String> {
    let Ok(out) = read else {
        return Vec::new();
    };
    let lines = match out.result {
        ReadResult::Rows { lines, .. } => lines,
        ReadResult::Logs { .. } | ReadResult::SecretKeys(_) | ReadResult::ConfigKeys(_) => {
            Vec::new()
        }
    };
    lines
        .into_iter()
        .filter(|l| about.is_none_or(|a| l.contains(a)))
        .collect()
}
