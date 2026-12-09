# Roadmap

Each wave: freeze interfaces first (step 0, rule C8), then parallel tasks, each screen built only
after it is in the central mock (`design/mock/index.html`). Gates green before every merge.
Nothing is pushed or filed upstream without the owner.

| Wave | What | Mock |
|---|---|---|
| 1 | Shell (rail, sidebar, tabs, freshness line, scope), kubeconfig contexts, live Namespaces and Pods, demo mode | in mock |
| 2 | Confirmation gate (A4, A5) with dry run; delete pod; pod detail (overview, YAML read-only, events); logs stream with dropped-lines marker | in mock |
| 3 | Deployments (scale, restart, rollout state), Nodes (cordon, drain), Events, Problems, command palette, keyboard map | in mock |
| 4 | Other kinds (StatefulSets ... Roles), Secrets with confirmed reveal, custom resources, Overview with metrics | in mock |
| 5 | Edit YAML (replace bound to the resource version, diff, dry run), terminals dock (pod exec, node shell), port forwards | in mock |
| 6 | Helm releases (history, diff, rollback, uninstall), topology | in mock |
| 7 | Assistant panel (reads, cites, proposes through the gate), settings, lock | in mock |
| 8 | SRE twin, desktop: detectors, findings, incidents, investigations, memory, policies (`docs/plans/sre-agent.md`) | in mock |
| 9 | Web / in-cluster mode and Helm chart; twin in-cluster | in mock |
| 31 | Remove the assistant and the SRE twin; keep the masked reads (`kubecortex_api::reads`) and the finding types (`kubecortex_core::sre`) (`docs/plans/wave-31.md`) | in mock |
| 32 | SRE agent engine: detectors, grouping, issue store, MCP outbox (`docs/plans/2026-12-09-sre-agent-waves.md`) | in mock |
| 33 | Triage and explain: brief builder, command runner, verdict parser | in mock |
| 34 | SRE agent screens and Settings > SRE agent | in mock |
| 35 | Push: Claude Code channel on the MCP server; Windows transport | in mock |
| 36 | Prometheus External URL, F7 sweep, field manager rename | in mock |
| 37 | Survey features 1 to 4: History, References, new detectors in Problems, Problems by cause | in mock |
| 38 | Survey features 5 and 6: network Path tab, Traffic section | in mock |
| 39 | Survey features 7 to 10: Upgrade check, Certificates, Best practice, Helm Hooks | in mock |

Wave 7 (the assistant) and Wave 8 (the SRE twin) were removed in Wave 31 (owner decision
2026-12-09, `docs/plans/decisions.md` P13). Waves 31 to 39 are `docs/plans/2026-12-09-sre-agent-waves.md`.

Owner decision (2026-11-29, `docs/plans/wave-8.md` O14): a twin proposal for an object managed from
Git (Argo CD, Flux, Helm) lands as a pull request or a copied patch, never a direct write; everything
else goes through the normal confirmation. Applies to Wave 9 approvals too.

Rule changes the owner must agree before waves 8 and 9 ship: D6 (model contacted without a user
action) and A10 (opt-in autonomy). Until then the twin is propose-only and only runs on contexts
the user marks as watched.

## Progress log

- 2026-11-29: Wave 1 step 0 (8d2164d). Tasks D (theme), C (fixtures), B (upstream backend), A
  (ages, paths) merged; duplicate kubeconfig reader removed (bff68d6). Task E (shell) and the
  twin mock in progress.
- 2026-11-29: Twin screens mocked (529d490). Wave 2 step 0 merged (c367ed2): confirmation gate,
  pod detail, events and log stream interfaces, fixtures. Task E (shell) merged; its test updated
  for the Wave 2 `Scenario` fields (4db54e4). In progress: Wave 1 Task F (Namespaces and Pods
  screens), Wave 2 Task G (upstream actions and reads). H, I, J start after F.
- Owner to decide: the `demo` feature of `kubecortex-app` is on by default so `cargo run -- --demo`
  works; release packaging (Wave 9 at the latest) must build with `--no-default-features`.
