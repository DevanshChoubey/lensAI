//! The AI tools' side of the running app (decisions P6 and P7): what Settings > AI tools shows,
//! what its buttons do, the MCP proposal review, the AI CLI tabs' Run again, and the per-frame
//! polls. Every figure is the engine's (`Api::mcp_*`, `Api::ai_cli_*`); this module only keeps
//! what the app itself did (when the user started or stopped the server, the token it is showing
//! once, the last "Detect installed").

use super::{Contexts, Running};
use crate::dock::TabId;
use crate::screens::settings::Pane;
use crate::screens::settings::ai::{
    AiAction, AiContext, AiData, RevokedNote, ShownToken, StoppedNote, TokenMade,
};
use crate::screens::settings::connect::connect_snippet;
use crate::shell::format_hms;
use crate::shell::mcp_indicator::{McpPress, McpView, take_press};
use kubecortex_api::{
    AiCliDetection, Api, McpReview, McpToken, Ticket, TicketPoll, mcp_client_config,
};
use kubecortex_core::{McpClientId, McpIndicator, ProposalId};
use std::path::PathBuf;
use std::time::SystemTime;

/// The token made or rotated last, kept until the user leaves the MCP server pane.
struct HeldToken {
    client: McpClientId,
    token: McpToken,
    at: SystemTime,
    made: TokenMade,
}

/// What the app keeps for the AI tools between frames.
#[derive(Default)]
pub(super) struct AiTools {
    /// When the user started the server.
    started: Option<SystemTime>,
    /// When the SRE agent's Send to AI started the server because it was off; `None` when the
    /// user started it, or it is stopped. The status bar says "started with the SRE agent" from it.
    pub(super) mcp_started_by_agent: Option<SystemTime>,
    /// The token shown once, until the user leaves the MCP server pane.
    shown: Option<HeldToken>,
    /// The last stop made while a client was connected.
    stopped: Option<StoppedNote>,
    /// The token revoked last, until the user leaves the MCP server pane.
    revoked: Option<RevokedNote>,
    detect: Option<Ticket<AiCliDetection>>,
    detection: Option<AiCliDetection>,
    /// Why saving the CLI tools failed.
    cli_note: Option<String>,
    /// The proposal being opened for review.
    review: Option<(ProposalId, Ticket<McpReview>)>,
    /// Text to put on the clipboard this frame.
    copy: Option<String>,
    /// The handoff dialog, while it is open.
    pub(super) handoff: Option<super::ai_handoff::Handoff>,
}

