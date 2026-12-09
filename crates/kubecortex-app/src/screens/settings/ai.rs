//! What Settings > AI tools (MCP server and CLI tools, decisions P6 and P7) shows and asks for.
//! Every figure and state is the engine's (`Api::mcp_*`, `Api::ai_cli_*`); the app only adds what
//! it did itself (when the user started or stopped the server, which token it is showing once).

use kubecortex_api::{AiCliDetection, McpToolInfo};
use kubecortex_core::{
    AiCliTool, ContextId, McpActivity, McpClientId, McpClientRow, McpIndicator, McpProposal,
    ProposalId,
};
use std::path::PathBuf;
use std::time::SystemTime;

/// The tabs of the MCP server pane (`.subtabs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum McpTab {
    /// Connect your AI tool (Wave 34): first, as in the mock.
    Connect,
    Server,
    Contexts,
    Tools,
    Clients,
    Activity,
}

/// What the user asked of the engine from the AI tools panes. Each is a user action (rule D6).
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum AiAction {
    /// Start the server on its socket.
    McpStart,
    /// Stop the server.
    McpStop,
    /// Give a client a new token, shown once.
    McpRotate(McpClientId),
    /// Add a standalone client with this name and show its new token once (the form's Create
    /// token).
    McpAddClient(String),
    /// Revoke a client's token, once the user confirmed it in the dialog.
    McpRevoke(McpClientId),
    /// Close a client's connections.
    McpDisconnect(McpClientId),
    /// Expose a context to clients, or stop exposing it.
    McpExpose(ContextId, bool),
    /// Copy the token being shown once.
    McpCopyToken,
    /// Copy the client config.
    McpCopyConfig,
    /// Copy the Connect tab's setup for this tool (with the token while it is shown once).
    McpCopySnippet(super::connect::ConnectTool),
    /// Turn Claude Code channel push on or off for a client.
    McpChannelPush(McpClientId, bool),
    /// Open a waiting proposal in the confirmation dialog.
    McpReview(ProposalId),
    /// Save a CLI tool: a new one (`None`) or the one at that index.
    CliSave(Option<usize>, AiCliTool),
    /// Remove the tool at that index from the list, once the user confirmed it. Nothing is
    /// uninstalled.
    CliRemove(usize),
    /// "Detect installed": look for the tools' programs on `PATH`.
    CliDetect,
}

/// A token shown once, then masked: this frame's copy of its text, for the pane to draw. The app
/// keeps the engine's token itself and drops this copy with the frame. `Debug` never prints it
/// (rule D7).
pub(crate) struct ShownToken {
    /// Whose token.
    pub client: McpClientId,
    /// The token's text.
    pub token: String,
    /// When it was made or rotated.
    pub at: SystemTime,
    /// How it was made, for the notice and the row.
    pub made: TokenMade,
}

/// How a token shown once was made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TokenMade {
    /// For a client the user added ("Client X added at").
    Added,
    /// In place of an older token (Rotate).
    Rotated,
}

impl std::fmt::Debug for ShownToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ShownToken")
            .field("client", &self.client)
            .field("token", &"redacted")
            .finish_non_exhaustive()
    }
}

/// What the app remembers of a stop it made while a client was connected (mcp-17).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StoppedNote {
    /// When.
    pub at: SystemTime,
    /// The clients that were connected, by name.
    pub clients: Vec<String>,
    /// The titles of the proposals that were waiting and were cancelled.
    pub cancelled: Vec<String>,
}

/// What the app remembers of a token it revoked (mcprev=done), until the pane is left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RevokedNote {
    /// When.
    pub at: SystemTime,
    /// The client's name.
    pub name: String,
    /// Whether it was connected, and so was disconnected and told.
    pub disconnected: bool,
    /// The titles of its waiting proposals, which were cancelled.
    pub cancelled: Vec<String>,
}

/// One listed context, for the Contexts tab.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AiContext {
    /// Its id.
    pub id: ContextId,
    /// Its name.
    pub name: String,
    /// Whether it is protected (production).
    pub protected: bool,
}

/// What the AI tools panes show this frame. `Debug` leaves out the client config, which holds
/// the token while it is shown (rule D7).
pub(crate) struct AiData {
    /// The server's state.
    pub indicator: McpIndicator,
    /// The socket the server listens on, or would.
    pub socket: PathBuf,
    /// When the user started the server, as the app saw it.
    pub started: Option<SystemTime>,
    /// The registered clients.
    pub clients: Vec<McpClientRow>,
    /// The exposed contexts.
    pub exposed: Vec<ContextId>,
    /// Every listed context.
    pub contexts: Vec<AiContext>,
    /// The activity log, newest first.
    pub activity: Vec<McpActivity>,
    /// Every proposal, newest first.
    pub proposals: Vec<McpProposal>,
    /// The tools clients are offered.
    pub tools: Vec<McpToolInfo>,
    /// The token being shown once, if any.
    pub shown: Option<ShownToken>,
    /// The client config, with the shown token or a `<token>` placeholder.
    pub config: String,
    /// The last stop while a client was connected.
    pub stopped: Option<StoppedNote>,
    /// The token revoked last, while the pane stays open.
    pub revoked: Option<RevokedNote>,
    /// The user's CLI tools.
    pub cli_tools: Vec<AiCliTool>,
    /// The last "Detect installed" result.
    pub detection: Option<AiCliDetection>,
    /// Why saving the CLI tools failed, if it did.
    pub cli_note: Option<String>,
    /// The `kubecortex-mcp-bridge` program the Connect snippets run.
    pub bridge: PathBuf,
    /// The server's transport on this platform, or why it has none.
    pub transport: Result<kubecortex_api::McpTransport, kubecortex_api::TransportUnsupported>,
    /// The clients with Claude Code channel push on.
    pub push: Vec<McpClientId>,
    /// When the SRE agent (turning it on, or Send to AI) started the server; `None` when the
    /// user started it or it is off.
    pub started_by_agent: Option<SystemTime>,
}

impl std::fmt::Debug for AiData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiData")
            .field("indicator", &self.indicator)
            .field("clients", &self.clients.len())
            .field("exposed", &self.exposed)
            .field("shown", &self.shown)
            .field("cli_tools", &self.cli_tools.len())
            .finish_non_exhaustive()
    }
}

impl AiData {
    /// The name of a client.
    pub(crate) fn client_name(&self, id: McpClientId) -> Option<&str> {
        self.clients
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.as_str())
    }

    /// Whether the server is listening.
    pub(crate) fn listening(&self) -> bool {
        match self.indicator {
            McpIndicator::Listening { .. } => true,
            McpIndicator::Off | McpIndicator::Failed { .. } => false,
        }
    }
}

/// The command line of a tool as one text, the arguments joined by spaces (the form's field).
pub(crate) fn command_text(tool: &AiCliTool) -> String {
    tool.command.join(" ")
}

/// The form's command text as a program and its arguments: split at spaces, not run through a
/// shell (no quoting, no variables).
pub(crate) fn command_of(text: &str) -> Vec<String> {
    text.split_whitespace().map(str::to_owned).collect()
}
