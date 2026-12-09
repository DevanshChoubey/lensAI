# Wave 33: SRE triage and explain (headless) — Implementation Plan

> Written against `1b3f5a6` (Wave 32 merged). Spec: `docs/plans/2026-12-09-sre-agent-design.md` sections 3,
> 4, 6 and "Calls made after the builder check"; wave table row 33. UI is Wave 34.

**Goal:** `kubecortex_api::sre::triage`: a brief builder (allowlist, masked), a command runner (presets and
Custom, contained), a verdict parser into the closed `TriageVerdict`, Triage now, Explain more, Test command,
an hourly limit with a queue, and the command's settings in `settings.toml`. No UI, no model code in the app,
no cluster writes. The CLI is the user's; the app only reads its printed answer.

## What the code looks like today (these shape the work)

1. `Issue` (`kubecortex-core/src/sre/issue.rs`) has no triage or explain field; the handoff says "not triaged"
   and `issue_json` has `"triage": "not triaged"`. Both are Wave 33's to fill.
2. `IssueBook` is pure with injected time; the only live copy is `Api.mcp.core.issues` behind
   `Api::with_sre_issues`. Triage results are written to it the same way (book methods, no new door).
3. The handoff text (`sre/handoff.rs`) already holds the fact lines a brief needs (title, severity, readings,
   What changed before) and masks at the exit with `reads::mask_lines`. The brief reuses those lines, so there
   is one source for "what an AI may be told about an issue".
4. An `Issue` holds no log lines, env values, manifests or Secret data (the detectors never read them), so
   "send log lines" has nothing to send yet; it is left to the collector (pending, below).
5. `tokio` (with `process`, `io-util`, `time`, `sync`) is already a dependency; `tempfile` is dev-only, so the
   run directory is made by hand with `std::fs::create_dir` (mode 0700) and removed on drop. No new crate.
6. `find_on_path` (`ai_cli.rs`) is the PATH check presets use ("offered only when on PATH").
7. `Settings` lives in `kubecortex-core`; `settings/ai_cli_tools.rs` is the pattern for a section with
   read, write, and unknown values reported as `SettingsIssue`.
8. `Ticket<T>` + `Api::spawn_ticket` is how a screen calls async work (rule D1).

## Decisions (mine; owner may overrule)

- **Output format asked of the command**: two lines, `VERDICT: NEEDS_ATTENTION|CAN_WAIT|NOISE` and
  `REASON: <one line>`. The parser accepts exactly one of each (after stripping ANSI and leading markdown
  decoration); zero, two, an unknown token, an empty reason, a non-zero exit, a timeout or too much output is
  `NotTriaged { reason }`. Nothing is guessed (A1).
- **Counted against the hourly limit**: triage runs (automatic, queued, Triage now). Explain and Test run
  one at a time like the rest but are user clicks and do not count. Sliding window: a run starts if fewer than
  N runs started in the last hour. Default N = 20, range 1 to 600.
- **Queue order, "newest first"**: the issue most recently queued is run first when a slot opens; ties by id.
- **"Worsened"** (design): severity rose, a detector kind not seen at the last triage joined, or the finding
  count at least doubled, compared with the basis stored at the last triage attempt (an attempt, so a failing
  command does not retry forever; Triage now always works).
- **Env**: allowlist only: base variables, plus per preset a minimal list of the vendor's own sign-in
  variables. No user-listed names (a list the user extends would need a denylist on top; not in the design).
  `HOME` (or `USERPROFILE`) must pass so a signed-in CLI finds its login, which leaves `~/.kube/config` and
  the user's own MCP config reachable by a tool that ignores the env: containment is the empty cwd, the
  cleared env and the stdin-only brief, not a sandbox (deviation, owner question). Vendor variables are
  `pending`.
- **Presets' flags** live in one table (`command::PRESETS`) with a provenance per row. None is `observed`: no
  real CLI is run in this wave, so every flag is `pending` a check against that tool's `--help` on a dated
  release. The design fixes the intent (tools off for Claude Code, read-only for Codex).
- **Wave 34 surface**: a closed `TriageStatus` (`On | Off | NotSet | LimitReached | Failed`) with last triage
  time and command name, preset availability (on PATH; Custom always), the masked brief preview, and an
  automatic entry point that reads the "triage automatically" choice itself and answers a typed `Off`.
