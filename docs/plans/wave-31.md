# Wave 31: remove the assistant and the twin, keep what the SRE agent needs — Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Delete the in-app assistant, its model/provider code and the SRE twin, while keeping the
masked reads that MCP and the AI CLI handoff use and the finding types the SRE agent will reuse.

**Architecture:** Moves first, deletions second, so every commit builds. The kept reads move from
`kubecortex_api::assistant` to a new `kubecortex_api::reads`; the kept twin types move from
`kubecortex_core::twin` to `kubecortex_core::sre`. Then app screens go, then api modules, then the
`kubecortex-llm` crate.

**Tech Stack:** Rust workspace (egui 0.36 app, tokio api), cargo nextest in CI.

**Spec:** `docs/plans/2026-12-09-sre-agent-design.md` sections 7 and "Other decisions";
`docs/plans/2026-12-09-sre-agent-waves.md` row 31; mock `design/mock` (no Assistant, no Twin).

## Global Constraints

- Engineering rules A to G hold; gates: `cargo fmt --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`, `cargo test --workspace`, `cargo deny check` (CI runs them; push and let CI build, no full local workspace runs).
- "Never delete, ignore or loosen a test to get green." Tests are deleted **only** with the feature they test, and every deleted test file is listed in this plan's "Removed tests" ledger (below) with the feature it covered, in the same commit that deletes it.
- Moved tests keep their assertions byte-for-byte; only paths and `use` lines change.
- No new dependencies. Removing `kubecortex-llm` removes its `LICENSE-MIT` with the crate (rule G3 covers crates that stay; note the removal in `docs/plans/imported-backend.md`).
- The MCP server, its read and propose tools, the AI CLI handoff (P7) and the production (A11) gate keep working unchanged. MCP loses only twin read tools.
- Commits: `git -c user.email=devanshchoubey@gmail.com -c user.name="Devansh Choubey" commit -s`, no Co-Authored-By or "Generated with" lines.

## Review Focus

1. **MCP reads after the move:** a client calling every read tool gets the same masked output as before (Secret key names only, masked YAML, log mask). Task 1 keeps `assistant/tests_mask.rs`, `tests_reads.rs`, `tests_metrics_fence.rs` and the `tests_mcp*.rs` suites passing unchanged.
2. **Settings files written by older versions** still load: unknown keys (`assistant.*`, `twin.*`) survive a save and never fail parsing. Task 6 adds `old_assistant_and_twin_keys_survive_load_and_save`.
3. **Keychain entries** left by the old assistant are not read, not logged and not deleted silently; Task 6 leaves them in place and says so in `docs/USAGE.md`.
4. **AI CLI handoff starter prompt** still builds from masked reads (Task 1 keeps `api/ai_cli.rs` tests green).
5. **Production gate:** `ChangeKind` and `Origin` lose their twin variants without a wildcard arm appearing anywhere (A3); Task 5's grep step proves it.

---

### Task 1: Move the kept reads to `kubecortex_api::reads`

**Files:**
- Create: `crates/kubecortex-api/src/reads/mod.rs` (module doc: masked read tools shared by MCP and the AI CLI starter)
- Move (git mv): `assistant/{mask.rs,reads.rs,reads_rows.rs,tools.rs,tests_mask.rs,tests_reads.rs,tests_metrics_fence.rs}` to `reads/`
- Move into `reads/mod.rs` or a `reads/reply.rs`: the helpers `failure`, `free_text`, `first_result`, `mask_lines`, `MASK`, `UNSUPPORTED`, `LiveReads`, `ReadDeps`, `ReadSource`, `ReadArgs`, `ReadOutput`, `ReadResult`, `ReadTool`, `ReadLog`, `LogView` from wherever they live in `assistant/`
- Modify: `mcp/{state.rs,reply.rs,dispatch.rs,tools.rs,propose.rs}`, `api/{ai_cli.rs,mcp.rs,mcp_reads.rs}`, `lib.rs` (`pub use reads::{ReadArgs, ReadLog, ReadResult, ReadTool, LogView}`)

