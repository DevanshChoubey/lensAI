# Wave 34: the SRE agent screens — Implementation Plan

> Written against `95f1a59` (Waves 32 engine, 33 triage, 35 channel push merged). Contract: the approved mock
> (`design/mock/index.html`, `design/mock/NOTES.md` "SRE agent (2026-12-09)" and the nav table rows) and
> `docs/plans/2026-12-09-sre-agent-design.md` sections 4 to 6.

**Goal:** the screens over the Wave 32 to 35 engine, drawn as the mock draws them, with the engine's own
figures. Nothing here changes a cluster, and nothing here runs a real AI CLI.

## Owner decision, 2026-12-09 (also recorded in the design doc, section 3)

Triage commands run with the user's `HOME`, so the CLI's own sign-in works (Wave 33's question 1, answered).
A separate per-tool config folder may come later as an option; it is not built. Settings > SRE agent says
plainly, per preset, what the command can see (`TriagePreset::sees`, tested):

| Preset | What it says |
|---|---|
| Claude Code | Runs with every tool off. It reads the masked brief and nothing else. |
| Codex | Its read-only sandbox can still read files in your home folder, including `~/.kube/config`. |
| Gemini CLI | Runs with your home folder as its home. This app cannot turn its tools off; the empty folder and the cleared environment are the containment. |
| Local model via ollama | A local model has no tools; the brief stays on this machine. |
| Custom command | Whatever that command does. It runs with your home folder, an empty working folder and the masked brief on stdin. |

## What I found reading the code (these shape the scope)

1. **There is no live collector.** `IssueBook::apply_run` is called only from tests; `Links.owner_of` needs a
   pod's controller, which `PodRow` does not carry (an interface request, not a guess from names). Wave 32
   left the live runner to "Wave 34's wiring"; sizing it showed it is not small (owner refs, per-context
   background watches, pause, hourly cadence) and needs an interface request, so **it is not built here**.
   The screens therefore never say "Running" or show a coverage figure without a recorded pass behind it:
   - Off: "Off".
   - On, no pass recorded: "On, watching A, B. No detection pass has finished in this run" (true today).
   - On, a pass recorded through `Api::sre_record_pass`: "Running, watching A, B. Last pass hh:mm:ss", and the
     coverage line from that pass's `Detection`.
   - Paused: "Paused by you at hh:mm:ss. Nothing below is current".
   The door `sre_record_pass` is what the collector will call; the example and the tests call it with
   scripted `Detection`s.
2. **No Home screen exists in the app** (`shell/tests_w28.rs`: Home stays hidden until its screen exists). The
   Home "Issues" card therefore has nowhere to live. **Not built; reported.** The same test file says the W key
   reaches no event and "SRE agent" is not drawn: that test is split, not loosened (below).
3. `screens/problems/causes.rs` (Wave 37) was not on main when this was written, so the Problems "Open issue"
   button was skipped. After Wave 37 merged it is built: a row shows it only when `Api::sre_issue_for` names an
   open issue citing the row's object (and the agent is not off); other rows have no button (rule F7).
4. `Issue` has no prose summary and the engine has no "why it matters": the Summary is the engine's own words
   (title, finding count, the shared cause, first seen); "Why it matters" is the triage command's reason, shown
   with the name stored on the triage record (`Triage.by`), never the current setting.
5. The mock's figures that differ from the engine (the app shows the engine's value; each is listed as an
   expected difference in the render comparison): coverage "18 of 21" (the engine has 24 detectors), What changed
   before "30 minutes" (`Thresholds::change_window` is 15), "each stops after 60 s" (`timeout_secs`, default
   120), the limit line "wait for 15:00" (`next_slot` is `None` until the engine knows), the thresholds table's
   values (the engine's `Thresholds::default()` are shown), and "Send log lines" (no collector sends any, so it
   is **not drawn**, rule F7).
6. Thresholds are not in `Settings`; they are shown read-only ("what this version uses"), not as inputs (F7).
   Editing them needs a settings section: owner question.

## Seams added first (so tests and renders never touch this machine)

- `Services { sre_triage: Option<Arc<TriageService>>, sre_dir: Option<PathBuf> }` and `Api::with_sre_triage`,
  `Api::with_sre_dir`. Without them the app uses `TriageService::from_process()` (the real PATH) and keeps no
  store. Every test and the example inject a `TriageService` with a fixed PATH and a fake command script.
- `AgentState` gains `paused_at` (defaulted, so old files read).

## Api calls each screen uses (all in `kubecortex-api`, `api/sre_agent.rs` unless noted)

