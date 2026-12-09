//! Settings > MCP server > Connect your AI tool, the words and snippets (Wave 34, slice C): the
//! tool picker's tools, a copy-ready snippet per tool that runs the real bridge, and the plain
//! notes. Pure functions, so the tests check every tool without drawing.
//!
//! The snippet runs `kubecortex-mcp-bridge` with `--socket <the server's socket>` and the token in
//! `KUBECORTEX_MCP_TOKEN`, as `kubecortex_api::mcp_client_config` does: the mock's "the bridge finds
//! the server by itself" is not what the bridge does (it is given `--socket`), so it is not said.
//!
//! provenance: derived: `design/mock/index.html` `mcpConnectSnippet` and `mcpConnectTab`
//! (2026-12-09) for the tools, their order and where each snippet goes; the per-tool config
//! formats are recalled, not re-read from each tool's documentation: `pending`.

use kubecortex_api::TransportUnsupported;
use kubecortex_api::mcp_bridge::TOKEN_ENV;
use std::fmt::Write as _;
use std::path::Path;

/// The name the snippets register the server under (the `mcpServers` key, `claude mcp add`'s
/// name), and so the `server:<name>` of Claude Code's channel flag.
pub(crate) const SERVER_NAME: &str = "kubecortex";

/// The tools of the picker, in the mock's order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ConnectTool {
    #[default]
    ClaudeCode,
    ClaudeDesktop,
    Codex,
    Cursor,
    VsCode,
    Gemini,
    Other,
}

impl ConnectTool {
    /// Every tool, in the picker's order.
    pub(crate) const ALL: [Self; 7] = [
        Self::ClaudeCode,
        Self::ClaudeDesktop,
        Self::Codex,
        Self::Cursor,
        Self::VsCode,
        Self::Gemini,
        Self::Other,
    ];

    /// The picker's words.
    pub(crate) fn label(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::ClaudeDesktop => "Claude Desktop",
            Self::Codex => "Codex",
            Self::Cursor => "Cursor",
            Self::VsCode => "VS Code",
            Self::Gemini => "Gemini CLI",
            Self::Other => "Other",
        }
    }

    /// The key: the client name its token is created under, and the placeholder's words.
    pub(crate) fn key(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::ClaudeDesktop => "claude-desktop",
            Self::Codex => "codex",
            Self::Cursor => "cursor",
            Self::VsCode => "vscode",
            Self::Gemini => "gemini",
            Self::Other => "other",
        }
    }

    /// Where the snippet goes, for the row's hint.
    pub(crate) fn place(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Run once in a terminal",
            Self::ClaudeDesktop => "In Claude Desktop's config file, claude_desktop_config.json",
            Self::Codex => "In ~/.codex/config.toml",
            Self::Cursor => "In .cursor/mcp.json (one project) or ~/.cursor/mcp.json (all)",
            Self::VsCode => "In .vscode/mcp.json",
            Self::Gemini => "In ~/.gemini/settings.json",
            Self::Other => "Any MCP client that starts a local program (stdio)",
        }
    }

    /// The placeholder the snippet holds until a token is created: `<token for claude-code>`.
    pub(crate) fn placeholder(self) -> String {
        format!("<token for {}>", self.key())
    }
}

