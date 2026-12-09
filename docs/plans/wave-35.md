# Wave 35: channel push and the Windows transport — Implementation Plan

> Written against the code at `7f20d32` (Wave 32 outbox, Wave 36 merged). Spec:
> `docs/plans/2026-12-09-sre-agent-design.md` section 5 ("Push where the tool supports it") and
> wave table row 35; `docs/plans/wave-32.md` (the outbox, sent and picked-up marks).

**Goal:** an issue the user sends ("Send to AI") can be pushed into a running Claude Code session as a
`notifications/claude/channel` event, opt-in, masked, never claiming a delivery the protocol does not
confirm; and the MCP transport on Windows is an honest `Unsupported { reason }` with a test.

## What the channels docs say (read 2026-12-09)

Sources: `https://code.claude.com/docs/en/channels-reference`, `https://code.claude.com/docs/en/channels`,
and the "Push messages with channels" section of `https://code.claude.com/docs/en/mcp`. Research preview.

| Point | Docs (summarised, not quoted) | Status |
|---|---|---|
| Capability | `capabilities.experimental['claude/channel'] = {}` in the server's `initialize` result; presence registers the listener | read |
| Event | method `notifications/claude/channel`, params `content: string` (the body of the `<channel>` tag) and optional `meta: Record<string,string>`; each meta entry becomes a tag attribute; keys are letters, digits and underscores only, others are silently dropped; `source` is set from the server's configured name | read |
| Delivery | Claude Code does **not** acknowledge; the notify call resolves when written to the transport. If the session did not load the server as a channel, or org policy blocks it, events are dropped silently with no error. Delivery confirmation only through the server's own state plus a tool Claude calls | read |
| Opt-in | The server must be named in `--channels` for the session. `--channels` accepts only allowlisted plugins (default: Anthropic's list; Team/Enterprise `allowedChannelPlugins` replaces it). A bare `.mcp.json` server or own plugin needs `--dangerously-load-development-channels server:<name>` (or `plugin:<name>@<marketplace>`), with a confirmation dialog; the flag is ignored under `-p` and the Agent SDK. Neither flag is in `claude --help` | read |
| Org and auth | `channelsEnabled` org policy applies even to the dev flag (Team/Enterprise: blocked until an Owner enables it). Needs claude.ai or Console auth; not on Bedrock, Vertex-style or Foundry. | read |
| Queueing | Events arrive only while the session is open; several arriving while Claude is busy are delivered together on the next turn | read |
| Protocol | On the v2 MCP client runtime, Claude Code does not register a channel server that negotiates MCP revision 2026-07-28 (`/channels`, "Restrict which channel plugins can run"; `/mcp` repeats it, read through a summary). This server speaks only 2024-11-05 and 2025-03-26 and never offers the newer one | read |
| Reply tool, `claude/channel/permission` | Two-way channels and permission relay exist. **Not built here**: this channel is one-way, and relay would let a channel answer tool approvals | decision |
| Size limits | None documented for `content`. The 3,500 code-point figure is for permission relay only | read; **pending**: the real limit |
| Transport | Claude Code spawns the channel server as a subprocess over stdio. Our bridge (`kubecortex-mcp-bridge`) is that stdio process and relays lines both ways, so a server-initiated line reaches Claude Code unchanged | read + code |

### Differences from the design's assumptions

1. The design says "needs `--channels`, and until ... allowlist ... the development flag". Confirmed, plus: the
   dev flag is interactive-only (ignored under `-p`/SDK), org `channelsEnabled` still applies to it, and Anthropic
   auth is required. Users who run `claude -p` or the Agent SDK get nothing, with no error anywhere.
2. The design's wave row says "delivered". **The protocol cannot confirm delivery**, nor "not supported by the
   client": a session without the flag looks identical to one with it. The outbox therefore never says
   "delivered". It says what the app knows: handed to the bridge's connection at T, unacknowledged. The only
   evidence of receipt is the existing picked-up mark (Claude called `kubecortex_issue`).
3. The capability name is the design's: `experimental['claude/channel']`.

### Not confirmed (marked `pending` in the tests that touch them)

- Whether a server may send `notifications/claude/channel` before the client's `notifications/initialized`
  (we send only after `initialize` has been answered; the MCP lifecycle rule is recalled, not re-read).
- How Claude Code escapes `meta` attribute values. We send one fixed word (the severity).
- Claude Code's `clientInfo.name`. Nothing documents it, so the app does not infer channel support from it.
- The `content` size limit.
- How Claude Code asks a stdio server for 2026-07-28 (the `/mcp` page says it asks by default on v2; not read in
  full). Only our side is pinned: we never offer it. Whether `MCP_PROTOCOL_NEGOTIATION` matters for a bridge
  is `pending`.

## Findings from reading the code

1. `Session::run` has only request/response arms; there is no server-initiated write path. A push needs a
   per-connection channel into the session task and one more `select!` arm. An enqueue is not a write, so the
   outcome is recorded from the actual `send()` result, not from the enqueue.
2. `IssueBook::send` (the outbox mark) is called in tests, and the next line a test reads must be a response.
   Pushing is therefore **not** hooked into `send`; a new explicit `Api::mcp_push_issue` does it, and the UI
   calls it after "Send to AI". (No UI in this wave: mock-first rule.)
3. The bridge copies lines both ways, so it needs no change for a push. A test pins that.
4. Windows: `mcp_listen` is `Unsupported` today. Proof that a named pipe is not doable inside this wave's rules:
   - Tokens: `random_bytes` reads `/dev/urandom`; on other platforms `TokenError::Unsupported`. There is no
     `getrandom`/`rand` dependency, and std has no CSPRNG. No token means no authenticated client.
   - Pipe access (the `unsafe fn` is checked in tokio's source; what the default DACL allows, and the squatting
     risk below, are recalled from Windows documentation and not verified here; the decision stands on the
     two checked reasons alone): a named pipe's security attributes are set through tokio's
     `ServerOptions::create_with_security_attributes_raw`, which is `unsafe fn` (tokio 1.53.1,
     `net/windows/named_pipe.rs`). The default DACL is not "this user only", so there is no equivalent of the
     0700 directory plus the `peer_cred` uid check, and a squatter could create the pipe name first and receive
     the bridge's hello token (rule D7). `unsafe` is forbidden.
   - The bridge is std-only and its token-file mode check is Unix-only; a Windows bridge would need an ACL check
     it cannot make.
   - Nothing of it can be built or run here (no msvc target).
   So the transport choice becomes a pure function of a platform enum returning `Unsupported { reason }`, used at
   every place the transport is chosen (`Api::mcp_start`, the bridge's `run`, `McpError::Unsupported`'s and
   `BridgeError::Unsupported`'s text, and a public `Api::mcp_transport()` the UI reads), tested on Linux for all
   platforms.

## Design

- **Opt-in is per registered client**, in the app: `Api::mcp_set_channel_push(client, on)`, default off, not
  persisted (clients themselves are not persisted). The user also has to start Claude Code with the channel flag;
  both are needed and the outbox says which one the app can see.
- The `initialize` result declares `experimental['claude/channel']` **only** for a client with push on, and the
  `instructions` then also say what a `<channel>` event is. A client with push off sees today's result exactly.
- `Connection` gets a sender for push jobs and an `Arc<AtomicBool>` set at `initialize` when the capability was
  declared, so `Api` can tell a session that started before the switch (it did not declare) from one that did.
- `Api::mcp_push_issue(&IssueId) -> ChannelPush` re-checks and records:

  | Outcome | When |
  |---|---|
  | `Unsupported { reason }` | this platform has no MCP server (transport function) |
  | `Withheld { reason }` | issue not in the outbox, context not exposed, or the app is locked |
  | `Off { reason }` | no client has push on, or the client's open sessions started before it was turned on |
  | `NoSession` | push on, but no session is connected; the issue stays in the outbox and is read on ask |
  | `Queued` | handed to a session task, write not yet seen (never persisted) |
  | `Written { client, at }` | the line was written to the app's connection with that client's bridge; **Claude Code does not acknowledge** |
  | `Failed { reason }` | the write or hand-over failed |

  There is no `Delivered` and no "not supported by the client": the protocol cannot tell (difference 2).
  Precedence on several sessions (`ChannelPush::rank`): `Written`, then `Failed`, then a refusal, then `Queued`
  (which says only that a session was asked, so whatever the session saw replaces it).
- The session task re-checks at emit time (issue still sent, context still exposed, app unlocked, client's switch
  still on, session initialized), builds the notification from `handoff_text` (masked, Wave 32) plus an
  `Issue id:` line through the same masking, and writes an activity line (tool `notifications/claude/channel`).
- Event shape: `params.content` = the masked handoff and the id line; `params.meta` = `severity` (a fixed word)
  only: meta is not masked and its attribute escaping is undocumented, so no names go there.
- `SentMark.push: ChannelPush` with `#[serde(skip)]`: the state is about this run's connections; a restart shows
  "not pushed this run" (`None`), never an old claim.

## Tasks (TDD: failing test first)

1. `kubecortex_api::mcp::transport`: `Platform`, `Transport`, `TransportUnsupported`, `support(Platform)`;
   wire into `mcp_listen`/`bridge::run` messages. Tests for all three platforms; the existing
   `cfg(not(unix))` tests are strengthened, not changed.
2. Core: `ChannelPush` and `SentMark.push`; book `record_push` with the precedence; test that an old
   persisted `SentMark` (no `push`) reads.
3. Channel module: capability and instructions on `initialize` (only when on); the notification builder;
   `PROTOCOL_VERSIONS` never offers 2026-07-28.
4. Session arm and `Connection` sender; `Api::mcp_set_channel_push`, `Api::mcp_push_issue`; every row of the
   outcome table has a test over the in-memory pipe, including masking canaries and an unexposed context.
5. Bridge test: a server-initiated line reaches stdout unchanged.

## Provenance

- **derived (channels docs, read 2026-12-09)**: capability key, method name, `content`/`meta` shape, identifier-only
  meta keys, no acknowledgement, opt-in flags, the 2026-07-28 rule. URLs above.
- **derived (rules)**: A1 (no claim the protocol does not confirm), D7 (tokens, masked text), D6.
- **pending**: initialized-before-notify rule, meta escaping, `content` size limit, `clientInfo.name`.

## As built (2026-12-09)

All five tasks. Differences from the plan above:

- The pipe-ACL reason is `unsafe fn` in tokio (checked); the token reason is `random_bytes` (checked).
- `Api::mcp_transport()` and `McpPlatform`, `McpTransport`, `TransportUnsupported` are exported; no UI reads
  them yet (mock first). `McpError::Unsupported` and `BridgeError::Unsupported` keep their shape (the app and the
  Windows tests match on them) and now print the transport's reason.
- Not built: a Settings toggle for `mcp_set_channel_push`, a "Send to AI" call to `mcp_push_issue` (both UI, mock
  first); pushing a backlog when a session connects later (owner question); a reply tool; permission relay.
- The Windows build could not be checked here (no msvc or mingw toolchain: `ring` and `lib.exe`); the gating was
  reasoned through and CI is the check.
- Emit-time checks are tested by handing a job straight to the session after changing the app's state. The write
  failure path is tested with a stream whose writes fail on a flag; jobs left in the queue when a session ends
  are recorded `Failed` (the drain after `run`), so nothing stays `Queued`.
