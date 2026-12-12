# AI tools: MCP server and AI CLI handoff (engine half)

Owner decisions 2026-11-30: P6 and P7 are built (see `decisions.md`), and production
(protected) contexts are changed only through a pull request. This plan covers kubecortex-core and
kubecortex-api only. The kubecortex-app screens follow the mock (`design/mock`, wave10/mai-mock).

## MCP server (P6)

- **Off by default.** `Api::mcp_start(socket)` is called only on a user action, and
  `Api::mcp_stop` stops it. The status bar reads `Api::mcp_indicator()`, which is
  `Off`, `Listening { socket, connected, exposed, pending }` or `Failed`.
- **Transport.** The server listens on a Unix socket, by default
  `$XDG_RUNTIME_DIR/kubecortex/mcp.sock`. The directory is mode 0700 and the socket 0600. A peer
  whose uid is not the owner's is refused, and at most 16 connections are open. There is no
  TCP and no other address. A source test checks the `mcp/` sources for TCP. Windows answers
  `Unsupported`.
- **Bridge.** `kubecortex-mcp-bridge --socket PATH [--token-file PATH]` copies stdio to the socket.
  The token comes from `KUBECORTEX_MCP_TOKEN` or a 0600 file. It is never taken from the command
  line, where other users can see it in the process list.
- **Hello.** The first line on a connection is
  `{"lens_mcp_hello":1,"token":"..."}` (this design, not MCP). A wrong token gets one error
  with id null and the connection closes. All registered tokens are compared in constant
  time. A token never reaches logs, and its `Debug` prints `McpToken(redacted)`. Its memory is
  zeroed when it is dropped.
- **Protocol.** JSON-RPC 2.0, one message per line, written by hand with serde_json, with no
  new crate.
  - Methods: `initialize` (versions 2024-11-05 and 2025-03-26), `ping`, `tools/list`,
    `tools/call` and `notifications/cancelled`.
  - A batch is answered with an array. A notification gets no answer.
  - Error codes: -32700, -32600, -32601, -32602, -32603, -32002 (not initialized) and -32000
    (rate limited).
- **Clients.**
  - `mcp_add_client(name)` returns the token once.
  - Other calls: `mcp_clients`, `mcp_disconnect` and `mcp_remove_client`.
  - The activity log is capped at 500 entries (`mcp_activity`).
  - Each client may make 120 calls a minute.
  - Each client may have 20 proposals open, and a proposal lasts 15 minutes.
- **Exposure.** `mcp_set_exposed(context, bool)` exposes contexts one by one. A call that names
  a context the user did not expose is refused before anything is read. Unexposing a context
  expires the proposals made on it.
- **Reads.** Clients get every assistant read and every screen read: kinds, detail, YAML, Helm,
  Argo CD, Flux, Rollouts, Gateway, admission and twin findings.
  - `Unsupported` stays `Unsupported`.
  - Secrets give key names only. YAML is masked, a Secret's YAML is refused, and Helm values,
    manifests and notes are never sent.
  - Pod logs follow the assistant's "logs to model" setting.
  - Results are capped at 64 KiB, and a capped result is marked partial.
- **Proposals (A4, A10).**
  1. A `propose_*` tool parses its arguments and records a proposal with origin
     `MCP client <name>`. It returns `{"result":"proposed","proposal":id,"status":"pending"}`
     at once.
  2. The client polls `proposal_status`. The states are pending, in_review, confirmed,
     declined, expired and pull_request_draft.
  3. The user opens the proposal in the app with `review_mcp_proposal(id, current_context)`.
     That makes the same plan a click makes, through the `prepare_*_from` paths, with the
     origin set.
  4. The user confirms with `confirm_mcp(plan, confirmation)`, which uses the same confirm
     call a click uses.
  5. Nothing is written before step 4.
- **Production is PR-only.** A proposal on a protected context is recorded as
  `McpProposalState::PullRequestDraft { draft: PullRequestDraft { target, change, reason } }`.
  The client gets `"result":"pull_request_draft"`.
  - Review refuses a draft.
  - `confirm_mcp` checks the live flag, so a context marked production after review still
    never runs: the answer is `Cancelled` and the proposal becomes a draft.
  - The draft is data only. There is no Git host client and no PR creation (owner decision
    2026-12-12): production changes end prepared for Git, and the delivery tool applies them
    after a merge.
  - "Production" is the existing protected flag: `clusters.protected` or `set_protected`.

## AI CLI handoff (P7)

- **Settings and detection.** The user's tools are kept as
  `AiCliTool { name, command: Vec<String> }`, with the placeholders `{prompt}`, `{context}`,
  `{kubeconfig}` and `{mcp_config}`. An argument holding `{mcp_config}` is dropped when there
  is no config. Installed tools are detected only by checking that the program is on PATH and
  has the execute bit (`Api::ai_cli_installed`). Nothing is run or downloaded.
- **`open_ai_cli(request, size)`.**
  - It builds a kubeconfig that holds only the chosen context, with relative paths made
    absolute. The file is mode 0600 and created new.
  - An optional MCP client config (`mcpServers.kubecortex`, pointing at the bridge) is written
    the same way.
  - The tool is launched through the dock's local terminal path, with `KUBECONFIG` set to the
    scoped file only.
  - Both files are removed when the session ends.
- **Production.** It is **not offered on a production context**:
  `AiCliError::Unsupported { reason }`. The CLI acts with the user's own rights, outside A4
  and A10, so the app cannot hold it to pull-request-only.
- **Starter prompt.** `ai_cli_starter(object)` builds it from the object's status, events and
  problems, using the assistant's masked reads. It has no Secret data and is marked as data,
  not instructions.
- **Errors.** `CommandNotFound`, `ToolExited` (from `ai_cli_ended`), `NoContext`,
  `Kubeconfig`, `Io`, `McpNotRunning` and `Unsupported`.

## Pending

- MCP wire facts (`initialize` shape, `tools/list`, the `content` and `isError` envelope,
  `notifications/cancelled`) were recalled from MCP 2025-03-26 without network. They are
  pending a re-read of the specification and a session against a real client.
- The `mcpServers` client config layout is recalled from client docs and is pending in the
  same way.
- No Git host client turns a `PullRequestDraft` into a pull request (owner decision 2026-12-12:
  no pull-request flow; the change ends prepared for Git).
- kubecortex-app screens: the settings pane, the proposal review card, the status-bar indicator and
  the AI CLI launcher.
