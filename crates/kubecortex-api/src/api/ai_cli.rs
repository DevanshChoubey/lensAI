//! The AI CLI handoff (decision P7): the user's own AI command-line tool, opened in the dock
//! terminal with a kubeconfig scoped to one context. The tool is outside the app's gate (A4,
//! A10 do not reach it); the app scopes its kubeconfig, never offers it on a production
//! (protected) context, and never downloads anything.

use super::{Api, Ticket};
use crate::SettingsError;
use crate::ai_cli::{
    AI_CLI_NOT_ON_PRODUCTION, AiCliError, PrivateFile, StarterInput, find_on_path,
    mcp_client_config, plan_launch, scoped_kubeconfig_text, starter_prompt,
};
use crate::assistant::{LiveReads, ReadArgs, ReadDeps, ReadResult, ReadSource, ReadTool};
use crate::mcp::state::Core;
use crate::mcp::state::locked;
use crate::terminal::{
    CleanupCell, DEFAULT_TERMINAL_BUFFER, LocalPlan, Program, SessionSetup, TerminalSession,
    run_local,
};
use kubecortex_core::{
    AiCliTool, ContextId, McpClientId, ObjectRef, ResourceKind, TermSize, TermState, TerminalKind,
};
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::{Arc, PoisonError};
use std::time::SystemTime;

/// What to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiCliRequest {
    /// The tool, from the user's settings.
    pub tool: AiCliTool,
    /// The one context the tool gets.
    pub context: ContextId,
    /// The starter prompt (from [`Api::ai_cli_starter`]), or empty.
    pub prompt: String,
    /// Give the tool an MCP config pointing at the bridge, with a token for this tab only.
    pub mcp: Option<AiCliMcp>,
}

/// The MCP part of a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiCliMcp {
    /// The `kubecortex-mcp-bridge` program.
    pub bridge: PathBuf,
}

/// The files of one AI CLI tab: the scoped kubeconfig and, when asked, the MCP config and the
/// tab's own MCP client. They stay while the tab is open, so Run again uses the same kubeconfig,
/// and go when this is dropped: the tab closes or KubeCortex AI quits. Dropping it removes the files
/// and the tab's MCP client (its token stops working). Its contents are never in `Debug`.
pub struct AiCliFiles {
    kube: PrivateFile,
    mcp: Option<PrivateFile>,
    client: Option<TabClient>,
    plan: LocalPlan,
    tool: String,
}

impl std::fmt::Debug for AiCliFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiCliFiles")
            .field("kubeconfig", &self.kube.path())
            .field("mcp", &self.mcp.as_ref().map(PrivateFile::path))
            .field("tool", &self.tool)
            .finish_non_exhaustive()
    }
}

impl AiCliFiles {
    /// The scoped kubeconfig (mode 0600, one context).
    pub fn kubeconfig(&self) -> &std::path::Path {
        self.kube.path()
    }

    /// The tab's MCP client config, when the tool was given one.
    pub fn mcp_config(&self) -> Option<&std::path::Path> {
        self.mcp.as_ref().map(PrivateFile::path)
    }

    /// Whether the tool was given an MCP config with a token for this tab.
    pub fn mcp_connected(&self) -> bool {
        self.client.is_some()
    }

    /// The context the kubeconfig holds.
    pub fn context(&self) -> &ContextId {
        &self.plan.context
    }

    /// The tool's name.
    pub fn tool(&self) -> &str {
        &self.tool
    }
}

/// The MCP client made for one AI CLI tab. Dropping it removes the client: its connections
/// close, its open proposals expire and its token stops working.
struct TabClient {
    core: Arc<Core>,
    id: McpClientId,
    repaint: crate::Repaint,
}

impl Drop for TabClient {
    fn drop(&mut self) {
        self.core
            .remove_client(self.id, "the AI CLI tab was closed");
        (self.repaint)();
    }
}

/// An opened AI CLI tab: the terminal session and the files it uses.
pub struct AiCliOpened {
    /// The terminal session running the tool.
    pub session: TerminalSession,
    /// The files; keep them while the tab is open.
    pub files: AiCliFiles,
}

impl std::fmt::Debug for AiCliOpened {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiCliOpened")
            .field("kind", self.session.kind())
            .field("files", &self.files)
            .finish()
    }
}