/// A JSON string literal of `text` (quotes, backslashes and control characters escaped).
fn json_str(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => {
                _ = write!(out, "\\u{:04x}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// A TOML basic string of `text`. TOML's basic strings escape like JSON's.
fn toml_str(text: &str) -> String {
    json_str(text)
}

/// `text` as one shell word: as it is when it holds only safe characters, else in single quotes.
fn shell_word(text: &str) -> String {
    let safe = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+:=@,%".contains(c));
    if safe {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', r"'\''"))
    }
}

/// The JSON object of one stdio server: command, args and env, indented by `pad` spaces, with
/// `extra` lines first (VS Code's `"type": "stdio"`).
fn server_json(bridge: &str, socket: &str, token: &str, pad: usize, extra: &[&str]) -> String {
    let p = " ".repeat(pad);
    let mut lines: Vec<String> = extra.iter().map(|e| format!("{p}  {e}")).collect();
    lines.push(format!("{p}  \"command\": {},", json_str(bridge)));
    lines.push(format!(
        "{p}  \"args\": [{}, {}],",
        json_str("--socket"),
        json_str(socket)
    ));
    lines.push(format!(
        "{p}  \"env\": {{ {}: {} }}",
        json_str(TOKEN_ENV),
        json_str(token)
    ));
    format!("{{\n{}\n{p}}}", lines.join("\n"))
}

/// The copy-ready snippet for `tool`: it runs the bridge at `bridge` with `--socket <socket>` and
/// `token` in `KUBECORTEX_MCP_TOKEN` (a placeholder until the user creates a token).
pub(crate) fn connect_snippet(
    tool: ConnectTool,
    bridge: &Path,
    socket: &Path,
    token: &str,
) -> String {
    let bridge = bridge.to_string_lossy();
    let socket = socket.to_string_lossy();
    match tool {
        ConnectTool::ClaudeCode => format!(
            "claude mcp add {SERVER_NAME} -e {TOKEN_ENV}={} -- {} --socket {}",
            shell_word(token),
            shell_word(&bridge),
            shell_word(&socket)
        ),
        ConnectTool::Codex => format!(
            "[mcp_servers.{SERVER_NAME}]\ncommand = {}\nargs = [{}, {}]\nenv = {{ {TOKEN_ENV} = {} }}",
            toml_str(&bridge),
            toml_str("--socket"),
            toml_str(&socket),
            toml_str(token)
        ),
        ConnectTool::VsCode => format!(
            "{{\n  \"servers\": {{\n    {}: {}\n  }}\n}}",
            json_str(SERVER_NAME),
            server_json(&bridge, &socket, token, 4, &["\"type\": \"stdio\","])
        ),
        ConnectTool::ClaudeDesktop
        | ConnectTool::Cursor
        | ConnectTool::Gemini
        | ConnectTool::Other => format!(
            "{{\n  \"mcpServers\": {{\n    {}: {}\n  }}\n}}",
            json_str(SERVER_NAME),
            server_json(&bridge, &socket, token, 4, &[])
        ),
    }
}

/// The note under the snippet: Claude Code's channel push, or how any other tool picks sent
/// issues up.
///
/// provenance: derived: `docs/plans/wave-35.md` "What the channels docs say" (the development
/// flag `server:<name>`, interactive only, ignored under `-p` and the Agent SDK; no
/// acknowledgement, so never "delivered"; the capability is declared to sessions that start after
/// push is turned on).
pub(crate) fn tool_note(tool: ConnectTool) -> String {
    match tool {
        ConnectTool::ClaudeCode => format!(
            "Claude Code needs --dangerously-load-development-channels server:{SERVER_NAME} in an \
             interactive session until a plugin is allowlisted. Channels are a research preview; \
             Claude Code does not acknowledge them, so the outbox says 'written', never \
             'delivered'. A session already open has to reconnect after you turn this on. It does \
             not work with claude -p or the Agent SDK."
        ),
        ConnectTool::ClaudeDesktop
        | ConnectTool::Codex
        | ConnectTool::Cursor
        | ConnectTool::VsCode
        | ConnectTool::Gemini
        | ConnectTool::Other => format!(
            "{} picks sent issues up when you ask it (\"any KubeCortex issues?\"), or through the \
             server's issue and issues prompts where it shows them.",
            tool.label()
        ),
    }
}

/// Why the tab offers no snippets on this platform: the engine's reason (rule A1).
pub(crate) fn unsupported_words(why: &TransportUnsupported) -> String {
    format!(
        "No AI tool can connect on this system: {}. Nothing here would work, so no setup is shown.",
        why.reason
    )
}

#[cfg(test)]
#[path = "connect_tests.rs"]
mod tests;
