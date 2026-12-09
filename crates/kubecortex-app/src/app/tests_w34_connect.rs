//! Settings > MCP server > Connect your AI tool through the whole app (Wave 34, slice C).
//!
//! provenance: the tools, the tab's place and its rows are `derived: mock NOTES SRE agent section`
//! (`mcpConnectTab`); the snippet runs the real bridge with `--socket` and `KUBECORTEX_MCP_TOKEN`
//! (`derived` from `kubecortex_api::mcp_bridge` and `mcp_client_config`; each tool's config format
//! is recalled, `pending`); the Claude Code note and channel push per client are `derived:
//! docs/plans/wave-35.md`. The clients are the engine's (`Api::mcp_clients`). No AI tool runs; the
//! socket is in the temp dir.

use super::*;
#[cfg(unix)]
use crate::screens::settings::connect::ConnectTool;

/// Opens MCP server on the Connect tab and waits for the tool picker.
#[cfg(unix)]
fn open_connect(h: &mut H) {
    running(h).open_mcp_settings();
    wait_until(h, "the tabs", |h| has_label(h, "Connect your AI tool"));
    h.get_by_label("Connect your AI tool").click();
    wait_until(h, "the picker", |h| has_label(h, "Setup for Claude Code"));
}

/// The snippet on show: the monospace text that runs the bridge.
#[cfg(unix)]
fn snippet(h: &H) -> String {
    h.query_all_by_label_contains("--socket")
        .filter_map(|n| {
            n.accesskit_node()
                .label()
                .or_else(|| n.accesskit_node().value())
        })
        .find(|t| t.contains("KUBECORTEX_MCP_TOKEN"))
        .expect("the snippet")
}

// derived: mock NOTES ("a copy-ready snippet that runs kubecortex-mcp-bridge with a per-client
// token placeholder") + kubecortex_api::mcp_client_config (bridge path, --socket <socket>, the
// token variable); no token exists until the user creates one.
#[cfg(unix)]
#[test]
fn every_tools_snippet_runs_the_bridge_on_the_servers_socket_with_a_placeholder() {
    let mut w = world("w34c-snippets", claude_settings(), false);
    let h = &mut w.h;
    open_connect(h);
    let bridge = crate::app::ai_tools::bridge_path();
    let socket = running(h).api.mcp_socket();
    assert_eq!(running(h).api.mcp_clients().len(), 0);
    for tool in ConnectTool::ALL {
        h.get_by_label(tool.label()).click();
        let title = format!("Setup for {}", tool.label());
        wait_until(h, "the tool's setup", |h| has_label(h, &title));
        let s = snippet(h);
        assert!(s.contains(&*bridge.to_string_lossy()), "{tool:?}: {s}");
        assert!(s.contains("--socket"), "{tool:?}: {s}");
        assert!(s.contains(&*socket.to_string_lossy()), "{tool:?}: {s}");
        assert!(s.contains(&tool.placeholder()), "{tool:?}: {s}");
        assert!(shown(h, &format!("Create a token for {}", tool.key())));
        assert!(shown(h, &format!("{}.", tool.place())));
    }
    assert_eq!(running(h).api.mcp_clients().len(), 0, "no token was made");
}

// derived: docs/plans/wave-35.md (the development flag server:<name>, interactive only, not under
// -p or the Agent SDK; never "delivered"); mock `mcpConnectTab` (other tools pick issues up when
// asked, or through the issue and issues prompts).
#[cfg(unix)]
#[test]
fn claude_code_gets_the_channel_note_and_other_tools_theirs() {
    let mut w = world("w34c-notes", claude_settings(), false);
    let h = &mut w.h;
    open_connect(h);
    assert!(shown(
        h,
        "Claude Code needs --dangerously-load-development-channels server:kubecortex in an \
         interactive session until a plugin is allowlisted. Channels are a research preview; \
         Claude Code does not acknowledge them, so the outbox says 'written', never 'delivered'. \
         A session already open has to reconnect after you turn this on. It does not work with \
         claude -p or the Agent SDK."
    ));
    h.get_by_label("Codex").click();
    wait_until(h, "Codex", |h| {
        has_label(
            h,
            "Codex picks sent issues up when you ask it (\"any KubeCortex issues?\"), or through \
             the server's issue and issues prompts where it shows them.",
        )
    });
    assert!(!shown(h, "--dangerously-load-development-channels"));
    // What it gets: the issue tools by name, from the engine's catalog.
    assert!(h.query_by_label("kubecortex_issues").is_some());
    assert!(h.query_by_label("kubecortex_issue").is_some());
}

