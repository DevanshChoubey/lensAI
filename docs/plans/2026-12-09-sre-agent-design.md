# SRE agent: design (replaces the SRE twin and the assistant chat)

Status: design, owner review pending, 2026-12-09. Supersedes `docs/plans/sre-agent.md` (twin notes,
2026-11-29), the twin parts of `wave-8.md` and the assistant chat of `wave-7.md`. Owner decisions
that shaped it are quoted with their date.

## Why

The app grew two AI harnesses of its own: the assistant chat (Wave 7) and the SRE twin's
investigations (Wave 8), both calling model APIs with a key the user stores in the app. The owner's
view (2026-12-07): people want to work in Claude Code or a similar CLI they already pay for, so an
in-app harness is "just useless". What the app is uniquely placed to do is **watch the cluster all
the time, notice what is wrong, decide whether it matters, and hand a well-written issue to the
user's own CLI**. The fixing happens there, not here.

## What it is, in one paragraph

An **SRE agent** that runs in the background: inside the desktop app while it is open, and later
as a Deployment inside a cluster (EKS first). It detects problems from watches, events, logs and
Prometheus with deterministic detectors; groups them by shared cause; asks the user's own coding
CLI (Claude Code, Codex or Cursor's CLI) whether each one matters; and shows the ones that do as
**issues** in the app. On an issue the user can ask the CLI to explain more, then press **Send to
Claude**, which opens their CLI with the issue written out and the app's MCP server connected.
The agent never changes the cluster and never proposes a change itself.

## Goals

1. **Detection that is right.** Deterministic detectors over the data the app already reads. No
   model decides *that* something is wrong; the model only helps decide *whether it matters* and
   explains it. Every issue cites the objects and readings it came from (A1, C5).
2. **Triage on the user's own plan.** Triage and explanations run through a CLI the user has
   installed and signed in to. No API keys, no provider code in the app (owner, 2026-12-09: "we
   should surely use claude cli or some other cli ... which allows user to use their own claude/
   code plans").
3. **A clean handoff.** Approved issues go to the user's CLI with everything it needs to start:
   what is wrong, evidence, what changed before it broke, the scoped kubeconfig, and the MCP server.
4. **One engine, two places.** The detection, grouping, triage and issue store are written once in
   headless code. The desktop app runs them now; a cluster Deployment runs the same code later
   (owner, 2026-12-09: the agent is deployed in-cluster too, "similarly here also it does").
5. **Works without a CLI.** With no CLI, or triage off, detection and issues still work; issues are
   simply unranked ("Not triaged").

## Non-goals

- Fixing anything from the app. No proposals from the agent, no approve button that changes the
  cluster, no autonomy. The CLI does the fixing, with the user's own rights.
- An in-app chat, of any kind, beyond the per-issue "Explain more" box.
- Our own model calls: no API keys, no keychain AI credentials, no `kubecortex-llm`.
- The in-cluster Deployment itself (phase 2, outlined at the end, designed but not built here).
- Learning/memory, runbooks, shift reports, Slack/ticket output (twin ideas dropped for now).

## Anti-goals (would make this a failure even if it works)

- A noisy feed. If most issues are dismissed as unimportant, the agent has failed; triage and
  grouping exist to prevent that.
- An issue that states a number or cause the engine did not read. The CLI's text is shown as the
  CLI's text, labelled, never mixed into engine figures.
- A "Send to Claude" that leaks Secrets or more access than the one context.
- Greyed-out "later" controls. Owner, 2026-12-09: "let's not grey anything". A control is built
  or not shown (new rule F7 below).

## Constraints (existing rules that hold)

- A1/A2/C5: issues carry freshness; detectors answer `Unsupported { reason }` when their input is
  missing (no Prometheus, metrics-server absent, forbidden by RBAC), never a silent empty result.
- A3: no `_ =>` over the new closed enums (`DetectorKind`, `IssueState`, `TriageVerdict`, ...).
- A11: production (protected) contexts. The CLI handoff is not offered there today (P7). See
  "Owner questions".
- D1: nothing on the UI thread; the engine runs on `kubecortex-api`'s runtime; CLI runs are child
  processes with timeouts and cancellation (D4).
- D5: logs, events and annotations are untrusted. They reach the CLI marked as data, never as
  instructions, and the CLI runs with tools off for triage and explain (below).
- D6: sending cluster data to a CLI vendor without a click is a standing choice the user turns on
  in Settings (the same reading D6 already gives the twin's "Investigate automatically" toggle).
- D7: no Secret values, tokens or Helm values ever reach a CLI prompt; logs follow a "send log lines"
  setting (default: on, masked, at most N lines per issue).

## Approaches considered

| | What | Trade-off | Picked? |
|---|---|---|---|
| A | Build inside the app on the twin, pull it out for the cluster later | Fastest to a desktop version; the cluster version means taking it apart | No |
| **B** | **One headless engine (`kubecortex_api::sre`), run by the app now and by a cluster binary later** | A little more care up front (no app types, store behind a trait); cluster version mostly free | **Yes** (owner, 2026-12-09, after "build it once" was explained) |
| C | No triage in the app: detect only, let the CLI decide everything after handoff | Simplest; but every detector hit lands in front of the user, the noisy feed we must avoid | No |

Triage model: considered (a) the user's CLI, (b) an API key, (c) both. **Owner chose CLI only**
(2026-12-09). The cluster agent therefore also runs a CLI, signed in with a long-lived token.

## How it works

### 1. Detect (no model, always on while the agent runs)

Detectors read through `Api` like the screens (C5) and emit `Finding`s with cited objects,
readings and freshness. Start list: the twin's 15 (`DetectorKind` in `kubecortex-core/src/twin/
finding.rs`: CrashLoop, ImagePull, PendingPod, NodeDown, NodePressure, RolloutStuck, OomKill,
Restart, ProbeFailing, HelmReleaseStuck, CertificateExpiry, EventSpike, RiskyConfig,
VersionSupport, PvcNearFull) plus, from the Freelens/Radar survey (2026-12-09):

- BrokenReference: a pod, route or binding that points at a missing ConfigMap, Secret (by name
  only), ServiceAccount, Service, StorageClass or Role.
- StuckDeleting: an object with a deletion timestamp older than a threshold (finalizers named).
- LoadBalancerNoAddress, VolumeLost (PV `Failed`/`Lost` claims), DisruptionBudgetBlocking
  (allowed disruptions 0 for longer than a threshold), OperatorConditionFalse (a `Ready`-style
  condition false on a custom resource the app already reads: cert-manager, Argo CD, Flux,
  Rollouts, Gateway API).

Each detector has fixtures with provenance (A6) and a threshold in Settings where one applies.
`Unsupported` inputs are shown on the agent's Coverage line ("3 detectors can't run: no
Prometheus"), not as issues.

### 2. Group (no model)

Findings become **issues** by shared cause, deterministically: same owner (Deployment, Helm
release, Argo CD/Flux app), same node, same missing reference, same failing dependency. One issue
holds many findings; it carries "new since you last looked" and a **What changed before** list:
rollouts, Helm revisions, Argo CD/Flux syncs and spec changes to the cited objects in the window
before the first finding (using the change-triage code already in `kubecortex-kube/src/changed.rs`
and the app's revision history). An issue clears when all its findings clear for a quiet period,
and reopens if they return.

### 3. Triage (the user's CLI, optional)

For a new or worsened issue, the engine builds a **triage brief**: the issue's facts, evidence
(masked), what changed before, and a closed question: "Does this need a person now?". The CLI is
run non-interactively with tools off, output parsed into a closed `TriageVerdict { NeedsAttention,
CanWait, Noise }` plus a one-line reason. Anything unparseable is `NotTriaged { reason }`.

- CLIs: the three `kubecortex-agent-cli` already normalises (Claude Code, Codex, Cursor's CLI).
  The user picks one in Settings; installed ones are found by a PATH check only (no downloads).
- Limits: at most N triage runs per hour (Settings, default 20), one at a time, each with a
  timeout; the engine says when a limit or the vendor's own rate limit was hit.
- Noise issues are kept but hidden behind a "Show N hidden as noise" line, so nothing vanishes.
- The verdict and reason are the CLI's words, labelled with the CLI's name; the engine's figures
  are never rewritten by it.

### 4. Issues in the app

Replaces the Twin screens and the assistant panel (mock first; screens below are what the mock
must show).

- **Rail item "SRE agent"** with a badge (count of NeedsAttention issues; amber dot when the
  agent is paused or a CLI problem stops triage).
- **Issues list**: one row per issue: severity, title, context and namespace, verdict chip, age,
  "new" mark, finding count. Filters: context, verdict, state (open, cleared, dismissed). Sorted
  by verdict then severity then age.
- **Issue page**: summary; why it matters (verdict + reason, labelled with the CLI); evidence
  (findings with readings and freshness, links to the objects); What changed before; **Explain
  more** (a question box; each answer is the CLI run on the issue's brief plus the question, tools
  off; answers kept on the issue); actions **Send to Claude** (label uses the chosen CLI's name),
  **Dismiss** (with optional reason), **Snooze** (1 h, 1 day), **Mute this kind here** (a rule:
  detector + namespace/owner).
- **Agent status line** on the list: running/paused, which contexts are watched, last triage,
  coverage.
- Home keeps a compact "Issues" card (top 3 NeedsAttention).

### 5. Send to Claude (handoff)

Reuses P7's handoff (`kubecortex-api/src/ai_cli.rs`, `app/ai_handoff.rs`): the chosen CLI opens in
the dock terminal with a kubeconfig scoped to the issue's context (0600, removed at the end), the
MCP client config pointing at the bridge, and a **starter prompt** built from the issue: title,
verdict, evidence, what changed before, the Explain-more answers so far, and "you have read access
through the kubecortex MCP server; propose changes for the user to confirm". The issue moves to
**Handed off** (kept, still cleared automatically when its findings clear).

MCP gains read tools `sre_issues` and `sre_issue(id)` so an already-open CLI session can pick up
issues by id without a new terminal.

### 6. Settings > SRE agent (replaces Assistant, Twin and the API-key panes)

- On/off, watched contexts (default: none; the user picks).
- CLI for triage, explain and handoff (detected list; none installed shows how to install, no
  download from the app).
- Triage automatically on/off (D6 standing choice; default off until the user turns it on, with
  the text saying what is sent and to whom).
- Send log lines (on/off, max lines), runs per hour, detector thresholds and mute rules.

### 7. Removed

- Assistant panel, its settings, provider/key/vault code (`kubecortex-api/src/assistant`), the
  `kubecortex-llm` crate and its workspace entry, Ctrl+I.
- Twin screens: Home, Incident, Findings, Memory, Policies, Approvals, Activity log; investigations,
  proposals with `Origin::Twin`, memory, budget. Twin core types are renamed/reused where they fit
  (`Finding`, `DetectorKind`, severity, readings); the rest is deleted with their tests (deleting a
  removed feature's tests is not loosening; each removal is listed in the wave plan).
- MCP keeps its propose tools (those are the user's CLI proposing to the app, still useful).

### 8. Prometheus external URL (separate small wave, same branch of work)

Owner, 2026-12-09: "allow user to select the prometheus url themselves". Settings > Context >
Metrics source gets **External URL** (today greyed "later"): URL, auth (none, bearer token, basic,
AWS SigV4 for Amazon Managed Service for Prometheus), a Test button; credentials in the OS keychain
(D7); the Offline switch blocks it (D6 already lists it). `PrometheusEndpoint` gains an external
variant; every metrics read works the same over it.

### 9. New rule F7 (UI)

"No disabled placeholder controls. A control the app cannot perform yet is not shown; a control
that cannot act right now says why next to it and stays clickable to explain." The wave that adds
it lists every greyed control in today's app and either builds or removes it.

## Phase 2: in the cluster (outline, not built here)

- `kubecortex-sre-agent` binary (new crate, headless) runs the same `sre` engine against an
  in-cluster backend, with a read-only ServiceAccount (no Secrets).
- Issues stored in the cluster (a CRD `SREIssue` or a ConfigMap set; to decide), so the desktop
  app shows them for that context instead of running its own engine there.
- Triage runs the CLI inside the agent's container, signed in with a long-lived token the user
  creates (Claude Code: `claude setup-token`), stored as a Secret. Each vendor's terms for running
  unattended on a server are to be checked before this ships.
- Shipped as a Helm chart; Send to Claude still happens on the user's desktop.

## Calls made after the builder check (owner may overrule)

- **What a brief may contain (D7).** Triage briefs, Explain runs and the handoff starter use the
  same masked reads the MCP server and P7's starter already use, and nothing else: object
  identity, status, conditions, events, readings, the What-changed list (kinds, names, revisions,
  times), and log lines through the existing log mask. Never: Secret data, ConfigMap data values,
  env var values, Helm values or manifests, annotations other than a fixed list of known keys,
  tokens. A test builds a brief from a fixture holding all of these and asserts none appears.
- **CLIs in v1: Claude Code and Codex.** Cursor's CLI stays out until its lockdown is solved
  (`kubecortex-agent-cli` marks it `gated`); per F7 it is not shown, not greyed. "Tools off": Claude
  Code runs with every tool disallowed, Codex in its read-only, no-network sandbox with no tools;
  a run whose tool use is detected in the event stream is discarded as `NotTriaged`.
- **MCP proposals keep their current home** (the MCP status-bar indicator and review card from
  `ai-tools.md`), with production ones as pull-request drafts. Removing the twin's Approvals screen
  does not touch them.
- **Manual triage and limits.** An untriaged issue has **Triage now** (counts against the hourly
  limit). Over the limit, issues stay `NotTriaged { reason: "hourly limit reached" }` and are
  queued for the next window, newest first. "Worsened" = severity rose, a new detector kind joined,
  or the finding count doubled; that re-triages once.
- **Grouping precedence.** A finding joins one issue only, by the first key that applies: node
  down/pressure, then missing reference, then failing dependency (Service with no ready pods,
  failing operator condition), then owner. Issue identity = (context, key kind, key object).
- **Prometheus external URL** is its own wave in this work. Background reads to it count under the
  user's standing choice of setting it (D6). SigV4 credentials come from a named AWS profile or
  keys kept in the OS keychain (D7); if signing needs a new crate, that is asked before download.

## Owner questions (to settle before the plan)

Filled in from the owner's answers below.

## Left to the builder

Exact thresholds and their defaults; brief and prompt wording (kept in one file with tests on its
shape); storage format of the issue store (JSON files like the twin's, `schema_version`); wave
split and order (suggested: 1 remove + rename, 2 detectors and grouping, 3 triage and explain,
4 issue screens and handoff, 5 Prometheus URL and F7).