- 2026-11-29: Wave 2 Task G merged (real delete pod, pod detail, YAML, events, logs over
  upstream; not yet run on a live cluster). Wave 1 Task F merged after a screenshot review
  against the mock (5d387e1): Wave 1 is complete. Every UI task now renders PNGs of its states
  and is compared with the mock before merge. In progress: Wave 2 H (confirm dialog) and I (pod
  detail); J (logs) follows I.
- 2026-11-29: Wave 2 complete: H (confirm dialog, delete pod), I (pod detail) and J (logs view)
  merged, each after a screenshot review against the mock. Gates green (kubecortex-app 158 tests).
  Not yet run against a live cluster. Wave 3 step 0 (Deployments, Nodes, Events, Problems
  interfaces) in progress.
- 2026-11-29: Wave 3 step 0 merged (Deployments, Nodes, Problems interfaces, fixtures, upstream
  stubs). Mock updated so every change confirms, Scale, Restart, Cordon and Uncordon included
  (dc696f7). In progress: K (upstream deployments, nodes, actions with dry run and drain) and O
  (screen registration, command palette, keyboard map). L and N follow O; M follows L.
- 2026-11-29: Wave 3 complete: K (upstream deployments, nodes, scale, restart, cordon, drain with
  dry runs), O (palette, keymap, registration), N (Events, Problems; object links open their
  target), L (Deployments, a confirmation for every action) and M (Nodes) merged, each UI task
  after a screenshot review against the mock. Gates green (kubecortex-app 256 tests). Not yet run
  against a live cluster. Next: Wave 3 close-out (accepted interface requests), then Wave 4.
- 2026-11-29: Wave 3 close-out merged (15eacd2): one clock shared by app and backend, optional
  node fields shown as "not reported", Deployments and Nodes in the keyboard map, Problems line
  names its sources, drain plurals. Gates green (kubecortex-app 262 tests). Wave 4 plan and mock reveal
  states committed (2b3e03c). Wave 4 step 0 in progress.
- 2026-11-29: Wave 4 step 0 (a32483b), P (upstream kinds, secrets and reveal, custom resources
  over the server Table view, metrics) and Q (generic list and detail for the fourteen lists, all
  Wave 4 wiring) merged after a screenshot review (89e7de4). Review changes: Ready counts red on
  any shortfall in the converter and fixture, failed job counts red, fixture endpoints agree with
  the detail, a full stop in the freshness line. Gates green (kubecortex-app 283, kubecortex-api 297 tests).
  Not run against a live cluster. In progress: R (Secrets and reveal), S (custom resources),
  T (Overview, Nodes CPU and Memory).
- 2026-11-29: Wave 4 merged: T (Overview, Nodes CPU and Memory, b7c1b8d), R (Secrets and the
  guarded reveal, 3308424), S (custom resources, 481fbfb), each after a screenshot review. Gates
  green (kubecortex-app 326 tests). Not run against a live cluster. Next: Wave 4 close-out (engine tones
  and percentages, numeric sort for usage, links for the new kinds), then Wave 5.
- 2026-11-29: Wave 5 plan and mock states committed: Edit YAML (not valid, rejected, conflict),
  ended exec session, leftover node-shell pod. Edit YAML applies as a replace bound to the
  resource version, not server-side apply, so deleted fields are really deleted and nothing is
  forced. Owner to confirm: `vte` 0.14 (MIT or Apache-2.0, already in the local cargo cache) as
  the terminal parser; if declined, it is written by hand behind the same `TermGrid` interface.
- 2026-11-29: Wave 4 close-out merged after a screenshot review: capacity percents and tones set in
  kubecortex-api, tones on counts, numeric sort for node CPU and Memory, event links open the Wave 4
  kinds, HPA status tone and endpoint IPs, keys on Custom resources. TLS expiry is fixture-only:
  upstream cannot get it without reading secret values (D7). Gates green (kubecortex-app 332 tests).
  Wave 4 is complete. Not run against a live cluster. Wave 5 step 0 in progress; Wave 6 mock
  states and plan being drafted.
