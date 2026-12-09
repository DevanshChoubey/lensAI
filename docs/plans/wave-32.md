# Wave 32: the SRE agent engine (headless) — Implementation Plan

> Written against the code at `fa49b2d` (Wave 31 merged). Spec: `docs/plans/2026-12-09-sre-agent-design.md`
> sections 1, 2, 5 and "Calls made after the builder check"; wave table row 32.

**Goal:** `kubecortex_api::sre`: 24 deterministic detectors, grouping by cause, What changed before, an issue
store with a lifecycle, auto-resume state, and a read-only MCP outbox. No UI, no model, no cluster writes.

## Findings from reading the code (these change the brief)

1. **There is no twin detector code to recover.** At `6a7bd8c^` the twin's `Engine` is `NotBuilt | Fixture`;
   the detectors (task A8 of `wave-8.md`) were never written. Only `twin/seed.rs` (fixture incidents) and the
   `find_problems` function in `kubecortex_core::problems` exist. `git log --all` (also under the old
   `lensai-api` path) finds no `detect*` file. So the twin's 15 are written new from the table in
   `wave-8.md` ("Detectors"); six of them (CrashLoop, ImagePull, PendingPod, NodeDown, NodePressure,
   RolloutStuck) wrap `problems::find_problems` (rule C5) and keep its tests' provenance. The twin's
   store (`twin/store.rs`: atomic 0600 write, `schema_version`, never overwrite an unreadable file) is real
   and is ported for the issue store.
2. **`kubecortex-kube::changed.rs` is not reachable from `kubecortex-api`** (nothing in the api crate
   calls it; it is a kube-client fetcher, not a pure function). What changed before is therefore a pure
   selection over a `ChangeEvent` input (Helm revisions, GitOps syncs, rollouts, spec changes) that the
   collector fills when a source exists, and says "not recorded" otherwise (never "nothing changed").
3. **Most inputs for the nine new detectors do not exist as rows** (no `deletionTimestamp`, no references,
   no Service load balancer status, no PV phase, no PDB, no operator conditions). Rule C8 forbids widening
   the backend here, so each gets a typed input shape in `kubecortex_core::sre` (the IR-1 to IR-3 pattern),
   the detector is complete and tested over it, and the live collector answers `Unsupported { reason }`
   until the interface request is built. Requests are filed as IR-5 to IR-8 in `docs/interface-requests.md`.
4. The live runner (watch the contexts, tick, hand rows to the engine) is **not** in this wave: the
   engine is a pure function plus a store, driven by whoever owns the clock. The runner needs the IR rows
   above and belongs with Wave 34's wiring. `Resume` (what to restart at launch) is built and tested.

## Inputs, per detector (what runs today)

