# Wave 8: SRE twin, desktop (detectors, findings, incidents, investigations, memory, policies)

Design: `docs/plans/sre-agent.md`. This wave is the desktop half only; Wave 9 hosts the same engine in a
pod. The twin is **not** the assistant panel (Wave 7): it works unasked on what it detects, but under the
rules as they stand today it **only detects, groups and remembers on its own; a model is contacted and a
change is proposed only when the user presses a button**.

Done when (everything below is under today's rules; what waits is the next section):

- **Detectors and findings need no model.** A closed list of deterministic detectors (table below) runs over
  the same watches the screens use, on contexts the user marked as watched, while the app is open. Every
  finding carries its object, first and last seen, the time it was checked and its freshness. A namespace or
  context that cannot be read is "could not check" with the reason, never healthy (A1).
- **Incidents group findings** by an engine rule and carry them from detection to close, reopening instead of
  duplicating. A restart inside its learned baseline closes its incident with "no action needed" from the engine, no model.
- **Investigate is a button.** Pressing it runs one bounded investigation (tool calls, minutes, tokens) that
  reads through the same `kubecortex-api` reads the screens use and writes a diagnosis in which every claim cites a
  source with its freshness; an uncited claim is shown as "No source", what it could not establish as "Not
  established". No investigation starts by itself, queues, or retries by itself (D6).
- **It only proposes (A10).** A proposal is one of Wave 7's closed `ProposalKind`s, with the engine's own dry
  run, and Approve opens the normal confirmation with `Origin::Twin { incident }`. The twin has no code path
  to confirm, approve or type a protected context's name.
- **Memory** holds baselines (computed by the engine), facts and runbooks (each with a source), editable and
  forgettable, never a secret value (D7). **Policies** hold watch scope, budgets and the switches the mock
  draws; "investigate by itself", "may act alone" and posting are drawn disabled with the rule that blocks them.
- **The twin's state is always honest:** not started, running, paused, budget used up, model unreachable, no
  model, context stale; gaps while the app was closed are stated as unknown.

All in the mock (`design/mock/NOTES.md`: Twin home, Incident, Twin findings, Twin memory, Twin policies, Twin
activity log, and the Wave 8 paragraph; selectors "Twin: ...", "Rules: today (D6, A10)", "Investigation: ...",
"Proposal: out of date"). Mock first (F5): no screen below is built before its state is there.

Task ids (A8 to H8) share their spelling with rules A8, C8, D8 and so on; in this plan a bare rule id always
means the rule, and tasks are called "task A8".

## What ships under today's rules, and what waits

| Capability | Wave 8 | Waits for |
|---|---|---|
| Detectors, findings, coverage, incidents, grouping, baseline verdicts, verification re-checks | Ships. Pure engine code, no model, no network beyond the watched contexts' API servers. | Nothing |
| Watching a context | Ships, started by the user's **Start** (once per session) on contexts marked as watched. Starting the app contacts no cluster (D6). | O2: auto-start at launch needs D6's "starting the app contacts no cluster" reworded |
| Investigation (model) | Ships as a button on an incident (and "Investigate again"). One request chain per press, cancellable (D4), budgets enforced. | O1: starting one from a finding needs D6 changed; "queued", "retries by itself", "resumes when the model answers" (drawn in the mock under "Rules: after the owner's decision" and in web mode) are **not built** |
| Proposals | Ships: Wave 7's closed kinds, dry run, normal confirmation, `Origin::Twin`. | O6: other kinds (renew certificate, memory limit, Helm retry) |
| May act alone | **Not built**; drawn disabled. | O3: A10 reworded; then its own wave |
| Slack and ticket posts, daily report posting | **Not built**; targets are stored, nothing is sent, not even a test. The report is written in the app. | O4: D6, a keychain credential |
| Runbooks | Imported by the user (file or paste). The twin never fetches a URL. | O8 |
| Alert webhooks | Not on desktop (no listener). | Wave 9, O8 there |

## Dependencies (checked against `Cargo.lock` and the tree, 2026-11-29)

- **Wave 7 is a plan, not code** (`crates/` has no `assistant`, `settings` or `Origin`). This wave reuses its
  design and cannot start step 0 until Wave 7 step 0 has merged: `Source`, `ReadLog`, `AnswerBlock`, `Answer`,
  `Proposal`, `ProposalKind`, `review_proposal`, `Origin`, the `Provider` seam and `FixtureProvider`, `ReadTool`,
  `assistant::view::render` and its masking list, `ApiKey`, `SettingsStore`. **Nothing here invents a second
  provider, citation or proposal design.** Investigations inherit Wave 7's O2 and O4 (keychain, `kubecortex-llm`).
- **Wave 6 is a plan too** (no Helm module). The Helm detector and the Helm rollback proposal run on fixtures
  until it merges.
- **No storage crate is in the lock** (no `rusqlite`, `sled`, `redb`). `serde_json` and `tempfile` are in
  the lock; neither is a direct dependency of `kubecortex-core` or `kubecortex-api` today. Plan: atomic JSON files (temp file
  and rename, 0600) through `serde_json`, the directory passed in by `kubecortex-app` (C6), `tempfile` in dev only.
  Naming them adds no download; it is owner decision O5. `jiff` is already direct (no time zone in `kubecortex-api`).
- **Existing inputs.** `kubecortex_core::problems` already derives crash loop, image pull, pending, node down, node
  pressure, rollout stuck and unavailable from `PodRow`, `DeploymentRow`, `NodeRow` and `EventRow`; the detectors
  call it instead of re-deriving (C5). Pod detail (`Api::get_pod`) carries the container last state (an
  `OOMKilled` fixture exists) and the controlling owner. `discover` and `watch_custom` list cert-manager
  `Certificate`s, but only as the server's Table columns (`CustomList`), which are not known to include `notAfter`.
  `node_metrics` and `server_version` exist.
- **Missing inputs** (each is an interface request, C8, filed in `docs/interface-requests.md` by step 0; the
  detector returns `Unsupported { reason }` until it is accepted and built): **IR-1** spec and status fields the rows lack:
  deployment resources, PodDisruptionBudgets (the Wave 4 kind lists do not include PDBs) and a Certificate's
  `status.notAfter`; **IR-2** pod
  metrics (only node metrics exist; the mock's memory baselines and the OOM incident's peak need it); **IR-3**
  ReplicaSet to Deployment owner (pods carry their ReplicaSet owner only; `PodRow` has no owner at all);
  **IR-4** kubelet volume stats (PVC near full: no input, `Unsupported` for the whole wave). TLS expiry is
  not read from Secrets (D7), only from cert-manager `Certificate.status.notAfter` through IR-1.

## Step 0: interfaces (kubecortex-core, kubecortex-api, and the kubecortex-app wiring)

The twin lives in `kubecortex_api::twin` (C2), reads through `Api` like the UI (C5) and calls Wave 7's agent loop; its
gate is `review_proposal`, not upstream's consent step. Cannot start before Wave 7 step 0. It implements every flow below against `FixtureBackend` and
`FixtureProvider`; tasks A8 to E8 fill in the real halves. Closed enums, no `_ =>` (A3), no `Other(String)`.

### Types (kubecortex-core `twin`)

- `DetectorKind` (closed, table below). `Finding { key: FindingKey, detector, object: ObjectRef, context,
  namespace: Option<String>, severity: Severity, first_seen, last_seen, checked_at, freshness: Freshness,
  readings: Vec<Reading>, state: FindingState, incident: Option<IncidentId> }`. `FindingKey` is derived from
  (context, detector, object) so the same condition is the same finding across runs. `Reading { what, value:
  ReadingValue, unit }` is an engine value (an integer, a string or a time: no floats, A8).
  `FindingState { Open, Cleared { since }, Waiting { opens_incident_at } }`.
- `Coverage { context, namespaces: Vec<NamespaceCoverage>, ran_at, freshness }`, `NamespaceCoverage { name,
  result: Checked | NotChecked(NotCheckedReason) }`, `NotCheckedReason { Forbidden, SignedOut, Unsupported
  { reason }, InputMissing { reason }, Paused, NotStarted }`. This is the "What was checked" table.
- `Incident { id: IncidentId, code (INC-nnnn, per-store counter), context, namespace, severity, state,
  findings: Vec<FindingKey>, opened, timeline: Vec<TimelineEntry>, diagnosis: Option<Diagnosis>, proposal:
  Option<Proposal>, suppressed_until: Option<_> }`. `IncidentState { New, Investigating, ProposalReady,
  WaitingOnYou { question }, Monitoring { until }, NoActionNeeded { reason: NoAction::WithinBaseline {..} },
  Reopened, Closed }`. `TimelineKind { Detected, Investigated, Proposed, Approved, Declined, Applied, Verified,
  Closed, Reopened, Waiting }` (the mock's ten). The mock's "Not investigated" is `New`.
- `TwinRun { NotStarted, Running, Paused }` (what the user chose) and `TwinCondition { ContextStale { context,
  since }, ModelUnreachable { since }, NoModel, BudgetUsed { scope }, ContextNotWatchable { context, why } }`
  (what is true). `Api::twin_status()` computes the one badge (precedence: Paused, NotStarted, ContextStale,
  ModelUnreachable, BudgetUsed, NoModel, Running) and lists every active condition for the banner; the UI never
  derives it (C5). `ModelUnreachable` is only ever set by the **result of a user-pressed investigation**; the
  twin does not probe the provider.
- `Investigation`, `InvestigationState { Running { tool_calls, started }, Done, Failed(InvestigationError),
  Stopped }`, `InvestigationError { NotStarted, Paused, Stale { context, since }, BudgetUsed { which }, NoModel,
  Assistant(AssistantError) }` (Wave 7's typed provider errors are reused, not re-spelled).
- `Budget { investigations_per_hour, per_day, tokens_per_day: Option<u64>, tool_calls, minutes }` and
  `BudgetUse`. `ActivityEntry { at, who: Subject, kind: Read | Proposed | Did | Skipped | Noted, context,
  incident, text }`. `ApprovalRecord { id, incident, proposal, origin, decided_by: Subject, decision:
  Approved | Declined { reason }, bound: BoundTo, at, result }`.
- **`Origin::Twin { incident }` is added in this wave** (Wave 7 reserves the slot; Wave 9's text says Wave 9 adds
  it, but the desktop dialog needs it now, so Wave 9 reuses it). `ActionPlan` and `HelmPlan` carry it; the dialog
  says "Proposed by the twin"; the activity log records it.
- **Wave 9 seams:** `ApprovalRecord` and `ActivityEntry` are shaped so Wave 9's `ApprovalRequest` and
  `AuditEntry` extend them (same `BoundTo`, `Subject`, decline reason, `Origin`) and the desktop approve and
  decline are written through the same functions; desktop's `Subject` is `Local` until Wave 9 adds `Caller`. The
  twin's reads go through one `Identity`-free `Api` path now, which Wave 9 wraps with `Identity::Twin`.

### The engine (kubecortex-api `twin`)

- `Api::twin_start()`, `twin_pause()`, `twin_resume()`, `twin_status() -> TwinView`, `twin_findings(filter)`,
  `twin_coverage()`, `twin_incidents()`, `twin_incident(id)`, `twin_investigate(id) -> InvestigationTicket`
  (`poll()` gives steps and the result; `cancel()`), `twin_review(id) -> Ticket<ProposalReview>` (Wave 7's
  `review_proposal`), `twin_decline(id, reason)`, `twin_activity(filter)`, memory calls (below), and policy calls
  through the settings store. Each returns a `Ticket` or reads a `Watch`-style slot polled per frame (D1).
- **Only user entry points reach the model:** `twin_investigate` is the single function that can call a
  `Provider`; nothing in the tick, the detectors, the store or `twin_start` holds a `Provider`. A test enforces
  this by construction (the engine's tick type has no provider field) and by a recording `FixtureProvider` (D6).
- Detectors are pure functions: `detect(kind, &Inputs, now, &Thresholds) -> DetectorOutput` over rows the
  engine already holds, sorted output (A7), `Clock` injected (C6). The runner evaluates on each watch update and
  on a 60 s tick; it opens its own `Watch`es through `Api::watch_*` for each watched context and namespace, caps
  them (5 streams per context), and cancels them on pause, unwatch, context removal and quit (D4).
- `TwinStore::open(dir)`: `incidents.json`, `findings.json`, `memory.json`, `activity.jsonl`, `budget.json`,
  `heartbeat`, each with a `schema_version`; unreadable file is a `TwinIssue` shown on Twin home and the file is
  not overwritten. Written only through the store (atomic, 0600). Policies live in `settings.toml` (Wave 7 store,
  keys `twin.watched`, `twin.namespaces`, `twin.budget.*`, `twin.notify.*`; unknown keys survive).

## Detectors (closed list; each deterministic, fixture-tested, `Unsupported` when its input is missing)

Provenance of a threshold is **K** (Kubernetes behaviour: the task owner records the documentation URL and the
date read; until then the case is `pending`, A6) or **P** (a product choice, taken from the mock, changeable by
the owner, shown in Policies; the test's expected value is hand arithmetic from the stated number, written in
the test, `derived`). Defaults are not cited from memory.

| Detector | Input | Rule | Threshold |
|---|---|---|---|
| CrashLoop | `PodRow.status` via `problems` | status word `CrashLoopBackOff` | none; status word K |
| ImagePull | same | `ImagePullBackOff` or `ErrImagePull` | none; K |
| PendingPod | pod phase, `FailedScheduling` events | finding after `PENDING_GRACE` (5 min, existing); an incident only after 15 min | 5 min existing (P); 15 min P (mock: "opens an incident after 15 minutes") |
| NodeDown | `NodeRow` Ready False or Unknown | held, then finding; "Unknown" says the kubelet stopped reporting | held 60 s P; meaning of Unknown K |
| NodePressure | `NodeRow` pressure True | held | 5 min P |
| RolloutStuck | `DeploymentRow` conditions | `problems`' rollout, replica failure, unavailable | none; K; unavailable held 2 min P |
| OomKill | pod detail container last state, for pods whose restarts rose | reason `OOMKilled`, 3 or more distinct kills seen in 2 h | 3 in 2 h P (mock INC-0410); a kill is counted only when the twin saw it, so kills while the app was closed are unknown, not zero |
| Restart | `PodRow.restarts` against a baseline | any restart is a low finding; inside the baseline's range the engine closes its incident at once with "no action needed" (the mock's INC-0412); above it, the incident stays open | baseline needs 7 days of readings (P); fewer: the incident stays open saying "no baseline yet: n of 7 days", never a guess |
| ProbeFailing | events reason `Unhealthy` | count in a window | 10 in 10 min P; reason string K |
| HelmReleaseStuck | Wave 6 release Secrets' **metadata labels only** (name, revision, status; no data decoded), **snapshot** (no watch), re-read every 5 min; not listable: could not check | status pending-install, pending-upgrade, pending-rollback or failed | pending over 10 min P; status words K |
| CertificateExpiry | cert-manager `Certificate.status.notAfter` | before now plus 30 days; kind not served: `Unsupported { "cert-manager not installed" }`; TLS Secrets never read | 30 days P (mock); other certificates "not checked", said so |
| EventSpike | warning events per hour against a baseline | above 3 times the upper bound and at least 20 an hour | P; needs a baseline |
| RiskyConfig (routine, daily) | IR-1 | one replica, no PDB, container without a limit; info severity, never opens an incident | `Unsupported` until IR-1 |
| VersionSupport (routine, daily) | `server_version` and a provider table | table entry says end of support; no entry: "unknown, not fine" | the table needs provenance (provider docs, date); shipped empty |
| PvcNearFull | IR-4 | none | `Unsupported` all wave |

- **Severity** is a fixed engine table per detector (P), and an incident takes its findings' maximum: high for
  CrashLoop, RolloutStuck and NodeDown; medium for ImagePull, PendingPod, NodePressure, ProbeFailing, Helm stuck
  and CertificateExpiry (high within 3 days); low for Restart, OomKill and EventSpike. It reproduces all seven
  incidents in the mock (0411 and 0414 high; 0413, 0408 and 0409 medium; 0412 and 0410 low); impact is not weighed.
- **Daily health report** and the routine checks run on a schedule of the injected `Clock` while the app is
  open, from findings only, written in the app (engine text). They are not posted anywhere (O4).
- **Not verified, shown as such:** whether `PENDING_GRACE` and the 15-minute incident delay fit real clusters,
  and whether events outlive an hour (the cluster decides; the baseline reads the twin's own readings, so a
  baseline's "days of coverage" is the number of days the app was actually open).

## Findings and incidents

- **Finding lifecycle:** appears when its rule holds for its hold time (`Waiting` until then); `Open` while seen
  on each run; `Cleared { since }` after two consecutive runs without it; dropped after retention. A context or
  namespace that cannot be read produces coverage rows, not findings, and its earlier findings are marked stale
  (A2), not cleared. A finding from a dropped watch shows "Stale since", never current.
- **Grouping (engine, deterministic):** key is (context, namespace, controlling workload). A pod's workload comes
  from its owner chain (pod detail, plus IR-3 for ReplicaSet to Deployment); a node finding groups by node; a
  Deployment finding joins the pods it controls. Where an owner is unknown the finding is its own incident:
  **never grouped by name similarity**, never guessed. Wrong grouping costs a duplicate, not a wrong number.
- **Incident opening:** every finding opens an incident at once (pending pods after 15 min); a restart inside its
  baseline is closed with its reason in the same step. A reappearing finding with the same group key reopens a
  closed incident within 7 days (P), keeping its history; later it opens a new one.
- **Transitions** (every one is a timeline entry with the actor "the twin", "you" or "the engine"):
  `New` (Detected) -> `Investigating` (pressed Investigate) -> `ProposalReady` | `WaitingOnYou` (a runbook says ask
  first: the mock's INC-0413) | `NoActionNeeded` (investigation said so, or the baseline check did) -> on Approve:
  Approved, Applied, then `Monitoring { until }` (re-check after 5 min P; findings gone: Verified) -> `Closed`
  after the signal stays clear for 1 hour (P, mock). Decline needs a reason, suppresses the same proposal for 24
  hours (P) and keeps watching. A re-check that still fails sets `Reopened`.
- **Out of date:** Approve re-runs `review_proposal` (Wave 7: the dry run and the bound resource version or Helm
  revision, A5). If the object moved the result is `Moved`; the incident shows "Proposal out of date" (the mock's
  state) and offers Investigate again, which is a model call and so a button. Nothing is ever applied against a
  newer version.

## Investigations (the only model use)

- **Start:** the Investigate button, "Investigate again", and Retry after a failure. Preconditions, computed in
  `kubecortex-api` and drawn as the disabled reason: twin running, context watch live (not stale: no investigation from
  old readings), model set up (Wave 7's `AssistantStatus`; the twin uses the assistant's provider and key, O12),
  budget left. Otherwise `InvestigationError`, nothing queued.
- **What it reads:** Wave 7's `ReadTool` set unchanged (pods, pod, workload, nodes, events, bounded pod logs under
  Settings > Assistant "Logs to the model", Helm releases and changes, network policies, topology, problems, secret
  and ConfigMap key **names**), plus twin-only reads over its own store: `IncidentFindings`, `Baselines` and
  `Runbooks` (the runbook text the user imported is sent; the start panel says so). No Secret values, Helm values,
  terminal text or YAML documents (D7); one function, `view::render`, turns reads into model text (Wave 7).
- **Citations:** identical to Wave 7: each tool result starts with its source id; claims end in `[sN]`; the engine
  keeps the `ReadLog`; a claim whose ids are all in the log becomes `Claim`, otherwise `Unsourced` ("No source");
  what the model says it could not establish becomes `NotEstablished`. The evidence table is the `Claim`s with
  their cited objects, source and read time; freshness per row is the source's. `oldest` sets the stale banner. The
  engine proves a cited source exists and its freshness; it does **not** prove the source supports the claim.
- **Budgets:** per investigation (default 20 tool calls, 6 minutes, 16 KiB per result, Wave 7's cap), per hour and
  per day (counted per context), and tokens per day **only if the provider reports usage** (unverified for the
  `kubecortex-llm` types); otherwise the meter says "not reported" and the other limits still bind. **No dollars:** a
  price would need provenance, so spend is tokens, or dollars only from a price the user types (O11).
- **Output:** `Diagnosis { blocks: Vec<AnswerBlock>, oldest, reads: Vec<Source>, budget_used }` and zero or one
  `Proposal`. The engine accepts a proposal only if its kind is in `ProposalKind` and its target is an object the
  incident's findings or cited sources name; then `review_proposal` runs the dry run, and a refused dry run drops
  the proposal ("no proposal: dry run refused: reason"). Anything else the model suggests is diagnosis text with no button.
- **Stop** cancels the request and the reads (D4) and writes nothing. Pause cancels a running investigation the
  same way. **Prompt injection (D5):** logs, events and annotations are delimited data; the injection script from
  Wave 7 is reused, and its worst case is a misleading proposal that still needs a dry run and a human.

## Memory

- **Stored** (`memory.json`, per context name): **baselines** (workload, measure, low and high, window, days of
  coverage, source "detector readings", updated; computed by the engine from daily min and max aggregates, never
  by a model, no raw samples kept); **facts** (text, source: an incident code, "you", or a runbook; how it got
  here: Confirmed, You told it, From a runbook, Learned); **runbooks** (title, source label, text up to 64 KiB,
  read time, used by). A fact exists only with a source; a fact the model proposes at the end of an investigation
  is **kept only when the user presses Remember outcome** (AI proposes, human confirms); a fact the user types
  in Memory is "You told it". Facts from assistant chats are not built (Wave 7 keeps conversations in memory only).
- **D7:** memory never holds a secret value. Baselines are numbers; model-derived facts come from `view::render`
  output; text typed or imported by the user passes the Wave 7 masking list (Bearer, `password=`, JWTs, PEM
  blocks, URL userinfo, ...) and a hit is **refused with the reason, not stored**. The list is a heuristic and
  the pane says so. Memory is not logged (D8) and is stored 0600 beside the settings.
- **Forget:** removes the item, rewrites the file atomically, and records a tombstone holding only the reading
  key (for example `baseline:checkout-api:restarts`), never the text, so the same reading is not re-learned.
  **Edit** saves the user's change as a note from you, source "edited by you", and stops the engine updating that
  baseline until the user resets it. Test: after Forget, no byte of the old text is in any file.
- **Retention (defaults, O7):** baselines a rolling 14 days; facts and runbooks until forgotten; incidents,
  findings and activity 90 days (the same number Wave 9 uses for its audit log). The user can delete the `twin`
  directory; an in-app "delete all twin data" is not in the mock and not built.

## Policies (what each control in the mock does)

- **Watch this context / Watch namespace:** the set of contexts and namespaces the runner opens watches on; a
  forbidden namespace (a `Forbidden` or partial result of the same list, A1) or a signed-out context is shown disabled
  with the reason and counted as could not check. Turning watch on does not start anything until Start is pressed
  (D6). Keys `twin.watched`, `twin.namespaces`.
- **Budgets** (per context): investigations per hour and per day, model tokens per day (thousands), tool calls
  and minutes per investigation. Validated (at least 1, upper caps in code); stored; enforced as above.
- **Investigate new findings by itself, May act alone:** drawn disabled with the rule (D6, A10). No setting key.

## Twin state machine

`NotStarted` (every launch) -> Start -> `Running` <-> Pause/Resume -> `Paused`. While `Paused` or `NotStarted`
nothing is watched, detected or investigated, every finding shows its last time as not current, and a running
investigation is cancelled. Resume or Start re-lists, runs every detector once, and records the gap ("not
watched 13:40:02 to 14:02:10"). A heartbeat file every 60 s lets the next launch say how long the app was
closed ("not watched yesterday 18:42 to 09:12: unknown, not absent"; a crash makes the gap start at the last
heartbeat, stated as "at least"). Conditions (stale context, model did not answer, no model, budget used up)
are layered on top; the shift summary on Twin home is computed from stored incidents and the activity log.

## Notifications (only what the mock shows)

Twin home, the rail badge (open incidents, red if any is high) and the incident list. Slack and ticket fields are
stored; no post is made (O4). No OS toasts or sound: not in the mock.

## kubecortex-app wiring and fixtures

- Step 0 wires: the rail item and badge, `W`, the twin sidebar, palette entries ("Go to Twin", "Findings",
  "Memory", "Policies", "Activity log", "Start the twin", "Pause the twin"), keymap, Esc on an incident back to
  Twin, cite links to the objects' screens, the Approve path into the existing confirmation dialog (the dialog
  already has the "Proposed by" line from Wave 7). App tests open each screen.
- **Fixtures:** `FixtureBackend` serves the mock's staging-eu scenario (payments-gateway crash loop after Helm
  revision 15, NotReady node, image pull, stuck Helm release, restart inside baseline, OOM, expiring cert,
  forbidden `kube-system` and `monitoring`, signed-out edge-lab); `FixtureProvider` gets a twin script per mock
  incident (diagnosis with citations, a proposal, "ask first" from a runbook, no-action, timeout) and the
  injection script. Fixture data is fictional (E7); canary values (Wave 7's) are added to events, logs and runbook text.
- upstream stubs: `UpstreamBackend` methods for IR-1 to IR-3 return `Unsupported { reason: "not wired yet" }`.

## Tasks (after step 0)

| Task | Owns | Needs |
|---|---|---|
| A8. Detectors, finding lifecycle, coverage, grouping, severity, incident state machine, baseline verdicts | `kubecortex-core/src/twin/`, `kubecortex-api/src/twin/detect*.rs` | step 0 |
| B8. Runtime: runner, watches, tick, status and conditions, start/pause, heartbeat and gaps, budgets counters, `TwinStore` | `kubecortex-api/src/twin/{runner,store,budget}.rs` | step 0 |
| C8. Investigations: twin tools, loop over the Wave 7 provider, diagnosis and citation parsing, proposal checks, verification re-check, stop | `kubecortex-api/src/twin/investigate/` | step 0, Wave 7 A7 and B7 |
| D8. Memory: baselines, facts, runbooks, edit, forget and tombstones, credential refusal | `kubecortex-api/src/twin/memory/` | step 0, Wave 7 masking |
| E8. Policies and settings keys, namespace scope, budget validation | `kubecortex-api/src/twin/policy.rs`, settings keys | step 0, Wave 7 C7 |
| F8. Screens: Twin home, Incident, Findings, Memory, Policies, Activity log, rail, sidebar, every mock state | `kubecortex-app/src/screens/twin/` | step 0 |
| G8. Adversarial suite, by a different agent than B8 and C8: no model call without a press, canaries, cannot approve, injection, forget leaves no trace, stale and budget refusals | `kubecortex-api/tests/twin_*.rs`, `kubecortex-app` D6 test | step 0, then B8, C8 |
| H8. Close-out: IR-1 to IR-4 decisions built or recorded `Unsupported`; check `ApprovalRecord` and `ActivityEntry` against Wave 9's shapes | `docs/interface-requests.md`, `kubecortex-api` | A8 to F8 |

A8, B8, D8, E8 and G8 start together; C8 needs Wave 7's provider; F8 runs on fixtures. Every UI task renders a
PNG of each mock state of its screen and compares it with the mock before merge.

## Tests (E, A6)

- **D6, no unattended model call:** with a recording `FixtureProvider`, run N frames with watches delivering, a
  detector tick, start, pause, resume, a stale context and a context switch: zero provider calls. Press
  Investigate: at least one. Budget used up, stale, paused, no model: zero calls and the typed reason.
- **Cannot act:** the injection script proposes a delete; nothing runs until `Confirmation` is built in
  `kubecortex-app`; `twin` has no function taking a `Confirmation` (a test greps its public surface); protected
  contexts still need the typed name; the review is refused on a switched context and when the object moved (A5).
- **Detectors:** one fixture per row of the table, boundary cases at the threshold (59 s and 61 s for a 60 s
  hold), clearing, reappearing, stale input, forbidden namespace (coverage row, no finding), same input in any
  thread count gives identical output (A7). Expected values are `derived` (hand arithmetic from the stated
  threshold); K cases are `pending` until the owner records the documentation URL and date. A8's "no baseline"
  and "cert-manager missing" cases assert `Unsupported`, never an empty list.
- **Grouping:** two pods of one Deployment and the Deployment form one incident; a pod with an unknown owner is
  its own; two same-named pods in different namespaces never merge.
- **Citations and freshness:** as Wave 7 (unknown id becomes `Unsourced`; `oldest` sets the banner; a stale
  source sets it even if the model omits it). Proposal for an object no finding names is rejected.
- **Memory:** canaries typed as a fact or imported in a runbook are refused and absent from every file and log;
  Forget leaves a tombstone with no text; Edit pins a baseline; a corrupt file is a `TwinIssue`, not overwritten.
- **Lifecycle and state machine:** an injected `Clock` drives debounce, 2-run clearing, verification at 5 min,
  close at 1 h, reopen within 7 days, decline suppression for 24 h, heartbeat gaps (including a crash).
- **Store:** atomic write survives a kill between temp file and rename; unknown `schema_version` is refused.

## Rules this wave leans on

- **A1, A2, A3, A4, A5, A10:** could-not-check and `Unsupported` over empty; stale never live; closed enums; the
  same gate, bound to the object version; no autonomy. **A6, A7, A8:** provenance on every expected value;
  deterministic output; no floats (the rule A8, never task A8).
- **C2, C3, C5, C6, C8:** no new trait (detectors are functions over a closed enum); status and severity computed
  in `kubecortex-api`; injected `Clock`; IR-1 to IR-4 through `interface-requests.md`.
- **D1 to D4, D5, D6, D7, D8:** tickets and cancellation; events and logs are untrusted; model only on a press;
  no secret values in memory, stores or logs.

## Rule conflicts and wording found

- **D6** says network goes only to contexts the user opened, auth plugins and explicit user actions, and that
  starting the app contacts no cluster. Always-on detection on watched contexts, auto-investigation, posts and URL
  fetches all need it reworded; today's plan keeps to the letter (Start, Investigate buttons). The mock
  contradicted it (investigations started, queued and retried by themselves; the daily report was posted while
  "routine checks are not"); fixed in this wave's mock pass, the old behaviour kept for web mode and "after the
  owner's decision".
- **A10** speaks only of the assistant and the MCP server. It needs a sentence for the twin's proposals, and for
  autonomy before "may act alone" can exist.
- **Mock vs plan:** (1) incidents INC-0408 (renew certificate), INC-0410 (raise memory limit) and the Helm retry
  are proposal kinds outside Wave 7's closed list (O6); (2) memory baselines for pod memory need IR-2; INC-0408's
  `notAfter` needs IR-1; the Helm detector reads release metadata only, and the mock's INC-0411 evidence was
  changed to cite objects, not a values change (D7); (3) the
  Home budget meters show one context's numbers, the app shows the active context's (budgets are per context);
  (4) the mock's past "approved by you" entries for those kinds are fixture history only.
- **Wave 9 says it adds `Origin::Twin`;** this wave does, Wave 9 reuses it.
- **C3 (one trait per seam):** no new trait here; Wave 7's `Authenticator` and `Provider` remain.

## Not verified in this wave

- Any model over the network (as Wave 7); that a diagnosis is correct (the engine checks citations, not truth);
  provider usage reporting for token budgets; frame time of Twin home with many incidents.
- Real clusters: detector thresholds (P), owner-chain grouping, OOM counting across restarts, cert-manager shapes
  on several versions, the 60 s tick under 5 contexts of 10,000 pods (D10 budget to measure in task B8).
- K-labelled thresholds until the owner records documentation URLs and dates; the version end-of-support table.
- Local time-zone handling for "resets at 00:00" and the daily routine across a DST change.
- That Wave 6 and Wave 7 land as planned; nothing here ran on a live cluster.

## Owner decisions needed (each with a default)

1. **O1, D6:** keep model contact to a button press (default). Alternative to decide later: auto-investigate
   severity high on watched contexts within budgets, which also needs the "queued" and "retry" states built.
2. **O2, start:** press Start once per session (default) or auto-start watched contexts at launch (D6 reworded).
3. **O3, A10:** reword for the twin's proposals now; autonomy stays off and unbuilt (default).
4. **O4, notifications:** not built (default). To build: D6 reworded, a Slack or ticket credential in the keychain
   (Wave 7 O2), a posting client, and the mock's "Send test" and daily-report states.
5. **O5, dependencies:** name `serde_json` (and dev `tempfile`), both already in the lock, in `kubecortex-core` and
   `kubecortex-api` (default); no SQLite. Declining means hand-written JSON, which is a worse risk.
6. **O6, proposal kinds** beyond Wave 7's: renew certificate, set a memory limit, retry a Helm release (default:
   not in Wave 8; the incident shows the fix as diagnosis text, no button). Each needs a `prepare` with a dry run.
7. **O7, retention:** 90 days for incidents, findings and activity; 14 days of baseline; facts until forgotten.
8. **O8, runbooks:** import only (default) or fetch from a URL (D6, credentials for private wikis).
9. **O9, interface requests IR-1 to IR-4:** build IR-1 to IR-3 as small `kubecortex-api` reads (default); IR-4 declined
   (needs a kubelet stats path), PVC detector stays `Unsupported`.
10. **O10, thresholds:** accept the P values in the detector table as defaults, editable later.
11. **O11, model spend:** tokens only, dollars only from a price the user types (default).
12. **O12, provider:** the twin uses the assistant's provider, model and key (default), not a separate one.
13. **O13, order:** Wave 7 step 0 merges before this wave's step 0; Helm detector waits on Wave 6 or runs on fixtures.
14. **O14, how an approved change lands (decided by the owner, 2026-11-29): a pull request for objects managed
    from Git, the confirmation gate for everything else.**
    - **Managed objects:** an object carrying a GitOps manager's marks (Argo CD tracking label or annotation,
      Flux kustomize or helm labels) or owned by a Helm release is never written directly by a twin proposal.
      The proposal is a patch against the source repository: shown as a diff, with "Copy patch" (no
      credentials) and "Open pull request" (one human click, outward-facing, never automatic, never retried).
    - **Everything else** (restart, delete a stuck pod, cordon, scale an unmanaged workload, an emergency Helm
      rollback the user picks explicitly): the normal confirmation, bound to the object version, as today.
    - **Unknown source:** when the manager is known but the repository, path or file cannot be resolved, the
      proposal says so (`Unsupported { reason }`, A1) and offers the copied patch only; it never falls back to a
      direct write. A manual override to write directly is a separate, Destructive confirmation that names the
      manager and says the change will be reverted or reported as drift.
    - **Costs:** a closed `ProposalKind::GitPatch` (or a `Delivery { Gate, PullRequest }` on the proposal),
      frozen in Wave 8 step 0; manager and repository detection in `kubecortex-api`; a git host credential in the
      keychain (Wave 7 O2, D7: never logged, never sent to the model); the PR client (GitHub first, others
      `Unsupported`). Mock states before code (F5): managed proposal with patch, PR opened, PR refused by the
      host, source not resolved, direct-write override dialog.
    - **Wave 9 approvals** follow the same split: an approved managed change opens the PR as the approver.

**Decided 2026-11-29** on the owner's delegation: see `docs/plans/decisions.md`.

## Step 0 as built (partial)

Status: **kubecortex-core types and the kubecortex-api engine surface are built on fixtures; kubecortex-app wiring
(rail, `W`, sidebar, palette, placeholders, PNGs) is NOT built.** It is the open row below.

### Built

- `kubecortex-core::twin`: closed enums and records for incidents, findings (`DetectorKind`, `FindingKey`),
  coverage, investigations (`InvestigationError`), budget (default 6/hour, 20/day, 20 tool calls,
  6 minutes), activity, memory (`Fact`, `Runbook` with `ask_first`, `Baseline`), policy
  (`PolicyChange`), the `Landing` / `LandingOutcome` seam (O14), `TwinView` and `TwinBadge`
  (precedence: Paused, NotStarted, ContextStale, ModelUnreachable, BudgetUsed, NoModel, Running),
  `TwinError`, and `Origin::Twin { incident }`.
- `kubecortex-api`: `Api::{with_twin_seed, with_twin_store, twin_tick, twin_tick_handle, twin_status,
  twin_start, twin_pause, twin_resume, twin_findings, twin_coverage, twin_incidents, twin_incident,
  twin_investigate, twin_review, twin_decline, twin_landing, twin_copy_patch,
  twin_open_pull_request, twin_activity, twin_approvals, twin_memory, twin_add_fact,
  twin_import_runbook, twin_remember_outcome, twin_forget, twin_edit_baseline,
  twin_reset_baseline, twin_policy, twin_set_policy}`; exported `InvestigationTicket`,
  `InvestigationPoll`, `TwinTick`, `TwinStore`, `Loaded`, `SCHEMA_VERSION`, `TwinSeed` (fixtures).
  Confirming a twin-origin plan records its outcome on the incident (`actions.rs`, `helm.rs`).
- `kubecortex-app`: only the `Origin::Twin` arm of the confirmation origin line ("Proposed by the twin").

### Deviations

- The twin has its own proposal registry; a twin proposal cannot be reviewed as an assistant one.
- A proposal is accepted only when a finding names its target (same name, or an owned-name prefix).
- Policies are in memory; settings keys are task E8.
- `ResourceKind` has no Certificate or HelmRelease, so findings name the Secret or Deployment and
  carry the real kind in a reading. Cert and memory-limit fixes are shown as text (O6).
- Budget upper caps are engine choices: 60/hour, 500/day, 100 tool calls, 60 minutes.
- Seeded incidents INC-0412..0410 (the NoActionNeeded, Monitoring and closed ones) lack diagnoses.
- Real clusters: `twin_start` returns `Unsupported "not built yet"` (halves A8-E8).
- `twin_copy_patch` / `twin_open_pull_request` return `Unsupported "not built yet"` when the
  landing is a patch or pull request (O14 seam); no mock screens were built for these states.

### Engine close-out (wave7c/s8b-twin-tests)

Built after the partial merge, on fixtures, by a different agent than wrote the engine:

- **Tests** (all `derived`, hand-written from this plan and the mock; none copies engine output):
  `kubecortex-core/src/twin/tests.rs` (detector severities and incident rule, list completeness, `FindingKey`
  determinism over a grid of 810 inputs, badge idleness); `kubecortex-api/src/twin/tests.rs` (badge precedence over
  every subset of the four conditions, budget windows, budget bounds, namespace and context scope, `Landing`
  for every `ProposalKind` and manager, `names_target`, the store: corrupt, newer and zero schema version,
  0600, atomic write, heartbeat); `api/tests_twin_engine.rs` (the seven severities, the rail count 6 and 2,
  Git states, policies, injection, the twin scripts, IR stubs); `api/tests_twin_store.rs` (corrupt and newer
  files on Twin home, 0600, Forget leaves no byte, credentials absent from files and log).
- **FixtureScript variants:** `TwinNodeCordon` (INC-0414), `TwinNoAction` (INC-0412), `TwinTimeout` (model
  unreachable after six minutes, never retried). The ask-first case (INC-0413) needs no script: it is the
  runbook, with `AnswerAndProposal` plus no proposal.
- **IR-1 to IR-3:** `ClusterBackend::{workload_config, certificates}` (IR-1), `pod_metrics` (IR-2),
  `pod_controllers` (IR-3), with the frozen types `WorkloadConfig`, `CertificateStatus`, `PodUsage`,
  `PodController` in `kubecortex-core::twin`. The trait default and `UpstreamBackend` answer
  `Unsupported { "not wired yet" }`. The fixture backend inherits that default: no fixture reads added.
  Rows in `docs/interface-requests.md`.

Defects the tests found, each fixed after a failing test:

1. `names_target` accepted a proposal for a pod named like the workload (`DeletePod payments-gateway` while
   findings name `payments-gateway-...` pods and the Deployment) and for a short node name (`Cordon ip` when
   a finding names `ip-10-4-1-90...`). Pod, node and delete targets now match by kind and exact name; only
   Restart, Scale and Helm rollback may name the owner of a named pod.
2. `twin_copy_patch` refused (`Refused`) for `SourceNotResolved`, against O14 and the mock's "unresolved"
   state, where Copy patch is the only way forward. It is now the seam (`Unsupported "not built yet"`), and
   Open pull request is still refused.
3. A schema-2 file whose items this version cannot parse was reported "is not valid" instead of "schema
   version 2 is not one this version reads". The version is now read first.
4. An investigation whose only proposal was dropped (injection, or a declined one) closed the incident as
   "no action needed". It now waits on the user (`WaitingOnYou`) with the reason in the timeline; the
   plan's "no action needed" is for "investigation said so" or the baseline check only.

### Open rows

- kubecortex-app: rail item and badge, `W`, twin sidebar, palette entries, keymap scope, Esc back,
  cite links, Approve into the existing dialog, placeholders for home, incident, findings,
  memory, policies, activity; app tests; PNGs compared with the mock. **Not done** (other agents).
- Fixture-backend read additions for IR-1 to IR-3 (the fixture inherits `Unsupported`).
- **Pending, the plan does not say** (a test would only copy the engine): the severity and incident rule of
  `VersionSupport` and `PvcNearFull`; CertificateExpiry "high within 3 days" (`DetectorKind::severity` takes no
  date, so the escalation cannot be expressed until the detector exists, task A8); whether a context that
  cannot be watched (`ContextNotWatchable`) should change the badge (the precedence list omits it, so it does
  not); the budget upper caps (60/hour, 500/day, 100 calls, 60 minutes are engine choices).
- **Store gaps against the plan:** `budget.json` is not written (spend is in memory, so a restart forgets the
  hour's presses); `activity.jsonl` lines carry no `schema_version`; the twin directory's own mode is not set.
- **Not built, no mock-first screen yet:** the direct-write override for a Git-managed object (a separate
  Destructive confirmation) and the PR host refusal states.