| Screen | Calls |
|---|---|
| Sidebar link and badge | `sre_status()`, `sre_needs_attention()` (count of open issues with verdict NeedsAttention while the agent is not Off; the same predicate the list's first group uses; tested equal) |
| Issues list | `sre_status()`, `sre_triage_status()` (Wave 33), `sre_issues()`, `sre_pause()`, `sre_resume()`, `sre_mark_seen(id)` |
| Issue pane and page | `sre_issue(id)`, `sre_triage_brief(id)`, `sre_triage_now(id)`, `sre_explain(id, q)`, `sre_cancel_triage(id)`, `sre_send(id)` (outbox mark, then `mcp_push_issue`), `sre_dismiss`, `sre_snooze`, `sre_mute_rule(id)` and `sre_mute(rule)` |
| Settings > SRE agent | `sre_status()`, `sre_set_on`, `sre_set_watched`, `sre_triage_presets()`, `Settings.sre_triage` (preset, model, custom command, runs per hour) through `SettingsStore`, `sre_test_triage_command()`, `sre_set_triage_auto`, `sre_thresholds()`, `sre_mutes()`, `sre_unmute(rule)` |
| MCP > Connect your AI tool | `mcp_add_named_client`, `mcp_clients()`, `mcp_set_channel_push`, `mcp_channel_push`, `mcp_transport()`, `mcp_socket()` |
| Status bar | `mcp_indicator()` plus what the app did (started by the agent) |

## Screens and states

- **Sidebar**: "SRE agent" under Go to, with the number needing attention and an amber dot when the agent is paused
  or triage cannot run (not set, limit, failed). Both layouts (full and icons).
- **Issues list** (`Screen::SreAgent`): header with Pause/Resume and Settings; status line (Off, Paused, On with no
  pass, Running); compact triage line (off, not set, limit, failed) with Details/Settings; the engine's coverage
  with "Why not N" (a dialog of per-context Unsupported reasons) when a pass is recorded; filters: context,
  verdict, Open/Cleared/Dismissed; rows grouped by verdict with the group's count equal to its rows; "Show N
  hidden as noise" where N is the noise rows; single click opens the right pane, double click or Enter the page.
  States: off, no issues, filters hide all, store unreadable (one compact line).
- **Issue** (pane and page): Summary, Why it matters (or "Not triaged: reason"), Evidence with Live/Snapshot/Stale
  and the read time, What changed before (Recorded, NothingInWindow, NotRecorded: three different sentences),
  Explain more with kept answers and a running state with Stop, What the AI tool gets (the masked brief),
  actions Send to AI / Send again, Triage now, Dismiss (dialog, reason), Snooze (1 hour, 1 day), Mute this kind
  here (dialog). Sent state: "Waiting in the outbox", then "picked up by <client> at <time>", plus the Wave 35
  push outcome in plain words over all seven `ChannelPush` variants and `None` ("not pushed in this run"), never
  "delivered". A protected context gets the mock's note.
- **Settings > SRE agent**, **MCP > Connect your AI tool**, **status bar MCP auto state**, **W key** (not on Logs),
  **Esc**: dialog, then expanded page to list and pane, then the pane; on a page opened from the list, back to the list.

## Tests (first, failing), provenance in each

`derived: mock NOTES SRE agent section` for words and layout; `derived: design doc` for rules; `derived: hand
count of the scripted book` for counts; `pending` where the engine's own text or a vendor tool's config format is
not verified (Connect snippets: recalled, not re-read; marked `pending`).
- Api: status transitions and persistence (round trip, paused survives restart, old file reads); `sre_needs_attention`
  equals the first group's rows; send marks outbox and records the push outcome; dismiss/snooze/mute/unmute persist;
  mute rule from an issue; a pass recorded gives the coverage and the book run; `TriagePreset::sees` per preset.
- App: sidebar badge equals rows; W opens the screen except on Logs; list groups and counts; noise toggle count;
  filters; single/double click and Enter; Esc order; status line words for each state; triage line for each
  `TriageStatus`; pane sections; sent states (waiting, picked, each push outcome); dialogs; settings pane;
  connect tab; the plain Claude Code channel note; status bar.
- Every UI test waits (`wait_until`) for the exact content it asserts or clicks.

## Render and compare (rule F6)

`crates/kubecortex-app/examples/w34_sre.rs` over `FixtureBackend` with a scripted `IssueBook`, an injected
`TriageService` (fixed PATH, fake script) and no real CLI, renders each mock state to
`/tmp/claude-1000/s/868911555718/scratchpad/w34/`; the mock states render with headless Chrome from the NOTES deep
links as `mock_*.png`. The pairs and differences are recorded in the PR.

## Not built (reported)

Live collector; Home Issues card; Send log lines; editable thresholds; per-tool config folder.