/// What "Detect installed" found: which programs are on `PATH`. A check of the directories only:
/// nothing is run, downloaded or installed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiCliDetection {
    /// When the check ran.
    pub checked_at: SystemTime,
    /// How many directories `PATH` named.
    pub searched: usize,
    /// Each tool, in the order given.
    pub tools: Vec<AiCliFound>,
}

/// One tool's line of an [`AiCliDetection`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiCliFound {
    /// The tool's name.
    pub name: String,
    /// The program its command names.
    pub program: String,
    /// Where it was found, or `None`.
    pub path: Option<PathBuf>,
}

impl Api {
    /// Replaces the user's AI CLI tools and saves them in the settings file.
    ///
    /// # Errors
    ///
    /// [`SettingsError`] when the settings file could not be written; the list is unchanged.
    pub fn set_ai_cli_tools(&self, tools: Vec<AiCliTool>) -> Result<(), SettingsError> {
        self.settings_store()
            .update(|s| s.ai_cli_tools = tools)
            .map(drop)
    }

    /// The user's AI CLI tools, as the settings hold them.
    pub fn ai_cli_tools(&self) -> Vec<AiCliTool> {
        self.settings_store().settings().ai_cli_tools
    }

    /// Looks for each saved tool's program on `PATH` ("Detect installed"). Only the directories
    /// are checked: nothing is run, downloaded or installed.
    pub fn ai_cli_detect(&self) -> Ticket<AiCliDetection> {
        let tools = self.ai_cli_tools();
        let path = self.terminal_path();
        let clock = Arc::clone(&self.clock);
        let span = tracing::info_span!("ai_cli_detect", tools = tools.len());
        self.spawn_ticket(span, async move {
            let (searched, tools) = detect_on_path(&tools, path.as_deref());
            AiCliDetection {
                checked_at: clock.now(),
                searched,
                tools,
            }
        })
    }

