//! Settings > AI tools > MCP server, Access tokens (mock `mcpAddForm` and `openMcpRevoke`): add a
//! standalone client by name, shown its token once, and revoke a client's token. Both are user
//! actions, recorded in the MCP activity log by the client's name, never with the token (rule D7).

use super::Api;
use crate::mcp::state::locked;
use crate::mcp::{McpError, McpToken, check_mcp_client_name};
use kubecortex_core::{McpActivity, McpCallResult, McpClientId};

/// What revoking a client's token did, for the notice that reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpRevoked {
    /// The client whose token was revoked; it is gone.
    pub client: McpClientId,
    /// Its name.
    pub name: String,
    /// How many of its connections were closed (each told "token revoked").
    pub disconnected: usize,
    /// The titles of its waiting proposals, which were cancelled. Nothing of them ran.
    pub cancelled: Vec<String>,
}

/// What a client still connected when its token is revoked is told before it is closed.
const TOKEN_REVOKED: &str = "token revoked";

impl Api {
    /// Adds a client the user names in Settings and makes its token, shown to the user once (for
    /// the client's config) and kept only in memory. Recorded in the activity log as
    /// `token.create`.
    ///
    /// The name is checked with [`check_mcp_client_name`] against every client's name, under the
    /// lock that adds it. An AI CLI tab's own client is added with [`Api::mcp_add_client`]
    /// instead, which takes the tab's title as it is.
    ///
    /// # Errors
    ///
    /// [`McpError::EmptyName`], [`McpError::BadName`] or [`McpError::NameTaken`] for the name,
    /// checked before a token is made; [`McpError::Token`] when no random token can be made.
    pub fn mcp_add_named_client(&self, name: &str) -> Result<(McpClientId, McpToken), McpError> {
        // Checked before a token is made, so a refused name says why on every platform; checked
        // again under the lock that adds it.
        let in_use: Vec<String> = self.mcp_clients().into_iter().map(|c| c.name).collect();
        check_mcp_client_name(name, &in_use)?;
        let token = McpToken::generate()?;
        let now = self.clock.now();
        let core = &self.mcp.core;
        let (id, name) = core.add_named_client(name, token.duplicate(), now)?;
        core.record(McpActivity {
            at: now,
            client: id,
            target: format!("token {name}"),
            client_name: name,
            tool: "token.create".to_owned(),
            result: McpCallResult::TokenCreated,
        });
        (self.repaint)();
        Ok((id, token))
    }

    /// Revokes a client's token: it stops working at once and is deleted with the client. Its
    /// connections are told "token revoked" and closed, and its waiting proposals are cancelled
    /// (they expire; nothing of them runs). Recorded in the activity log as `token.revoke`.
    ///
    /// # Errors
    ///
    /// [`McpError::UnknownClient`] when no client has that id.
    pub fn mcp_revoke_client(&self, client: McpClientId) -> Result<McpRevoked, McpError> {
        let core = &self.mcp.core;
        let name = core.client_name(client).ok_or(McpError::UnknownClient)?;
        let now = self.clock.now();
        let disconnected = locked(&core.connections)
            .values()
            .filter(|c| c.client == client)
            .count();
        let cancelled = {
            let mut registry = locked(&core.registry);
            registry.refresh(now, |c| self.gate.epoch(c));
            registry
                .list()
                .into_iter()
                .filter(|p| p.client == client && p.state.is_open())
                .map(|p| p.title)
                .collect()
        };
        core.disconnect_saying(Some(client), Some(TOKEN_REVOKED));
        if !core.remove_client(client, "the client's token was revoked") {
            (self.repaint)();
            return Err(McpError::UnknownClient);
        }
        core.record(McpActivity {
            at: now,
            client,
            client_name: name.clone(),
            tool: "token.revoke".to_owned(),
            target: format!("token {name}"),
            result: McpCallResult::TokenRevoked {
                disconnected: disconnected > 0,
            },
        });
        tracing::info!(client = client.0, "mcp token revoked");
        (self.repaint)();
        Ok(McpRevoked {
            client,
            name,
            disconnected,
            cancelled,
        })
    }
}
