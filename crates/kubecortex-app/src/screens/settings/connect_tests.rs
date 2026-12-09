//! The Connect snippets and notes.
//!
//! provenance: the bridge's arguments and variable are `derived` from the bridge itself
//! (`kubecortex_api::mcp_bridge`: usage `--socket PATH`, token in `KUBECORTEX_MCP_TOKEN`) and the
//! engine's own client config (`kubecortex_api::mcp_client_config`); the tools and where each
//! snippet goes are `derived: mock NOTES SRE agent section` (`mcpConnectSnippet`); each tool's
//! config format (Claude Code's `claude mcp add -e ... --`, `mcpServers`, Codex's
//! `[mcp_servers.<name>]`, VS Code's `servers` with `type: stdio`) is recalled, not re-read:
//! `pending`. The Claude Code note is `derived: docs/plans/wave-35.md` (channels table, read
//! 2026-12-09).

use super::*;
use kubecortex_api::McpTransport;
use std::path::PathBuf;

/// A fictional install with a space in the path, so quoting is exercised.
fn bridge() -> PathBuf {
    PathBuf::from("/opt/Example Apps/kubecortex/kubecortex-mcp-bridge")
}

fn socket() -> PathBuf {
    PathBuf::from("/run/user/1000/kubecortex/mcp.sock")
}

#[test]
fn every_tools_snippet_runs_the_real_bridge_with_its_socket_and_the_placeholder() {
    // A real token would be 40-odd random characters; none is made here, and none may appear.
    for tool in ConnectTool::ALL {
        let placeholder = tool.placeholder();
        let s = connect_snippet(tool, &bridge(), &socket(), &placeholder);
        assert!(
            s.contains("/opt/Example Apps/kubecortex/kubecortex-mcp-bridge"),
            "{tool:?}: {s}"
        );
        assert!(s.contains("--socket"), "{tool:?}: {s}");
        assert!(
            s.contains("/run/user/1000/kubecortex/mcp.sock"),
            "{tool:?}: {s}"
        );
        assert!(s.contains("KUBECORTEX_MCP_TOKEN"), "{tool:?}: {s}");
        assert!(
            s.contains(&format!("<token for {}>", tool.key())),
            "{tool:?}: {s}"
        );
        assert!(
            s.contains("kubecortex"),
            "{tool:?}: registers the server name"
        );
    }
}

#[test]
fn the_json_snippets_are_the_engines_client_config_shape() {
    // derived: kubecortex_api::mcp_client_config writes mcpServers.kubecortex with command, args
    // ["--socket", <socket>] and env {KUBECORTEX_MCP_TOKEN: <token>}; the Claude Desktop, Cursor,
    // Gemini and Other snippets carry the same keys (pretty printed).
    let s = connect_snippet(
        ConnectTool::ClaudeDesktop,
        &bridge(),
        &socket(),
        "<token for claude-desktop>",
    );
    let expected = "{\n  \"mcpServers\": {\n    \"kubecortex\": {\n      \"command\": \
                    \"/opt/Example Apps/kubecortex/kubecortex-mcp-bridge\",\n      \"args\": \
                    [\"--socket\", \"/run/user/1000/kubecortex/mcp.sock\"],\n      \"env\": { \
                    \"KUBECORTEX_MCP_TOKEN\": \"<token for claude-desktop>\" }\n    }\n  }\n}";
    assert_eq!(s, expected);
    for tool in [ConnectTool::Cursor, ConnectTool::Gemini, ConnectTool::Other] {
        let s = connect_snippet(tool, &bridge(), &socket(), "T");
        assert!(
            s.starts_with("{\n  \"mcpServers\": {\n    \"kubecortex\": {"),
            "{s}"
        );
    }
}