- **Failure text**: a failed run's reason has the command's own first stderr line, masked and cut to 160
  characters, and a fixed phrase when it looks like a rate or usage limit (phrases `pending`).
- **Cancel**: per job; cancelling kills the child (kill on drop) and leaves the issue as it was.
- **Grandchildren** of the command are not killed (no process-group kill without `unsafe`); documented.
- **Windows**: the runner compiles and runs there (`.exe`, then `.cmd`/`.bat` by `PATHEXT`; the `.cmd` path is
  `pending`: no Windows machine to observe). Test helpers that write `/bin/sh` scripts are `cfg(unix)`.

## Tasks (TDD: failing test first, one commit per task)

1. **Core types** (`kubecortex-core/src/sre/triage.rs`): `TriageVerdict`, `Triage`, `TriageBasis`,
   `ExplainAnswer`; `Issue.triage` and `Issue.explain` (`#[serde(default)]`, so old files read); `worsened`.
2. **Settings** (`SreTriageSettings`, `TriagePreset` in core; `settings/sre_triage.rs`): table `[sre_triage]`,
   round trip, unknown keys and values kept or reported.
3. **Verdict parser** (`triage/verdict.rs`).
4. **Command table and env** (`triage/command.rs`): presets, argv, env allowlist, forbidden names, PATH check.
5. **Brief builder** (`triage/brief.rs`) and the handoff change (verdict and kept answers in it); the
   "nothing forbidden appears" test.
6. **Runner** (`triage/runner.rs`): empty temp dir, env, stdin, timeout, cancel, output cap; tests with fake
   `/bin/sh` scripts.
7. **Limits and queue** (`triage/limits.rs`): hourly window, queue, pure and clocked.
8. **Service** (`triage/service.rs`): one at a time, Triage now, drain queue, due-for-triage, Explain more,
   Test command; writes through new `IssueBook` methods.
9. **`Api` wiring** (`api/triage.rs`): tickets for the above; reads the command from `settings.toml`.
10. Docs: this file's "As built", pending list.

## Provenance

- **D** (`derived`): expected values worked out in the test from the design text, the format above, or the
  rules (the hourly window arithmetic, the allowlists, the parse table).
- **P** (`pending`): preset flags, vendor env names, rate-limit phrases, `.cmd` launching on Windows.
- Nothing here is `observed`: no real AI CLI was run, by rule.

## As built (2026-12-09)

All ten tasks are in. Differences from the plan above:

- `SCHEMA_VERSION` is now 2 (`sre/persist.rs`): v1 files still read (new `Issue` fields default); an older
  build refuses a v2 file instead of dropping triage and answers.
- `TriageService::triage_due` reads its own "triage automatically" flag (`Api::sre_set_triage_automatic`,
  default off) and answers `TriageError::AutomaticOff`; Wave 34 sets it from `AgentState.triage` at resume.
- A refused (over-limit) issue that already holds a verdict keeps it and is queued; one with none gets
  `NotTriaged { "hourly limit reached" }`.
- The handoff text carries the verdict and kept answers, labelled as the command's words; `issue_json` keeps
  its keys (the `triage` value is a sentence). Both share one fail-closed line check (`handoff::finish`:
  masking, then env assignments, kubeconfig and service-account token paths withheld).
- A bug found by the tests: draining the queue re-popped a refused issue forever (memory blowup); the queue is
  now taken whole before the pass.

### Pending (nothing here is `observed`)

- Every preset flag in `command::PRESETS`, in particular Claude Code's `--tools ""` (tools off): unverified.
- Vendor sign-in variable names; rate-limit phrases; `.cmd`/`.bat` launching on Windows.
- Log lines: an `Issue` holds none, so none are sent; "Send log lines" waits for a collector.

### Owner questions

1. `HOME` passes to the command (so a signed-in CLI works), leaving `~/.kube/config` reachable by a tool that
   ignores the env. Accept, or require a per-preset config directory?
2. Should Explain and Test count against the hourly limit? (Built: no.)
3. Allow user-listed env names for Custom commands? (Built: no; needs a denylist on top of the allowlist.)