| Detector | Input (existing read, or new shape) | Live today |
|---|---|---|
| CrashLoop, ImagePull, PendingPod, NodeDown, NodePressure, RolloutStuck | `PodRow`, `DeploymentRow`, `NodeRow`, `EventRow` via `problems::find_problems` | runs |
| OomKill | `OomSighting` (the engine's own log of kills it saw; K-fact: reason `OOMKilled`) | needs the engine's sighting log (collector) |
| Restart | `PodRow.restarts` + `RestartBaseline` | runs; no baseline gives a finding that says "no baseline yet: n of 7 days" |
| ProbeFailing | `EventRow` reason `Unhealthy` | runs |
| HelmReleaseStuck | `ReleaseRow` (status, updated) | runs |
| CertificateExpiry | `CertificateStatus` (IR-1 shape) | Unsupported until IR-1 |
| EventSpike | `EventRate` (warnings in the last hour, baseline) | Unsupported without a baseline |
| RiskyConfig | `WorkloadConfig` (IR-1 shape) | Unsupported until IR-1 |
| VersionSupport | server version + `SupportTable` (shipped empty) | Unsupported: "no support table shipped" |
| PvcNearFull | none (IR-4 declined) | Unsupported, always |
| BrokenReference | `ReferenceCheck` (IR-5) | Unsupported until IR-5 |
| StuckDeleting | `DeletingObject` (IR-6) | Unsupported until IR-6 |
| LoadBalancerNoAddress | `ServiceLoadBalancer` (IR-7) | Unsupported until IR-7 |
| VolumeLost | `VolumeState` (IR-7) | Unsupported until IR-7 |
| DisruptionBudgetBlocking | `BudgetState` (IR-8) | Unsupported until IR-8 |
| OperatorConditionFalse | `OperatorCondition` (IR-8) | Unsupported until IR-8 |
| AdmissionRefused | `EventRow` (`FailedCreate` and the like, message) | runs |
| StuckAfterScheduling | `PodRow` (Pending with a node) + `EventRow` | runs |
| KubeletSkew | `NodeRow.kubelet_version` + `server_version` | runs |

## Decisions that are mine (product choices, listed as owner questions)

- Severities of the nine new kinds: BrokenReference Medium, StuckDeleting Low, LoadBalancerNoAddress Medium,
  VolumeLost High, DisruptionBudgetBlocking Low, OperatorConditionFalse Medium, AdmissionRefused Medium,
  StuckAfterScheduling Medium, KubeletSkew Low.
- Default thresholds (Settings later): stuck deleting 10 min, LB without address 5 min, PDB blocking 15 min,
  operator condition false 5 min, stuck after scheduling 5 min (the existing `PENDING_GRACE`), What
  changed before window 15 min (the mock's History window), issue quiet period 5 min, outbox kept.
- Lifecycle: a **dismissed** issue stays dismissed while its findings continue; when they have been gone for
  the quiet period the dismissal is consumed (Cleared) and a return reopens it. A **snoozed** issue returns
  to Open when the snooze ends if findings still hold. **Muted** is a rule (detector + namespace or owner)
  applied to findings before grouping; an issue left with no findings only because of a mute is `Muted`.
  **Sent** and **picked up** are marks beside the state, not states. A sent issue that clears stays in the
  outbox, labelled Cleared, so the AI tool learns it resolved.
- The outbox lists only issues on **exposed** contexts (the MCP exposure the user chose); a sent issue on an
  unexposed context is withheld. Reading `kubecortex_issue(id)` records the pickup (client, time) on the
  issue: the one store write an MCP read makes. Owner question.

## Tasks (TDD: failing test first)

1. **Core types** (`kubecortex-core/src/sre`): nine new `DetectorKind` variants (ALL 24; the tests that pin 15 are
   extended, not loosened: the first 15 keep their original expected values), `FindingKey::for_subject`,
   input shapes, `Issue`, `IssueState`, marks, `MuteRule`, `ChangeEvent`.
2. **Detectors**, grouped by input: existing-rows (wrap problems; restart; probe; helm; admission;
   stuck-after-scheduling; skew), the five newly-shaped inputs, the routines and the Unsupported ones, with
   a `Coverage` result per detector (Ran / Unsupported { reason } / not-checked rows).
3. **Grouping** with the design's precedence (node > missing reference > failing dependency > owner), issue
   identity (context, key kind, key object), a finding in one issue only.
4. **What changed before**: pure selection, window, cited objects and their owners.
5. **Issue store and lifecycle**: `IssueBook` (pure, injected time) with the transitions above, `persist`
   (atomic 0600, `schema_version`, unreadable file kept), `AgentState` and `resume_plan`.
6. **Outbox + MCP (part two)**: `handoff` text built from the issue with free text through `reads::mask`,
   tools `kubecortex_issues` / `kubecortex_issue`, prompts `issue` / `issues`, resources, the same lock,
   budget and activity checks as `tools/call`, capabilities advertised; Unix-only session code is
   `cfg(any(unix, test))`.
7. Docs: `docs/interface-requests.md` IR-5 to IR-8; per-detector coverage table in the PR.

## Provenance

- **P** (product choice): expected values are hand arithmetic from the threshold stated in the test
  (`derived`).
- **K** (Kubernetes fact), read 2026-12-09: kubelet skew (kubelet never newer than the API server, up to
  three minors older) `https://kubernetes.io/releases/version-skew-policy/`; finalizers and
  `deletionTimestamp` `https://kubernetes.io/docs/concepts/overview/working-with-objects/finalizers/`;
  Pending phase includes scheduling and image pull time
  `https://kubernetes.io/docs/concepts/workloads/pods/pod-lifecycle/`. Everything else K (PV `Failed`, PVC
  `Lost` (that page's phase section was cut off when fetched), event reasons and message wording for
  admission, `Unhealthy`, `OOMKilled`, PDB `DisruptionAllowed`) is marked `pending` in its test.

## As built (2026-12-09)

Part one (detect, group, changes, store, lifecycle, resume) and part two (MCP outbox) are both in this
change. Differences from the plan above:

- `Api::with_sre_issues` is the one door to the book the MCP tools read; the live runner that fills it
  from watches is not built (finding 4). Nothing yet calls `IssueBook::apply_run` outside tests.
- `Inputs` has no live collector. The six wrapped detectors, Restart, ProbeFailing, HelmReleaseStuck,
  AdmissionRefused, StuckAfterScheduling and KubeletSkew need only rows the app already reads; the rest
  wait for IR-1 to IR-8 (`docs/interface-requests.md`) or the engine's own sighting log.
- Cluster free text is masked where it enters a finding (`detect::text`) and the handoff masks again.
- The MCP session counts `prompts/*` and `resources/*` against the same lock, call budget and activity
  log as `tools/call`.
- Open: per-issue Explain-more answers and the triage verdict are Wave 33; the handoff says "not triaged".