    /// The `PATH` the dock's terminals run with.
    fn terminal_path(&self) -> Option<OsString> {
        self.local_terminal
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .environment_or_process()
            .path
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
    /// The program is looked for on `PATH` before anything is written: when it is missing, no
    /// file is made. The files stay until the returned [`AiCliFiles`] is dropped.
    ///
    /// # Errors
    ///
    /// [`AiCliError`]: a production context ([`AiCliError::Unsupported`]), not on `PATH`, no
    /// such context, the MCP server not running, or a file could not be written.
    pub fn open_ai_cli(
        &self,
        request: &AiCliRequest,
        size: TermSize,
    ) -> Result<AiCliOpened, AiCliError> {
        let context = &request.context;
        self.ai_cli_refusal(context)?;
        let config = self
            .local_terminal
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let base = LocalPlan::resolve(&config, &config.environment_or_process(), context.clone());
        let path = base.env.path.clone();
        // Nothing is written for a tool that is not there (state cli-19).
        locate(&request.tool, path.as_deref())?;
        let text = scoped_kubeconfig_text(&base.user_kubeconfigs, context.as_str())?;
        let kube = PrivateFile::create(&base.runtime_dir, "kubeconfig", text.as_bytes())?;
        let (mcp, client) = match &request.mcp {
            Some(m) => {
                let name = TerminalKind::AiCli {
                    context: context.clone(),
                    tool: request.tool.name.clone(),
                }
                .title();
                let (file, client) = self.mcp_config_file(m, &base.runtime_dir, &name)?;
                (Some(file), Some(client))
            }
            None => (None, None),
        };
        let launch = plan_launch(
            &request.tool,
            path.as_deref(),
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
            program_is: Program::AiTool,
        };
        let files = AiCliFiles {
            kube,
            mcp,
            client,
            plan,
            tool: request.tool.name.clone(),
        };
        let session = self.ai_cli_session(&files, size);
        Ok(AiCliOpened { session, files })
    }

    /// Runs the tool again in its tab, with the same files ("Run again" after it exited). Refused
    /// as [`Api::open_ai_cli`] is when the context is production now.
    ///
    /// # Errors
    ///
    /// [`AiCliError::Unsupported`] on a production context.
    pub fn rerun_ai_cli(
        &self,
        files: &AiCliFiles,
        size: TermSize,
    ) -> Result<TerminalSession, AiCliError> {
        self.ai_cli_refusal(files.context())?;
        Ok(self.ai_cli_session(files, size))
    }

    /// The session a handoff that could not start shows: failed from the start, with the
    /// error's words, so its tab says why (state cli-19). Nothing is run or written.
    pub fn ai_cli_not_started(
        &self,
        context: &ContextId,
        tool: &str,
        error: &AiCliError,
    ) -> TerminalSession {
        let kind = TerminalKind::AiCli {
            context: context.clone(),
            tool: tool.to_owned(),
        };
        let error = kubecortex_core::QueryError {
            kind: kubecortex_core::QueryErrorKind::Other,
            target: kubecortex_core::Target {
                context: context.clone(),
                namespace: None,
                kind: "Terminal".to_owned(),
                name: None,
            },
            message: error.to_string(),
        };
        TerminalSession::failed(
            kind,
            Arc::clone(&self.repaint),
            Arc::clone(&self.clock),
            error,
        )
    }

    fn ai_cli_refusal(&self, context: &ContextId) -> Result<(), AiCliError> {
        let handoff = crate::production::ChangeKind::AiCliHandoff;
        let protected = self.gate.is_protected(context);
        if crate::production::refusal(protected, context, handoff).is_some() {
            // The handoff keeps its own words, which name why it cannot be held to A11.
            return Err(AiCliError::Unsupported {
                reason: AI_CLI_NOT_ON_PRODUCTION.to_owned(),
            });
        }
        Ok(())
    }

    fn ai_cli_session(&self, files: &AiCliFiles, size: TermSize) -> TerminalSession {
        let plan = files.plan.clone();
        let context = plan.context.clone();
        let span = tracing::info_span!("ai_cli", context = %context, tool = %files.tool);
        TerminalSession::spawn(
            SessionSetup {
                handle: self.handle(),
                kind: TerminalKind::AiCli {
                    context,
                    tool: files.tool.clone(),
                },
                capacity: DEFAULT_TERMINAL_BUFFER,
                repaint: Arc::clone(&self.repaint),
                clock: Arc::clone(&self.clock),
                cleanup: CleanupCell::new(None),
            },
            // The files are not moved in: they stay until the tab closes (state cli-20).
            move |io| Box::pin(run_local(plan, size, io)),
            span,
        )
    }

    fn mcp_config_file(
        &self,
        m: &AiCliMcp,
        dir: &std::path::Path,
        name: &str,
    ) -> Result<(PrivateFile, TabClient), AiCliError> {
        let socket = locked(&self.mcp.core.listening)
            .socket
            .clone()
            .ok_or(AiCliError::McpNotRunning)?;
        let (id, token) = self
            .mcp_add_client(name)
            .map_err(|e| AiCliError::Io(e.to_string()))?;
        // Made before the file, so a failed write still removes the client.
        let client = TabClient {
            core: Arc::clone(&self.mcp.core),
            id,
            repaint: Arc::clone(&self.repaint),
        };
        let text = mcp_client_config(&m.bridge, &socket, token.expose());
        let file = PrivateFile::create(dir, "json", text.as_bytes())?;
        Ok((file, client))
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

/// The tool's program as found on `path`, or why not.
fn locate(tool: &AiCliTool, path: Option<&std::ffi::OsStr>) -> Result<PathBuf, AiCliError> {
    let program = tool.command.first().ok_or(AiCliError::EmptyCommand)?;
    find_on_path(program, path).ok_or_else(|| crate::ai_cli::not_found(program, path))
}

/// Looks for each tool's program on `path`: how many directories were searched, and each
/// tool's result.
pub(crate) fn detect_on_path(
    tools: &[AiCliTool],
    path: Option<&std::ffi::OsStr>,
) -> (usize, Vec<AiCliFound>) {
    let found = tools
        .iter()
        .map(|tool| {
            let program = tool.command.first().cloned().unwrap_or_default();
            AiCliFound {
                name: tool.name.clone(),
                path: find_on_path(&program, path),
                program,
            }
        })
        .collect();
    (crate::ai_cli::searched(path), found)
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