#[test]
fn claude_code_codex_and_vs_code_use_their_own_formats() {
    // pending: each format recalled (claude mcp add NAME -e VAR=VALUE -- COMMAND ARGS; Codex
    // [mcp_servers.NAME] with command, args, env; VS Code "servers" with "type": "stdio").
    let cc = connect_snippet(
        ConnectTool::ClaudeCode,
        &bridge(),
        &socket(),
        "<token for claude-code>",
    );
    assert_eq!(
        cc,
        "claude mcp add kubecortex -e KUBECORTEX_MCP_TOKEN='<token for claude-code>' -- \
         '/opt/Example Apps/kubecortex/kubecortex-mcp-bridge' --socket \
         /run/user/1000/kubecortex/mcp.sock"
    );
    let codex = connect_snippet(
        ConnectTool::Codex,
        &bridge(),
        &socket(),
        "<token for codex>",
    );
    assert_eq!(
        codex,
        "[mcp_servers.kubecortex]\ncommand = \"/opt/Example Apps/kubecortex/kubecortex-mcp-bridge\"\n\
         args = [\"--socket\", \"/run/user/1000/kubecortex/mcp.sock\"]\nenv = { \
         KUBECORTEX_MCP_TOKEN = \"<token for codex>\" }"
    );
    let vs = connect_snippet(
        ConnectTool::VsCode,
        &bridge(),
        &socket(),
        "<token for vscode>",
    );
    assert!(
        vs.starts_with("{\n  \"servers\": {\n    \"kubecortex\": {\n      \"type\": \"stdio\","),
        "{vs}"
    );
    assert!(!vs.contains("mcpServers"));
}

#[test]
fn quotes_in_a_path_are_escaped_in_every_format() {
    let odd = PathBuf::from("/tmp/it's \"here\"/kubecortex-mcp-bridge");
    let cc = connect_snippet(ConnectTool::ClaudeCode, &odd, &socket(), "x");
    assert!(
        cc.contains(r#"'/tmp/it'\''s "here"/kubecortex-mcp-bridge'"#),
        "{cc}"
    );
    let json = connect_snippet(ConnectTool::Other, &odd, &socket(), "x");
    assert!(
        json.contains(r#""/tmp/it's \"here\"/kubecortex-mcp-bridge""#),
        "{json}"
    );
}

#[test]
fn the_claude_code_note_names_the_flag_and_never_claims_delivery() {
    // derived: docs/plans/wave-35.md: "A bare .mcp.json server or own plugin needs
    // --dangerously-load-development-channels server:<name>"; "the flag is ignored under -p and
    // the Agent SDK"; "Claude Code does not acknowledge"; a session already open reconnects.
    let note = tool_note(ConnectTool::ClaudeCode);
    assert_eq!(
        note,
        "Claude Code needs --dangerously-load-development-channels server:kubecortex in an \
         interactive session until a plugin is allowlisted. Channels are a research preview; \
         Claude Code does not acknowledge them, so the outbox says 'written', never 'delivered'. \
         A session already open has to reconnect after you turn this on. It does not work with \
         claude -p or the Agent SDK."
    );
    assert_eq!(
        tool_note(ConnectTool::Cursor),
        "Cursor picks sent issues up when you ask it (\"any KubeCortex issues?\"), or through the \
         server's issue and issues prompts where it shows them."
    );
}

#[test]
fn windows_gets_the_engines_reason_instead_of_snippets() {
    // derived: kubecortex_api::mcp::transport: a platform without Unix sockets has no transport,
    // `TransportUnsupported` with the reason; the tab says it in one line (rule A1). The error is
    // constructed with fictional words: the function adds only its frame.
    let why = TransportUnsupported {
        reason: "fictional: this system has no Unix sockets",
    };
    assert_eq!(
        unsupported_words(&why),
        "No AI tool can connect on this system: fictional: this system has no Unix sockets. \
         Nothing here would work, so no setup is shown."
    );
    if cfg!(unix) {
        assert_eq!(
            kubecortex_api::Api::mcp_transport(),
            Ok(McpTransport::UnixSocket)
        );
    }
}