**Interfaces:**
- Produces: `crate::reads::{LiveReads, ReadDeps, ReadSource, ReadArgs, ReadOutput, ReadResult, ReadTool, MASK, UNSUPPORTED, mask_lines, first_result, failure, free_text}` with today's signatures unchanged. Wave 33's brief builder consumes these.

- [ ] **Step 1:** `git mv` the files and fix `use` paths only. No logic changes.
- [ ] **Step 2:** Run `cargo check -p kubecortex-api --all-features` and `cargo test -p kubecortex-api --all-features reads:: mcp ai_cli`. Expected: compiles; the same test count as before the move passes (record both counts in the commit message).
- [ ] **Step 3:** Commit "Wave 31: move the masked reads out of the assistant into reads".

### Task 2: Move the kept twin types to `kubecortex_core::sre`

**Files:**
- Create: `crates/kubecortex-core/src/sre/mod.rs`, `sre/finding.rs` (from `twin/finding.rs`), `sre/tests.rs` (the finding tests from `twin/tests.rs`)
- Modify: `crates/kubecortex-core/src/lib.rs`

**Interfaces:**
- Produces: `kubecortex_core::sre::{Severity, DetectorKind, Finding, FindingState, ReadingUnit, ReadingValue}` — `Severity` is today's `TwinSeverity` renamed; variants and fields unchanged. Wave 32 consumes them.

- [ ] **Step 1:** Move `finding.rs` and its tests; rename `TwinSeverity` to `Severity`; keep `twin/` compiling by re-exporting from `sre` until Task 5 deletes it.
- [ ] **Step 2:** `cargo test -p kubecortex-core sre::` passes with the moved tests.
- [ ] **Step 3:** Commit "Wave 31: finding types move to kubecortex_core::sre".

### Task 3: Remove the assistant panel from the app

**Files:**
- Delete: `crates/kubecortex-app/src/screens/assistant/` (all), `app/tests_h7_assistant.rs`, `app/tests_wave7.rs` assistant cases
- Modify: `app.rs`, `main.rs`, the Ctrl+I binding and the sparkle button in `shell/chrome.rs`, `screens/settings` (remove the Assistant pane; keep MCP, CLI tools, Agent access), `app/hints.rs`, `app/tests_terminals.rs`/`tests_w24.rs` lines that open the panel

- [ ] **Step 1: Write the failing test** `settings_nav_has_no_assistant_pane` in `screens/settings/tests.rs`: render Settings with FixtureBackend; assert no nav row "Assistant" and that "MCP server", "CLI tools" are present.
- [ ] **Step 2:** Run it; expected FAIL (the pane exists).
- [ ] **Step 3:** Delete the panel, the pane, Ctrl+I and the button; fix callers.
- [ ] **Step 4:** Add `ctrl_i_opens_nothing`: pressing Ctrl+I changes no screen state. Run both; PASS.
- [ ] **Step 5:** Ledger + commit "Wave 31: remove the assistant panel".

### Task 4: Remove the twin screens from the app

**Files:**
- Delete: the twin screen modules and their tests in `kubecortex-app` (find with `grep -rl -i twin crates/kubecortex-app/src`), `shell/tests_w28.rs`/`app/tests_w28.rs` twin cases
- Modify: `shell/sidebar.rs`, `shell/sidebar_links.rs` (no Twin rail item, no W shortcut), `confirm/origin.rs` (drop the twin origin label), `app/hints.rs`

- [ ] **Step 1: Write the failing test** `sidebar_has_no_twin_item`: render the shell; assert no rail item "Twin" and that `W` maps to nothing.
- [ ] **Step 2:** FAIL. **Step 3:** delete and fix. **Step 4:** PASS.
- [ ] **Step 5:** Ledger + commit "Wave 31: remove the twin screens".