- 2026-11-29: Wave 6 plan and mock states committed (Helm: values behind a guarded reveal,
  pending release, no helm binary, unreadable revisions, RBAC, dry run refused, revision moved,
  helm failed; Topology: partial, capped, empty, workloads forbidden, namespace scope). Helm
  reads decode the release Secrets in kubecortex-api with a size bound rather than upstream's
  unbounded decoder; rollback and uninstall run the user's `helm` 3 or 4 and are bound to the
  release revision. Owner to decide before Wave 6 code: whether quitting waits for a running
  Helm rollback or uninstall (the plan defaults to not blocking the quit), and whether release
  notes go behind the reveal too (shown openly in the plan, never logged or sent to the
  assistant).
- 2026-11-29: Wave 7 plan and mock states committed (assistant: answers that cite every source
  with its freshness, proposals that open the normal confirmation, reading, stopped, cut off,
  stale data, asked for a secret, no model, key rejected, unreachable, rate limited; Settings >
  Assistant; lock: idle, Ctrl+L, sign-in cancelled or failed, no system sign-in). Owner decisions
  before Wave 7 step 0 (O1..O9 in `docs/plans/wave-7.md`, each with a default): the lock's
  sign-in (default: lock shipped disabled), the `keyring` crate for API keys (in the local cache,
  not the lock), whether a session-only key is offered without a keychain (default no; D7),
  adding `kubecortex-llm` and `kubecortex-agent` at the pinned rev, pod logs to the model (masked last
  200 lines or off), conversations in memory only, settings scope and format, proposal kinds.
- 2026-11-29: Wave 9 plan and mock states committed: web sign-in (OIDC at the server, then
  impersonation; signing in, failed, session expired, not authorised), in-cluster approvals
  (queue, four eyes, approved by someone else while you look, expired because the object moved,
  declined with a reason, role cannot approve), and what web mode cannot do shown disabled with
  the reason. Biggest risk: `kubecortex-app` links `kubecortex-api` in-process, which cannot build for wasm;
  the plan starts with a one-week spike (A9) and falls back to a small approvals front end.
  Owner decisions O1..O9 in `docs/plans/wave-9.md`, including D6 and A10 wording before the twin
  runs unattended and the impersonation RBAC limits.
- 2026-11-29: Wave 8 plan committed, with the twin mock brought under today's rules (a "Rules:
  today (D6, A10)" selector is the default): watching starts on Start, a detector-opened incident
  is Not investigated until the user presses Investigate, nothing queues or retries by itself,
  budgets count tokens, and evidence no longer quotes Helm values (D7). Detectors and findings
  are deterministic and ship under current rules; auto-investigation, auto-start, posts and
  "may act alone" wait for the owner's D6 and A10 decision (O1..O4 in `docs/plans/wave-8.md`).
  Every roadmap wave now has a plan and mock states.
- 2026-11-29: Wave 5 step 0 merged (19c560b): apply as a replace with dry run, diff and changes
  computed in kubecortex-api, node-shell gate, terminal sessions with a counting byte ring, forwards on
  127.0.0.1, fixtures for every mock state, upstream stubs, Y / Ctrl+J / F wiring. Gates green
  (kubecortex-api 348, kubecortex-app 347, kubecortex-core 89 tests). In progress: U (upstream), V (Edit YAML
  screen), X (VT model written by hand, since `vte` is not yet confirmed; local PTY), Y (Port
  forwards screen), and a fix for two tests that fail occasionally under load. W follows X.
- 2026-11-29: Wave 5 U (upstream replace, exec, node-shell pods, port-forward with Service ports
  resolved to pod ports), V (Edit YAML screen), X (hand-written VT model, local PTY with a
  generated KUBECONFIG; no `vte`) and Y (Port forwards screen) merged, plus fixes for two tests
  that raced under load. V and Y after a screenshot review. Gates green (kubecortex-api 405, kubecortex-app
  387, kubecortex-core 148 tests). Not run against a live cluster. In progress: W (dock, Terminals).
  Close-out list: a permanent "unsupported" error kind (Secrets in Edit YAML, a Service port that
  does not exist), the forward's local address while reconnecting, Forward buttons on pod and
  Service details, fixture dry-run wording, two more kubecortex-app tests that race under load.