/// The `kubecortex-mcp-bridge` program beside the app's own executable.
pub(super) fn bridge_path() -> PathBuf {
    let name = if cfg!(windows) {
        "kubecortex-mcp-bridge.exe"
    } else {
        "kubecortex-mcp-bridge"
    };
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

/// The placeholder the client config shows once the token is masked.
const NO_TOKEN: &str = "<token>";

impl Running {
    /// What Settings > AI tools shows this frame.
    pub(super) fn ai_data(&self) -> AiData {
        let socket = self.api.mcp_socket();
        let token = self
            .ai
            .shown
            .as_ref()
            .map_or(NO_TOKEN, |t| t.token.expose());
        let config = mcp_client_config(&bridge_path(), &socket, token);
        let contexts = match &self.contexts {
            Contexts::Loaded(list) => list
                .iter()
                .map(|c| AiContext {
                    id: c.id.clone(),
                    name: c.id.as_str().to_owned(),
                    protected: self.protected.contains(&c.id),
                })
                .collect(),
            Contexts::Loading(_) | Contexts::Failed(_) => Vec::new(),
        };
        let clients = self.api.mcp_clients();
        let clients_push = clients
            .iter()
            .filter(|c| self.api.mcp_channel_push(c.id))
            .map(|c| c.id)
            .collect();
        AiData {
            indicator: self.api.mcp_indicator(),
            socket,
            started: self.ai.started,
            clients,
            exposed: self.api.mcp_exposed(),
            contexts,
            activity: self.api.mcp_activity(),
            proposals: self.api.mcp_proposals(),
            tools: Api::mcp_tools(),
            shown: self.ai.shown.as_ref().map(|t| ShownToken {
                client: t.client,
                token: t.token.expose().to_owned(),
                at: t.at,
                made: t.made,
            }),
            config,
            stopped: self.ai.stopped.clone(),
            revoked: self.ai.revoked.clone(),
            cli_tools: self.api.ai_cli_tools(),
            detection: self.ai.detection.clone(),
            cli_note: self.ai.cli_note.clone(),
            bridge: bridge_path(),
            transport: Api::mcp_transport(),
            push: clients_push,
            started_by_agent: self.ai.mcp_started_by_agent,
        }
    }

    /// Carries out what the AI tools panes asked for.
    pub(super) fn apply_ai(&mut self, action: AiAction) {
        let now = self.clock.now();
        match action {
            AiAction::McpStart => self.start_mcp(now),
            AiAction::McpStop => self.stop_mcp(now),
            AiAction::McpRotate(client) => self.rotate_token(client, now),
            AiAction::McpAddClient(name) => self.add_client(&name, now),
            AiAction::McpRevoke(client) => self.revoke_client(client, now),
            AiAction::McpDisconnect(client) => {
                let name = self.client_name(client);
                self.api.mcp_disconnect(client);
                self.confirm.toast(
                    format!(
                        "{name} disconnected. Its token still works; rotate or revoke it to keep it out"
                    ),
                    now,
                );
            }
            AiAction::McpExpose(context, on) => self.api.mcp_set_exposed(&context, on),
            AiAction::McpCopyToken => {
                self.ai.copy = self.ai.shown.as_ref().map(|t| t.token.expose().to_owned());
            }
            AiAction::McpCopyConfig => {
                let token = self
                    .ai
                    .shown
                    .as_ref()
                    .map_or(NO_TOKEN, |t| t.token.expose());
                let config = mcp_client_config(&bridge_path(), &self.api.mcp_socket(), token);
                self.ai.copy = Some(config);
            }
            AiAction::McpCopySnippet(tool) => {
                let socket = self.api.mcp_socket();
                let held = self.ai.shown.as_ref().filter(|t| {
                    self.api
                        .mcp_clients()
                        .iter()
                        .any(|c| c.id == t.client && c.name == tool.key())
                });
                let placeholder = tool.placeholder();
                let token = held.map_or(placeholder.as_str(), |t| t.token.expose());
                self.ai.copy = Some(connect_snippet(tool, &bridge_path(), &socket, token));
            }
            AiAction::McpChannelPush(client, on) => {
                if let Err(error) = self.api.mcp_set_channel_push(client, on) {
                    self.confirm
                        .toast(format!("Channel push was not changed: {error}"), now);
                }
            }
            AiAction::McpReview(id) => self.review_mcp(id),
            AiAction::CliSave(index, tool) => {
                let mut tools = self.api.ai_cli_tools();
                match index.and_then(|i| tools.get_mut(i)) {
                    Some(slot) => *slot = tool,
                    None => tools.push(tool),
                }
                // What was found was for the old commands.
                self.ai.detection = None;
                self.ai.cli_note = self
                    .api
                    .set_ai_cli_tools(tools)
                    .err()
                    .map(|e| e.to_string());
            }
            AiAction::CliRemove(index) => {
                let mut tools = self.api.ai_cli_tools();
                self.ai.cli_note = if index < tools.len() {
                    tools.remove(index);
                    // What was found was for the old commands.
                    self.ai.detection = None;
                    self.api
                        .set_ai_cli_tools(tools)
                        .err()
                        .map(|e| e.to_string())
                } else {
                    Some("That tool is no longer in the list; nothing was changed.".to_owned())
                };
            }
            AiAction::CliDetect => self.ai.detect = Some(self.api.ai_cli_detect()),
        }
    }

    fn client_name(&self, client: McpClientId) -> String {
        self.api
            .mcp_clients()
            .into_iter()
            .find(|c| c.id == client)
            .map_or_else(|| "The client".to_owned(), |c| c.name)
    }

    /// Start (a user action only, rule D6).
    pub(super) fn start_mcp(&mut self, now: SystemTime) {
        let socket = self.api.mcp_socket();
        if let Ok(at) = self.api.mcp_start(&socket) {
            self.ai.started = Some(now);
            self.ai.stopped = None;
            self.ai.mcp_started_by_agent = None;
            self.confirm
                .toast(format!("MCP server listening on {}", at.display()), now);
        }
        // A failure is the indicator's Failed state, with the engine's reason.
    }

    /// Starts the server for the SRE agent's Send to AI, recording that the agent started it.
    /// The error is the engine's reason (the indicator then shows Failed with it).
    pub(super) fn start_mcp_for_agent(&mut self, now: SystemTime) -> Result<PathBuf, String> {
        let socket = self.api.mcp_socket();
        let at = self.api.mcp_start(&socket).map_err(|e| e.to_string())?;
        self.ai.started = Some(now);
        self.ai.stopped = None;
        self.ai.mcp_started_by_agent = Some(now);
        Ok(at)
    }

    /// Stop server: every connection closes and every waiting proposal expires; an open MCP
    /// confirmation closes. A stop while a client was connected leaves a note (mcp-17).
    pub(super) fn stop_mcp(&mut self, now: SystemTime) {
        let connected: Vec<String> = self
            .api
            .mcp_clients()
            .into_iter()
            .filter(|c| c.connections > 0)
            .map(|c| c.name)
            .collect();
        let cancelled: Vec<String> = self
            .api
            .mcp_proposals()
            .into_iter()
            .filter(|p| p.state.is_open())
            .map(|p| p.title)
            .collect();
        self.confirm.close_mcp(&self.api);
        self.ai.review = None;
        self.api.mcp_stop();
        self.ai.started = None;
        self.ai.mcp_started_by_agent = None;
        self.ai.shown = None;
        self.ai.stopped = (!connected.is_empty()).then_some(StoppedNote {
            at: now,
            clients: connected,
            cancelled,
        });
    }

    fn rotate_token(&mut self, client: McpClientId, now: SystemTime) {
        match self.api.mcp_rotate_token(client) {
            Ok(token) => {
                self.ai.shown = Some(HeldToken {
                    client,
                    token,
                    at: now,
                    made: TokenMade::Rotated,
                });
                self.ai.revoked = None;
            }
            Err(error) => self
                .confirm
                .toast(format!("The token was not rotated: {error}"), now),
        }
    }

    /// Create token (mcpaddgo): the engine checks the name again and makes the token, shown once.
    fn add_client(&mut self, name: &str, now: SystemTime) {
        match self.api.mcp_add_named_client(name) {
            Ok((client, token)) => {
                self.ai.shown = Some(HeldToken {
                    client,
                    token,
                    at: now,
                    made: TokenMade::Added,
                });
                self.ai.revoked = None;
            }
            Err(error) => self
                .confirm
                .toast(format!("The client was not added: {error}"), now),
        }
    }

    /// Revoke token (mcprevgo): an open confirmation of the client's proposal closes first,
    /// then the engine revokes; the client's token, if shown, goes with it.
    fn revoke_client(&mut self, client: McpClientId, now: SystemTime) {
        let of_client = |id: ProposalId| {
            self.api
                .mcp_proposals()
                .iter()
                .any(|p| p.id == id && p.client == client)
        };
        if self.confirm.mcp_open().is_some_and(of_client) {
            self.confirm.close_mcp(&self.api);
        }
        if self
            .ai
            .review
            .as_ref()
            .is_some_and(|(id, _)| of_client(*id))
        {
            self.ai.review = None;
        }
        match self.api.mcp_revoke_client(client) {
            Ok(revoked) => {
                if self.ai.shown.as_ref().is_some_and(|t| t.client == client) {
                    self.ai.shown = None;
                }
                self.confirm
                    .toast(format!("Token for {} revoked", revoked.name), now);
                self.ai.revoked = Some(RevokedNote {
                    at: now,
                    name: revoked.name,
                    disconnected: revoked.disconnected > 0,
                    cancelled: revoked.cancelled,
                });
            }
            Err(error) => self
                .confirm
                .toast(format!("The token was not revoked: {error}"), now),
        }
    }

    /// "Review and confirm": opens the proposal in the confirmation dialog, once the engine has
    /// prepared it for the open context.
    pub(super) fn review_mcp(&mut self, id: ProposalId) {
        let now = self.clock.now();
        let Some(current) = self.current.clone() else {
            let context = self
                .api
                .mcp_proposals()
                .into_iter()
                .find(|p| p.id == id)
                .map(|p| p.change.context().as_str().to_owned());
            if let Some(context) = context {
                self.confirm.toast(
                    format!("The proposal is for {context}. Switch to {context} to review it"),
                    now,
                );
            }
            return;
        };
        if self.confirm.is_open() || self.ai.review.is_some() {
            return;
        }
        self.ai.review = Some((id, self.api.review_mcp_proposal(id, &current)));
    }

    /// The first waiting proposal, newest first: the indicator's "1 proposal waiting".
    pub(super) fn review_first_waiting(&mut self) {
        let first = self
            .api
            .mcp_proposals()
            .into_iter()
            .find(|p| p.state.is_open())
            .map(|p| p.id);
        if let Some(id) = first {
            self.review_mcp(id);
        }
    }

    /// Opens Settings > AI tools > MCP server.
    pub(super) fn open_mcp_settings(&mut self) {
        self.open_settings();
        if let Some(screen) = self.w7.settings.as_mut() {
            screen.set_pane(Pane::Mcp);
        }
    }

    /// "Edit CLI tools": Settings > AI tools > CLI tools.
    pub(super) fn open_cli_settings(&mut self) {
        self.open_settings();
        if let Some(screen) = self.w7.settings.as_mut() {
            screen.set_pane(Pane::Cli);
        }
    }

    /// "Add a CLI tool" from the handoff dialog: the CLI tools pane with the form open.
    pub(super) fn add_cli_tool(&mut self) {
        self.open_settings();
        if let Some(screen) = self.w7.settings.as_mut() {
            screen.add_cli_tool();
        }
    }

    /// Run again on an AI tab whose tool ended: the same scoped kubeconfig, production checked
    /// again.
    pub(super) fn rerun_ai(&mut self, id: TabId, now: SystemTime) {
        let size = self.w5.dock.size();
        let api = &self.api;
        let mut refused = None;
        self.w5
            .dock
            .rerun_ai(id, now, |files| match api.rerun_ai_cli(files, size) {
                Ok(session) => Some(session),
                Err(error) => {
                    refused = Some(error.to_string());
                    None
                }
            });
        if let Some(reason) = refused {
            self.confirm.toast(format!("Not run again: {reason}"), now);
        }
    }

    /// What the status bar and the strip show of the MCP server.
    pub(super) fn mcp_view(&self) -> McpView {
        let (on, exposed, waiting) = match self.api.mcp_indicator() {
            McpIndicator::Listening {
                exposed, pending, ..
            } => (true, exposed, pending),
            McpIndicator::Off | McpIndicator::Failed { .. } => (false, 0, 0),
        };
        let connected = if on {
            self.api
                .mcp_clients()
                .into_iter()
                .filter(|c| c.connections > 0)
                .map(|c| (c.name, c.connected_since))
                .collect()
        } else {
            Vec::new()
        };
        McpView {
            on,
            connected,
            exposed,
            waiting,
            zone: self.zone,
            started_by_agent: if on {
                self.ai.mcp_started_by_agent
            } else {
                None
            },
        }
    }

    /// Once a frame: the indicator's press, the detection and review tickets, the clipboard, and
    /// the token that is masked once the MCP server pane is left.
    pub(super) fn ai_step(&mut self, ctx: &egui::Context) {
        let now = self.clock.now();
        match take_press(ctx) {
            Some(McpPress::Settings) => self.open_mcp_settings(),
            Some(McpPress::Stop) => self.stop_mcp(now),
            Some(McpPress::Review) => self.review_first_waiting(),
            None => {}
        }
        if let Some(ticket) = &mut self.ai.detect {
            match ticket.poll() {
                TicketPoll::Pending => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
                TicketPoll::Ready(found) => {
                    self.ai.detect = None;
                    self.ai.detection = Some(found);
                }
                TicketPoll::Lost => self.ai.detect = None,
            }
        }
        self.poll_review(ctx, now);
        if let Some(text) = self.ai.copy.take() {
            ctx.copy_text(text);
        }
        let on_mcp = self
            .w7
            .settings
            .as_ref()
            .is_some_and(|s| s.pane() == Pane::Mcp);
        if !on_mcp {
            self.ai.shown = None;
            self.ai.revoked = None;
        }
    }

    fn poll_review(&mut self, ctx: &egui::Context, now: SystemTime) {
        let Some((id, ticket)) = &mut self.ai.review else {
            return;
        };
        let id = *id;
        let review = match ticket.poll() {
            TicketPoll::Pending => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
                return;
            }
            TicketPoll::Ready(review) => review,
            TicketPoll::Lost => {
                self.ai.review = None;
                self.api.return_mcp_proposal(id);
                return;
            }
        };
        self.ai.review = None;
        match review {
            McpReview::Ready(plan) => {
                let proposal = self.api.mcp_proposals().into_iter().find(|p| p.id == id);
                let Some(proposal) = proposal else {
                    self.api.return_mcp_proposal(id);
                    return;
                };
                let at = format_hms(proposal.proposed_at, self.zone);
                if let Err(plan) = self.confirm.request_mcp(plan, &proposal, at) {
                    self.api.return_mcp_proposal(plan.proposal());
                    let why = if self.confirm.is_open() {
                        "Close the open dialog first; the proposal stays waiting"
                    } else {
                        // The mock draws only the cluster-action confirmation for a proposal.
                        "This kind of proposal is not reviewed here yet; it stays waiting"
                    };
                    self.confirm.toast(why.to_owned(), now);
                }
            }
            McpReview::WrongContext { proposal_context } => {
                let c = proposal_context.as_str();
                self.confirm.toast(
                    format!("The proposal is for {c}. Switch to {c} to review it"),
                    now,
                );
            }
            McpReview::Moved { reason } | McpReview::Refused { reason } => {
                self.confirm.toast(format!("Not opened: {reason}"), now);
            }
        }
    }
}