### Task 5: Remove the twin engine from the api and core

**Files:**
- Delete: `crates/kubecortex-api/src/twin/`, `api/twin.rs`, `api/tests_twin*.rs`, `crates/kubecortex-core/src/twin/` (what Task 2 did not move)
- Modify: `lib.rs` (both crates), `api.rs`, `api/{production.rs,helm.rs,actions.rs,mcp_reads.rs}`, `mcp/{tools.rs,state.rs}` (drop twin read tools), `production/mod.rs` and `Origin` (drop the twin variants)

- [ ] **Step 1:** Add `mcp_tools_list_has_no_twin_tools` to `api/tests_mcp.rs`: `tools/list` names contain no `twin`. FAIL.
- [ ] **Step 2:** Delete and fix every match (no `_ =>` added).
- [ ] **Step 3:** `grep -rn "_ =>" crates/kubecortex-api/src/production crates/kubecortex-api/src/api/production.rs` shows no new arms (compare with `git diff`). Run the test; PASS.
- [ ] **Step 4:** Ledger + commit "Wave 31: remove the twin engine".

### Task 6: Remove the assistant engine and `kubecortex-llm`

**Files:**
- Delete: `crates/kubecortex-api/src/assistant/` (the rest), `api/wave7.rs` assistant calls, `api/tests_wave7.rs`, `crates/kubecortex-api/tests/assistant_*.rs` and `tests/assistant_common/`, `crates/kubecortex-llm/`
- Modify: root `Cargo.toml` (drop `kubecortex-llm`, and `reqwest`/`async-trait`/`keyring` only if nothing else uses them: check with `cargo tree -i <crate> -e normal`), `crates/kubecortex-api/Cargo.toml`, `settings/mod.rs`, `docs/plans/imported-backend.md`, `docs/USAGE.md`

- [ ] **Step 1: Write the failing test** `old_assistant_and_twin_keys_survive_load_and_save` in `settings/` tests: a settings.toml holding `[assistant]` and `[twin]` tables (fixture written by hand, provenance `derived`: the Wave 7/8 key names in `wave-7.md`/`wave-8.md`) loads, saves, and the tables are still in the file.
- [ ] **Step 2:** Run; it should already PASS (unknown keys survive today) — keep it as a guard; if it fails, fix the loader, not the test.
- [ ] **Step 3:** Delete the modules and the crate; fix `Cargo.toml`; run `cargo deny check` locally once (cheap).
- [ ] **Step 4:** USAGE.md: "Older versions stored an AI API key in your OS keychain under <service name>. KubeCortex AI no longer reads it; remove it with your keychain tool if you like."
- [ ] **Step 5:** Ledger + commit "Wave 31: remove the assistant engine and kubecortex-llm".

### Task 7: Docs and rules

**Files:** `docs/plans/decisions.md` (new row P13: assistant and twin replaced by the SRE agent, owner 2026-12-09), `docs/engineering-rules.md` (A10: "the MCP server only reads and proposes" — drop the assistant; D6: startup contacts no cluster except the contexts the user set the SRE agent to watch, owner 2026-12-09; add F7 verbatim from the design), `docs/plans/roadmap.md` (waves 31–39), `docs/interface-requests.md` (the reads move).

- [ ] **Step 1:** Edit; **Step 2:** commit "Wave 31: rules and decisions for the SRE agent"; **Step 3:** push, open the PR, CI green, review, merge.

## Removed tests (ledger; the implementer fills one line per deleted file)