- 2026-11-29: Wave 5 complete. W (terminal dock with Ctrl+J, pod exec with `S`, local kubectl,
  node shell through the destructive confirmation, Terminals screen with the leftover-pod notice)
  and the close-out merged after a screenshot review: a permanent `Unsupported` error kind (a
  Secret in Edit YAML, now a mock state; a Service port that does not exist), checks shown on a
  conflict at confirm, the resourceVersion rebase moved into kubecortex-api, the forward's local address
  kept while reconnecting, Forward buttons on pod and Service details, editor keys in the keyboard
  map, an owner-aware delete effect (an unowned pod says nothing recreates it), and four tests that
  raced under load fixed at the cause. Gates green (kubecortex-api 419, kubecortex-app 410, kubecortex-core 152
  tests). Not run against a live cluster: replace, exec, node shell and port-forward need the
  owner's end-to-end check on a throwaway kind cluster. Next: Wave 6 step 0 (Helm, topology).
- 2026-11-29: Wave 6 step 0 merged: Helm and topology interfaces, the Helm gate bound to the
  revision, the 60 s values reveal, fixtures for every mock state, `H` and `T` wired, upstream stubs.
  Gates green (kubecortex-api 441, kubecortex-app 429, kubecortex-core 165 tests). The owner delegated every open
  decision; they are recorded in `docs/plans/decisions.md`. D6 and A10 are unchanged. Downloads
  that some choices need wait for the owner's yes: Wave 9's `openidconnect`, the SQLite crate and
  the wasm toolchain, and kind for the end-to-end test. In progress: H1 to H4.
- 2026-11-29: Wave 6 complete. H1 (Helm read from release Secrets with a bounded decode, masked
  diffs, rollback and uninstall through the user's `helm` 3 or 4, a runner that outlives the app so
  a quit never leaves a release pending), H2 (Helm screen, values reveal, dialogs bound to the
  revision), H3 (topology engine: merge, edges with reasons, cap at 150, integer layered layout,
  upstream watches), H4 (topology screen) and the close-out (topology tones as the mock draws them,
  a connecting state, "+ N more objects" on the first screen, pods failing and unreadable
  revisions from the engine) merged after screenshot reviews. Gates green (kubecortex-api 578, kubecortex-app
  484, kubecortex-core 167 tests). Not run against a live cluster or a real `helm`: recording real dry-run
  output on a throwaway cluster is the owner's follow-up. Wave 7 step 0 in progress.
- 2026-11-29: Wave 7 step 0 merged (f5377b2): assistant session, settings store, lock and gate
  interfaces in kubecortex-api; Settings panes, lock overlay and assistant panel placeholders in kubecortex-app;
  keyring, toml_edit, kubecortex-llm and kubecortex-agent added offline. Gates green (kubecortex-api 624,
  kubecortex-app 502, kubecortex-core 177). Tasks A7, B7, C7+D7, E7, F7+G7 and H7 started in parallel.
- 2026-11-30: Waves 10 to 13 planned from a catalogue of a commercial desktop app's 2023 to 2026
  release notes (56 releases, a private research catalogue of public release notes (kept outside the repo); clean room,
  what to build only). Wave 10: custom resources foundation, Argo CD, Flux, Argo Rollouts. Wave 11:
  HPA v2, VPA, KEDA, Karpenter, External Secrets. Wave 12: Trivy Operator reports, PSS checks, RBAC
  review, spend from OpenCost or typed prices. Wave 13: Gateway API, admission, DRA, applications view,
  aggregated logs, saved searches, pinned contexts, split view, deep links, SA kubeconfig, metrics,
  offline switch. None needs a download. Held for the owner (decisions P6 to P10): MCP server, external AI
  CLI handoff, screen-driving AI, cloud import, extensions. Dropped (P11): team and account features.
- 2026-11-29: Wave 7c: live end-to-end suite on kind (`e2e/`, `e2e/run.sh`, CI job `e2e-kind`).
  Wave 2, 5 and 6 "Not verified" items checked on kind v1.30.0 with Helm 4.3.2; one defect found
  (Helm accepts rollback and uninstall of a pending release, so the block text is false; failing
  test kept). Findings: `docs/plans/wave-7c-e2e.md`.