// derived: mock action `mcpaddfor` (Create a token for <tool>), through the Access tokens flow:
// the token is shown once and masked when the pane is left (mock state mcp-04, Wave 27).
#[cfg(unix)]
#[test]
fn create_a_token_fills_it_in_once_and_masks_it_after() {
    let mut w = world("w34c-token", claude_settings(), false);
    let h = &mut w.h;
    open_connect(h);
    assert!(snippet(h).contains("<token for claude-code>"));
    press_ending(h, "Create a token for claude-code");
    wait_until(h, "the token", |h| {
        has_label(h, "The token is filled in above, shown once.")
    });
    let clients = running(h).api.mcp_clients();
    assert_eq!(clients.len(), 1);
    assert_eq!(clients[0].name, "claude-code");
    let filled = snippet(h);
    assert!(!filled.contains("<token for claude-code>"), "{filled}");
    // Leaving the pane masks it.
    running(h).open_sre_settings();
    wait_until(h, "the SRE pane", |h| {
        has_label(h, "Runs while the app is open.")
    });
    open_connect(h);
    assert!(snippet(h).contains("<token for claude-code>"));
    assert!(shown(
        h,
        "A token for claude-code was created earlier and is not shown again."
    ));
    assert!(shown(h, "New token for claude-code"));
    assert!(!shown(h, "Create a token for claude-code"));
}

// derived: docs/plans/wave-35.md ("Opt-in is per registered client ... Api::mcp_set_channel_push,
// default off"); the clients table is the engine's.
#[cfg(unix)]
#[test]
fn the_channel_push_toggle_on_a_client_row_goes_to_the_engine() {
    let mut w = world("w34c-push", claude_settings(), false);
    let h = &mut w.h;
    let (id, _token) = running(h).api.mcp_add_named_client("claude-code").unwrap();
    open_connect(h);
    wait_until(h, "the client row", |h| has_label(h, "0 calls this run"));
    assert!(shown(h, "Not connected"));
    assert!(!running(h).api.mcp_channel_push(id));
    press_level(h, "0 calls this run", "On");
    wait_until(h, "push on", |h| api_of(h).mcp_channel_push(id));
    press_level(h, "0 calls this run", "Off");
    wait_until(h, "push off", |h| !api_of(h).mcp_channel_push(id));
}

// derived: the slice C brief ("if not listening say 'The MCP server is not running: start it under
// Server' with the existing start action"); the socket is in the temp dir.
#[cfg(unix)]
#[test]
fn a_stopped_server_says_so_and_start_starts_it() {
    let mut w = world("w34c-start", claude_settings(), false);
    let h = &mut w.h;
    open_connect(h);
    assert!(shown(
        h,
        "The MCP server is not running: start it under Server."
    ));
    let start = h.get_by_label("Connect your AI tool").rect().bottom();
    h.get_all_by_label_contains("Start")
        .filter(|n| n.accesskit_node().role() == egui::accesskit::Role::Button)
        .filter(|n| n.rect().top() > start)
        .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .expect("Start on the tab")
        .click();
    wait_until(h, "listening", |h| {
        matches!(api_of(h).mcp_indicator(), McpIndicator::Listening { .. })
    });
    wait_until(h, "the line gone", |h| {
        !has_label(h, "The MCP server is not running")
    });
    running(h).api.mcp_stop();
}

// derived: kubecortex_api::mcp::transport (no transport without Unix sockets: `Unsupported` with
// the reason, rule A1): the tab says why instead of offering snippets that could not work.
#[cfg(not(unix))]
#[test]
fn without_unix_sockets_the_tab_says_why_and_offers_no_snippet() {
    let mut w = world("w34c-nounix", claude_settings(), false);
    let h = &mut w.h;
    running(h).open_mcp_settings();
    wait_until(h, "the tabs", |h| has_label(h, "Connect your AI tool"));
    h.get_by_label("Connect your AI tool").click();
    wait_until(h, "the reason", |h| {
        has_label(h, "No AI tool can connect on this system:")
    });
    assert!(!shown(h, "Setup for Claude Code"));
    assert!(!shown(h, "--socket"));
}

// derived: mock CSS `.set-body` (764 points at most): the seven tools, the snippet and the client
// rows wrap inside the column.
#[cfg(unix)]
#[test]
fn nothing_on_the_connect_tab_runs_past_its_column() {
    let mut w = world("w34c-width", claude_settings(), false);
    let h = &mut w.h;
    let _client = running(h).api.mcp_add_named_client("claude-code").unwrap();
    open_connect(h);
    frames(h, 3);
    let over = past_the_column(h, "Every AI tool below talks to KubeCortex AI");
    assert!(over.is_empty(), "{over:#?}");
    h.get_by_label("Other").click();
    wait_until(h, "Other", |h| has_label(h, "Setup for Other"));
    frames(h, 3);
    let over = past_the_column(h, "Every AI tool below talks to KubeCortex AI");
    assert!(over.is_empty(), "{over:#?}");
}