| File | Feature it covered | Task |
|---|---|---|
| `kubecortex-app/src/screens/assistant/tests.rs` (17 tests) | Assistant panel: answer and proposal cards, setup and error states, conversations menu, contract line | 3 |
| `kubecortex-app/src/app/tests_h7_assistant.rs` (4) | Reviewing an assistant proposal in the normal confirmation dialog | 3 |
| `kubecortex-app/src/app/tests_d6_assistant.rs` (3) | What the app sends to the model (frames, load models, test connection, ask why) | 3 |
| `kubecortex-app/src/screens/panel_size/tests.rs` (5) | Resizing and expanding the assistant side panel (the panel was its only user) | 3 |
| `app/tests_wave7.rs`: 8 tests (assistant icons, Ctrl+I, no-provider setup, palette entries, locking drops the conversation, ask-why x2) | Assistant entry points | 3 |
| `app/tests_w21_isolation.rs`: 4 tests (assistant review after a switch, proposal from another context, assistant confirmation with its context, sending again) | Assistant per-context isolation (the lock and context-switch isolation tests for confirmations were rewritten, not deleted) | 3 |
| `app/tests_x2.rs`: `default_services_never_hold_the_system_keychain`, `the_system_keychain_is_chosen_only_by_name` | Keychain wiring of the assistant | 3 |
| `screens/settings/tests.rs`: 6 tests (key never in Debug, keychain missing, saving a key, saved key, no-provider model row, logs row) | Assistant settings pane | 3 |
| `app/tests_w28.rs`: `the_twin_link_counts_the_engines_open_incidents`; `shell/tests_w28.rs`: `the_twin_count_is_the_engines_and_red_only_when_one_is_high` | Twin link and count in the sidebar | 4 |
| `kubecortex-api/src/api/tests_twin.rs` (7) | Twin start, pause, investigation start and review through `Api` | 5 |
| `kubecortex-api/src/api/tests_twin_engine.rs` (16) | Twin engine through `Api`: ticks, detectors, incidents, proposal review | 5 |
| `kubecortex-api/src/api/tests_twin_store.rs` (5) | Twin store: schema version, saved state | 5 |
| `kubecortex-api/src/twin/tests.rs` (20) | Twin detectors, incidents, memory, policy, budgets, investigations | 5 |
| `kubecortex-core/src/twin/tests.rs` (1: `only_paused_and_not_started_are_idle`) | `TwinBadge::is_idle` | 5 |
| `kubecortex-api/src/api/tests_wave7.rs`: 20 tests (model contact, answers and citations, provider failures, key fragments, injection, protected-context logs, proposal review, status and keychain states, conversations); `a_rollback_is_offered_only_at_the_revision_the_assistant_read` kept as `..._the_proposal_read`, the three lock tests kept | The assistant turn and its `Api` calls | 6 |
| `kubecortex-api/src/assistant/{cite,key,vault,provider/status,provider/tests,tests_pins,tests_titles,tests_turn_guard}.rs` (5, 3, 8, 4, 15, 2, 2, 1) | Citations, key handling, keychain vault, provider status and streaming, proposal titles, stopped-turn guard, the assistant's D6 and source pins. The A4/A10 pin is carried to `reads/tests_pins.rs`; the D6 provider-contact pin has no feature left | 6 |
| `kubecortex-api/tests/assistant_{budget,canary,cannot_confirm,d6,found,injection,logs,reads}.rs` (4, 6, 12, 3, 5, 7, 9, 6) and `tests/assistant_common/` | The scripted-model suites over the real reads. Their read-level assertions that outlive the assistant moved: the 200-line tail and the credential on a very long or split line are `reads/tests_reads.rs` tests; masking forms are in `reads/tests_mask.rs`. The tool-result 16 KiB cap and the budgets belonged to the assistant's turn. `assistant_found.rs` held known-defect tests of the assistant engine | 6 |
| `kubecortex-api/src/reads/tests_metrics_fence.rs`: `no_assistant_tool_takes_free_promql` (replaced by `no_read_takes_free_promql`; `no_mcp_tool_takes_free_promql` kept) | The assistant's model-facing tool schemas | 6 |
| `kubecortex-llm/src/{agent_loop,anthropic,client,gemini,history,invoker,openai,types}.rs` (22, 14, 10, 14, 5, 8, 15, 1) | The LLM provider transport crate, deleted whole | 6 |
