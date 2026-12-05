# Wave 6: Helm releases, topology

KubeCortex AI (formerly lens-oss). Names below are the current ones.

Done when:

- **Helm releases:** `H` opens the list read from Helm's storage Secrets (no `helm` binary
  needed), with a detail pane: Values, Diff (rendered manifests, newest revision against the one
  before), History, Notes. The list is a snapshot, re-read every 30 s and on F5.
- **Values** are hidden until a confirmed 60 second reveal, the same flow as Secrets. Secret
  objects in a diff show key names only.
- **Rollback and uninstall** are destructive (A4), run the user's `helm`, go through the shared
  gate with a Helm dry run, and are bound to the revision the release was at when the dialog
  opened. A moved release is a conflict and nothing runs.
- **Failure states** are drawn, never guessed: release in a pending status, no `helm` on PATH,
  a revision Secret that cannot be read, RBAC refusal, partial namespaces, empty list.
- **Topology:** `T` opens a layered graph of Ingresses, Services, workloads and external hosts,
  with edges that say why they exist. Empty scope, forbidden kinds and a capped large graph each
  have their own state.

All in the mock (`design/mock/NOTES.md`: Helm releases, Topology; selectors "Helm: ..." and
"Topology: ..." in the Mock states bar). **Install and upgrade are not in this wave**: they need
chart repositories and the network. Their dialogs stay in the mock as the end state; the app
draws both buttons disabled with the mock's hover text ("It is built in a later wave."; the mock
leaves Install enabled only so its end-state dialog can be previewed), and no code path calls
`install_args` or `upgrade_args`.

Dependencies: no new download. In `Cargo.lock` already: `serde_yaml` 0.9 (a `kubecortex-api`
dependency), `flate2` 1.1.11, `base64` 0.22.1 and 0.23.1 (via upstream), `similar` 2.7.0 (Wave 5
adds it to `kubecortex-api`; if Wave 6 lands first, task H1 adds it). `kubecortex-api` gains `flate2` and
`base64` (0.22, the version upstream uses) as direct dependencies so it can decode release Secrets
with a size bound (below). Not in the lock and not added: `petgraph`; the layout is hand-written.

## What upstream does (rev e46211d0, read 2026-11-29) and where we differ

- Reads: `fetch_helm_releases` and `fetch_helm_release_detail` list every Secret labelled
  `owner=helm` and decode `release` (`base64(gzip(json))`). Writes: `helm_binary()`,
  `rollback_args`, `uninstall_args`, `version_args`, `run_helm` (temp 0600 kubeconfig with the
  context's cluster and user, removed on every exit; 600 s timeout; `kill_on_drop`).
- **We do not call the read functions.** Reasons, each a rule: undecodable Secrets are skipped
  silently and missing fields become `""` or revision 0 (A1); `decode_release` gunzips with no
  size bound, and the Secrets are untrusted input (D5); the detail struct carries values and
  derives `Debug` and `Serialize` (D7); status is a `String` (A3); errors are `String`, so
  Forbidden cannot be told from a connection failure (A1). The existing Secrets list returns
  `SecretRow` (metadata only), so it cannot serve this: `kubecortex-api` builds a
  `kube::Api<Secret>` (re-exported as `kubecortex_kube::kube`, as `drain.rs` does) from the
  context's client and lists with the label selector `owner=helm`, which returns the raw `data`.
- `rollback_args` is `rollback NAME REV --namespace NS` and `uninstall_args` is `uninstall NAME
  --namespace NS` (read 2026-11-29): no wait flag, no `--keep-history`. So Helm's defaults apply:
  rollback returns when objects are submitted (Helm's `--wait` is off by default) and uninstall
  removes the stored history, which is what the mock copy says. They have no dry-run flag. `kubecortex-api` appends it before
  `run_helm` (below). The arg builders do not guard against a name starting with `-`; only the
  capability wrappers do. `kubecortex-api` checks release name and namespace itself (a name must be a
  DNS-1123 label or subdomain, so never flag-like).
- The only upstream items used: `helm_binary`, `version_args`, `rollback_args`, `uninstall_args`,
  `run_helm`, `run_helm_local`.

## Step 0: interfaces (kubecortex-core, kubecortex-api, and the kubecortex-app wiring)

### Types (kubecortex-core, closed enums, A3)

- `ReleaseStatus { Unknown, Deployed, Uninstalled, Superseded, Failed, Uninstalling,
  PendingInstall, PendingUpgrade, PendingRollback, Other(String) }` (Helm's strings;
  `Other` keeps a future one visible). `is_pending()` is true for the three `Pending*` and for
  `Uninstalling`; it is exhaustive.
- `ReleaseRef { context, namespace, name }`.
- `ReleaseRow { name, namespace, revision: i64, status, chart, chart_version, app_version,
  updated: Option<SystemTime> }`. A field Helm did not store is `None`/absent, never `""` or 0.
- `ReleaseList { rows: Vec<ReleaseRow>, unreadable: Vec<UnreadableRelease { namespace, name,
  revision: Option<i64>, reason }> }`. A Secret that does not decode is listed from its name
  (`sh.helm.release.v1.NAME.vN`) and marked, never dropped. Sorted (namespace, name).
- `ReleaseDetail { row, history: Vec<RevisionEntry>, notes: String }`;
  `RevisionEntry { revision, status, chart_version, updated, description, readable: bool }`
  (newest first; an unreadable revision has `readable: false` and no other field).
  **No values, no manifest** in this type. Its `Debug` prints name, revision and counts only.
- `ReleaseDiff { from, to, objects: Vec<ObjectChange> }`,
  `ObjectChange { kind: String, namespace, name, change: Added | Removed | Changed | Unchanged,
  body: ChangeBody }`, `ChangeBody { Lines(Vec<DiffLine>), SecretKeys { added, removed, changed:
  Vec<String> }, None }`. `DiffLine { kind: Same | Added | Removed | Redacted, text }`.
- `HelmBlock { Pending(ReleaseStatus), NoHelm { install_hint }, NoEarlierRevision }`: why write actions are off. The reason string is built in kubecortex-api (A1:
  `Unsupported { reason }`), so the screen never composes it.
- `HelmOp { Rollback { to: i64 }, Uninstall }`.
- `HelmPlan { release: ReleaseRef, op, bound_revision: i64, dry_run: DryRun (reused),
  changes: PlanChanges, epoch, needs_typed_name }`, `PlanChanges::Rollback { changed:
  Vec<ObjectKey>, unchanged: u32 }` or `Uninstall { objects: Vec<ObjectKey>, kept: Vec<ObjectKey>
  }`. Not `Clone`, `Debug` prints release, op and counts.
- `HelmOutcome { Done { new_revision: Option<i64>, summary },
  Conflict(HelmConflict { bound, now }), Cancelled { reason }, Failed { error: QueryError,
  release_now: Option<ReleaseRow> } }`.
- `ValuesPlan` and `RevealedValues`: the plan holds release, revision, permission line, epoch,
  `needs_typed_name`. The value is `SecretValue` (no `Debug`/`Clone`/`Serialize`, zeroed on drop),
  holding the user-supplied values as YAML.

### ClusterBackend and Api

**Step 0 implements every `Api` flow below (gate, lock, re-read, verify, plan building) against
`FixtureBackend`, plus the `ClusterBackend` signatures.** Task H1 writes only the upstream side
(`ClusterBackend` impls); H2 and H4 therefore run on step 0's fixtures with real gating.

- `ClusterBackend::list_releases(ctx, scope) -> BoxFuture<QueryResult<ReleaseList>>`: lists
  Secrets labelled `owner=helm`, keeps those of type `helm.sh/release.v1`, keeps the highest
  revision per (namespace, name). Scope handling is the Secrets list's: when the cluster-wide list
  is forbidden, list per namespace and return `Partial { missing }` naming the forbidden ones;
  nothing readable is `Forbidden`. Freshness is `Snapshot` with its time (no watch).
- `get_release(&ReleaseRef) -> BoxFuture<QueryResult<ReleaseDetail>>`,
  `get_release_diff(&ReleaseRef, from: i64, to: i64) -> ... ReleaseDiff`,
  `read_values(&ReleaseRef, revision) -> BoxFuture<Result<SecretValue, QueryError>>`.
- `Api::helm_block(ctx, ref: Option<&ReleaseRef>) -> Ticket<Option<HelmBlock>>` is the one call
  the screen reads on render (and on Check again, which re-runs it) to draw Roll back, Uninstall
  and Upgrade disabled with a reason before any click. `prepare_helm` repeats the same checks at
  click time.
- `helm_info() -> BoxFuture<Result<HelmInfo { path, major: u8, version }, HelmBlock>>`:
  `helm_binary()`, then `helm version --short`; majors 3 and 4 are supported; any other
  major is `NoHelm` with the hint "Install Helm 3 or 4" (the mock's text) naming the version found. Looked up on every call (upstream resolves PATH per call), so "Check again"
  works without a restart.
- `helm_dry_run(&ReleaseRef, HelmOp) -> BoxFuture<Result<String, QueryError>>` and
  `helm_run(&ReleaseRef, HelmOp) -> BoxFuture<Result<String, QueryError>>`. The dry-run flag
  depends on the major version: Helm 3 takes a boolean `--dry-run` (rollback and uninstall);
  Helm 4's `rollback` takes `--dry-run=none|client|server` (observed from `helm rollback --help`
  on v4.3.2, 2026-11-29) and `uninstall` a boolean. Rollback uses `--dry-run=server` on Helm 4,
  bare `--dry-run` on 3; the mode used is written into the `DryRun::Accepted` summary. If the
  cluster check in task H1 shows `server` is refused for rollback, task H1 switches to `client` and
  the summary says "client-side". Helm's stderr is mapped to `QueryErrorKind::Other` with the
  text cut to 2 KiB; it is shown on screen once and never logged or sent on (D7, D8: Helm can
  quote manifest text).
- `Api` (own gated flows, like reveal and apply: `Action` is `Copy` and carries no strings):
  - `Api::releases(ctx, scope)` and `release_detail(ref)`, `release_diff(ref, from, to)`: tickets.
  - `Api::prepare_helm(ref, op) -> Ticket<Result<HelmPlan, QueryError>>`:
    1. `helm_info()`; a `HelmBlock` is returned as `QueryError { kind: Unsupported, reason }`
       (one shape: the `Result`; the screen reads `helm_block` below before any click).
    2. Reads the history. Status `is_pending()` is `HelmBlock::Pending`: nothing runs, nothing is
       guessed. For rollback, `to` must be a readable revision other than the current one.
    3. Runs `helm_dry_run`. Rejected is `DryRun::Rejected` and confirm is refused (A4).
    4. Builds `changes` from the stored manifests (the Helm dry run only proves Helm would
       accept it; it prints no diff). Rollback: revision R against `to`, per object. Uninstall:
       objects of R's manifest, split by the `helm.sh/resource-policy: keep` annotation. CRDs
       from a chart's `crds/` directory and claims created from StatefulSet volume templates are
       not in the manifest and are not deleted by Helm; the effect line says what stays.
    5. Records `bound_revision = R`.
  - `Api::run_helm_op(plan, Confirmation) -> Ticket<HelmOutcome>`. Order:
    1. The shared gate function (`gate_refusal`: epoch, accepted dry run in `middle`, typed name
       on protected contexts). A refusal is `Cancelled { reason }`, with no cluster call.
    2. Under a per-(context, namespace, release) in-app lock, re-read the current revision.
       Different from `bound_revision` is `Conflict { bound, now }`: nothing runs, nothing is
       retried against the newer revision (A5, bound to the revision instead of a
       resourceVersion because Helm has no precondition flag).
    3. `helm_run`, on a task that is **not** tied to the ticket: dropping the ticket does not
       kill the child (below).
    4. Re-read the release and verify: rollback created revision `R + 1` with description
       `Rollback to N`; uninstall left no revision Secrets. A mismatch, a failed helm run and the
       600 s timeout are all `Failed` with `release_now` read again, so the screen shows what the
       release is now (the mock's "helm failed" state); a mismatch never reports success.
  - `Api::prepare_reveal_values(ref, revision)` and `Api::reveal_values(plan, Confirmation)`:
    the permission check (`get secrets` in the namespace), the same gate function, then
    `read_values`. Risk destructive, as the reveal of a Secret is (A4). Bound to (release,
    revision); a revision Secret is immutable in content, and a missing or unreadable one is
    `Conflict`.
- Risk: rollback and uninstall are `ActionRisk::Destructive`; this is A4 and the mock, not
  upstream (which marks `k8s.helmRollback` a write). Effect lines are built from the plan, not
  constants: the mock's `helmConfirm` is the contract ("goes from revision 15 to the content of
  14, creating revision 16", "runs only if the release is still at revision 15", "Helm returns
  when the objects are submitted; it does not wait for pods", what uninstall deletes and keeps,
  "its N stored revisions are removed").

### The race that remains, said plainly

Between the re-read in step 2 and Helm reading its own storage there is a gap of one API round
trip plus process start (well under a second). Helm cannot be told "only if the release is at
revision N", so another actor completing a whole upgrade or rollback inside that gap would make
rollback apply on top of revision N+1: the content is still revision `to`, which the user saw,
but the effect line ("from 15") would be wrong; an uninstall would remove N+1. We accept it
because: the window is tiny; the other actor must finish an operation in it; the in-app lock
removes KubeCortex AI's own overlaps; and step 4 reports a mismatch as `Failed` with the release read
again, never as success. It cannot be undone after the fact. Whether Helm itself refuses
concurrent operations on a pending release is not verified and is not relied on (rollback is
the usual remedy for a stuck release, so it may well allow it). A closing option is an upstream
Helm flag; not planned.

### Pending releases, no helm, unreadable revisions (A1)

- `pending-install`, `pending-upgrade`, `pending-rollback` and `uninstalling`: Upgrade, Roll back
  and Uninstall disabled with the reason from `HelmBlock::Pending`; the screen shows the notice
  from the mock and points at the revision Secret; KubeCortex AI never edits it.
- No helm on PATH: reads work; Roll back, Uninstall, Upgrade disabled with the install hint and
  a Check again button (re-runs `helm_info`); Tools > Toolbox shows the same state.
- An unreadable revision: its History row says so and cannot be a rollback target; an unreadable
  latest revision lists the release from its Secret name with status "Could not be read".

### Values and Secrets: what never leaves kubecortex-api (D7, D8)

- The default read path never materialises values: release JSON is deserialised into a struct
  that omits `config` and `chart.values` (serde skips them unread). The decompressed buffer is
  zeroed after parsing (`zero_in_place`). Values exist only inside `read_values`, which
  re-decodes one revision, serialises `config` to YAML, and returns a `SecretValue`.
- Decoding is bounded: base64 input at most 1.5 MiB (the API server caps a Secret at 1 MiB),
  decompressed output at most 32 MiB via `Read::take`; over the bound is an unreadable revision,
  never an allocation without limit (D5). Fuzz target for the decoder.
- `info.notes` is shown in Notes without a reveal (chart authors write it for display; Helm prints
  it after install). It is never logged or sent to the assistant. If review wants Notes behind the
  reveal, it is a one-line change in the mock and the screen.
- Diffs: `ChangeBody::SecretKeys` for kind Secret (key names changed, values compared in memory
  and never emitted, `data` and `stringData` alike). In other objects, an `env` `value`, or a
  ConfigMap `data` entry, whose name contains `pass`, `secret`, `token`, `key`, `credential`,
  `auth`, `cert` or `private` (case-insensitive), or whose value has URL userinfo, becomes a
  `Redacted` line ("changed, value not shown"). This is a name heuristic and says so on screen;
  other values appear as rendered and can hold anything the chart's author put there.
- The `helm` child gets a temp kubeconfig with the context's cluster and user (0600, removed on
  every exit, stale ones swept at start by upstream). It can hold a static token if the user's
  kubeconfig does; the Settings > Security page lists this.
- The assistant and MCP server receive release name, namespace, revision, status, chart version
  and the diff's object list and counts, never values, notes or redacted lines.
- Cancellation (D4, a deliberate deviation): a confirmed `helm_run` is not cancelled by closing
  the tab, switching context or dropping the ticket, because killing Helm mid-operation can leave
  the release `pending-rollback`. The result is delivered when the user returns. The quit
  behaviour during a run has no mock state yet; it is a decision for the owner before code
  (default: quitting is not blocked and the release may be left pending).
  Upstream' 600 s timeout stays: after it, the outcome is `Failed` with the release read again.
  The dry run and every read are cancellable.

### Topology (kubecortex-api, pure; the painter draws it)

- `ClusterBackend::watch_topology_inputs(ctx, scope, sink)` merges raw watches of Services,
  Ingresses, Deployments, StatefulSets, DaemonSets and EndpointSlices exactly as Roles are merged
  in Wave 4 (`api/merge.rs` pattern): freshness is the least fresh, scope `Partial { missing }`
  names each kind that is forbidden, failing or still connecting. Deployments share their
  existing watch.
- `TopologyInputs` holds only what the graph needs: Service selectors and ports, Ingress rules
  (host, path, backend Service) and `defaultBackend`, workload pod-template labels, plain
  `env[].value` strings, replica status, EndpointSlice readiness counts. **`valueFrom` is never
  resolved** (`secretKeyRef`, `configMapKeyRef`, `fieldRef`); env values are reduced to host and
  port at parse time and the original string is dropped, because a value can be a URL with
  credentials.
- Edges (`EdgeSource { IngressRule { host, path }, ServiceSelector { selector }, EnvHost {
  var } }`, shown in the side panel as "why this edge exists"):
  - Ingress to Service from each rule backend. A `resource` backend is not drawn; the count of such rules goes in the footer line (add one sentence to the mock footer before this is built).
  - Service to workload when the selector matches the pod-template labels in the same namespace.
  - Workload to Service or external host from an env value that parses as a URL
    (`scheme://host[:port]...`) or, for a bare `host[:port]`, only when the variable name ends in
    `HOST`, `URL`, `URI`, `ADDR`, `ADDRESS`, `ENDPOINT` or `SERVER`. A host `NAME`, `NAME.NS`,
    `NAME.NS.svc` or `NAME.NS.svc.cluster.local` names Service NAME. A dotted host that is not
    cluster-local is an `ExternalHost` node. A Service in a namespace outside the scope becomes a
    dashed `OutOfScope` placeholder, never silence. A bare name matching no Service is not an
    edge. Edges through ConfigMap or Secret values are not drawn; the footer says edges come
    from plain env values only.
  - Edges are not traffic.
- Tones (computed here, C5): Bad when a workload has fewer ready than desired, or a Service has
  fewer ready endpoints than it has; Warn when partly ready; Ok when all ready; Idle
  ("Not checked") for external hosts and when EndpointSlices were not readable. The edge is
  drawn red when its target is Bad, dotted when the target is outside the cluster. A reason
  ("cannot reach ledger-db") is not claimed: the panel points at Events and Logs.
- `build_graph(inputs, scope) -> TopologyGraph { nodes, edges, hidden: Vec<(kind, u32)>,
  missing: Vec<MissingKind { kind, why: QueryErrorKind }> }` and
  `layout(&TopologyGraph) -> TopologyLayout { layers: u16, rows: u16, placed: Vec<(NodeId,
  layer: u16, row: u16)>, reversed_edges }`. **Integers only** (A8): the screen multiplies
  layer and row by node size and gap in `kubecortex-app`, where floats are allowed.
- Layout, deterministic (A7), no recursion (D5): sort nodes by (kind rank, namespace, name);
  break cycles with an iterative DFS in that order, reversing back edges (drawn like any edge);
  layer by longest path (Kahn, queue in sort order); order within a layer by four
  down-and-up barycenter sweeps, positions compared by cross-multiplication, ties by previous
  position then sort key. O(4 (V + E)).
- Cap: 150 nodes (`TOPOLOGY_NODE_CAP`). Kept first: Bad and Warn nodes, then their neighbours,
  then the rest by (namespace, kind rank, name). Hidden counts by kind go into the notice. When
  Bad and Warn nodes alone exceed the cap the notice says so and names how many of the hidden
  are not ready (mock state "capped, many failing"); otherwise it says every not-ready object
  is shown.
- Failure states: no workloads in scope is the empty state only when every kind listed
  successfully; any forbidden kind is `missing`, drawn as a dashed placeholder where the kind
  would sit with the notice naming it (mock "partial"). If every workload kind is forbidden, the
  screen must not say "no workloads"; it shows the page-level "no access" panel instead (mock "workloads forbidden").

### kubecortex-app wiring (step 0 does it; the screen tasks only build screens)

- `H` opens Helm releases and `T` Topology (keymap, palette, sidebar entries, enabled in the
  sidebar; the Wave 4 shell test that lists them as disabled moves them to enabled, reason
  recorded in the test).
- Placeholder bodies for both, with `Feeds` handles: `releases`, `topology`. App tests open each.
- Helm and Topology tabs close on context switch like other list tabs; a pending reveal, plan or
  confirmation is cancelled on context or namespace switch (A5). Values are dropped on expiry,
  Hide, release or revision change, leaving the screen, context or namespace switch, and lock.

### Fixtures and stubs

- **FixtureBackend:** every mock state, using the mock's data as provenance:
  - releases `payments-gateway` (15, with history 15 to 12), `edge-proxy` (31, Secret and
    sensitive-name diff), `metrics-relay`, `ledger-sync` (`pending-upgrade`);
  - states: values (fictional); no helm; `legacy-batch` unreadable and payments-gateway revision
    12 unreadable; Secrets forbidden; partial (ingress, kube-system forbidden); empty;
  - rollback: dry run passes; dry run refused; revision moved (cluster at 16); helm fails
    (webhook text, release read again at 16 failed); uninstall ok;
  - topology inputs reproducing the mock's 8 nodes, plus fixtures for Ingresses forbidden, an
    empty scope, 412 objects with 150 kept, and a graph with a cycle.
- **upstream:** every new `UpstreamBackend` method returns `Unsupported { reason: "not wired yet" }`
  until task H1.
- **Breakage:** step 0 fixes what its additions break (`ClusterBackend` test doubles, exhaustive
  matches), by delegation, as in Waves 4 and 5.

## Tasks (after step 0)

| Task | Owns | Needs |
|---|---|---|
| H1. upstream: list and detail from Secrets (bounded decode, unreadable accounting, per-namespace fallback), diff and redaction, `helm_info`, dry run and run with Helm 3 and 4 flags, outcome verification; first records real `helm rollback --dry-run` and `uninstall --dry-run` output from both majors as fixtures | `kubecortex-api/src/kubecortex_backend/helm/`, `kubecortex-api/src/api/helm.rs` | step 0 |
| H2. Helm screen: list, detail tabs, values reveal, rollback and uninstall dialogs, every state in the mock | `kubecortex-app/src/screens/helm/`, the helm view in `confirm/` | step 0 |
| H3. Topology engine: inputs merge, edge parsing, tones, cap, layout | `kubecortex-api/src/topology/` (pure, tested without a cluster), `kubecortex_backend/topology.rs` for the watches | step 0 |
| H4. Topology screen: painter drawing from `TopologyLayout`, selection and side panel, states | `kubecortex-app/src/screens/topology/` | step 0 (fixtures), H3 for real data |

H1, H2 and H3 run in parallel after step 0; H4 runs on fixtures from step 0 and switches to H3's data
when it lands. Every UI task renders PNGs of each mock state and compares them with the mock
before merge.

## Tests (E, A6)

- Layout: hand-derived tiny graphs (chain, diamond, two-node cycle, disconnected pair) with the
  expected layer and row worked out in the test (`derived`); a `proptest` invariant that shuffled
  input gives identical output, and that layout of a 150-node random graph finishes.
- Env parsing: a table of values (URL with credentials, `host:port`, bare name, `valueFrom`
  present) with expected host and port derived from the rules above; a test that no credential
  appears in any `Debug` of the graph.
- Diff: Secret keys only; a test that no value from a fixture Secret or redacted env appears in
  `Debug`, `Display`, the plan, or the assistant payload.
- Helm gate: conflict when the revision moved; refusal on a switched context; typed name on
  protected; pending, no helm, unsupported major; every expected string has provenance
  (`observed` from the task H1 recordings, or `derived` from the Helm docs, URL and date).

### Step 0 as built

Decisions where the text above left a choice or could not be followed as written. Each one that
changes what a later task sees has a row in `docs/interface-requests.md`.

**Owner decisions: decided 2026-11-29 on the owner's delegation (`docs/plans/decisions.md`).** Quitting the app does not wait for a
running Helm rollback or uninstall (a confirmed run is detached from its ticket, so closing the
screen or switching context does not cancel it either, D4). Release notes are shown openly on the
screen, never logged and never sent to the assistant. No crate was added. Task H1 starts `helm`
so it outlives the app (no `kill_on_drop`, its own process group), with a test, so quitting never
leaves a release pending.

**kubecortex-core** (`helm.rs`, `topology.rs`)

- Types frozen: `ReleaseStatus` (closed, with `Other`), `ReleaseRef`, `ReleaseRow`, `ReleaseList`,
  `ReleaseDetail`, `ReleaseDiff`, `HelmBlock`, `HelmOp`, `PlanChanges`, `HelmOutcome`, `HelmInfo`,
  and the topology types `TopologyInputs`, `TopologyGraph`, `TopologyLayout`, `TopologyOutcome`,
  `TopologyView`, with `TOPOLOGY_NODE_CAP` = 150. `HelmOutcome::Failed` boxes its error and row
  (clippy `large_enum_variant`).
- `ReleaseRow` has no "pods failing" count. The mock's badge on a release needs pod status, which
  the Helm storage read does not have; row in `interface-requests.md`.

**kubecortex-api**

- `ClusterBackend` gained 11 methods: `list_releases`, `get_release`, `get_release_diff`,
  `release_now`, `release_plan_changes`, `values_permission`, `read_values`, `helm_info`,
  `helm_dry_run`, `helm_run`, `watch_topology_inputs`. Three were not named by the plan:
  `release_now` (an uncached read of one release, for the "revision moved" check before and after a
  run), `release_plan_changes` (what the rollback or uninstall would change, read at prepare time)
  and `values_permission` (whether `get secrets` is allowed in the release's namespace, checked
  without reading a value).
- `helm_info` takes no context: whether `helm` is on the PATH is a fact about the machine, not a
  cluster. The fixtures hold it per backend (`set_helm_availability`).
- `Api` methods: `releases`, `release_detail`, `release_diff`, `helm_info`, `helm_block`,
  `prepare_helm`, `run_helm_op`, `prepare_reveal_values`, `reveal_values`, `watch_topology`.
  `helm_block` (not in the plan) answers "why can this release not be rolled back or uninstalled
  now" (pending revision, no helm, forbidden), so the screen does not decide it (C5).
- The gate for a rollback, an uninstall and a values reveal is the shared one, through
  `gate_refusal_named(context, name, epoch, typed, confirmation, gate, permission)`: the plan is
  opaque, bound to the epoch and to the revision, and a protected context needs the release name
  typed. A confirmed run takes a per-release lock, re-reads the release (`Conflict` if its revision
  moved), runs `helm`, then reads again to verify the outcome (D4).
- `topology_view` is a stub: it answers `Unsupported` "the topology engine is not built yet (Wave 6
  task H3)". `Api::watch_topology` and the fixtures are real; the layout, caps and partial states
  are H3's.
- `UpstreamBackend` answers `Unsupported` "not wired yet" for every new method (task H1 wires
  them).
- `api/helm.rs` carries `#![expect(clippy::result_large_err)]` for `QueryError`, as `kubecortex_backend`
  does.

**Fixtures** (`fixture_backend/wave6.rs`, `wave6_data.rs`, `topology_fixtures.rs`)

- `HelmScenario::mock()` is the mock's four releases on `staging-eu` (payments-gateway at revision
  15 with its history, and the others as the mock lists them); `with_unreadable()` makes revision 12
  fail to decode. Knobs: `forbidden_namespaces`, `secrets_forbidden`, `move_on_prepare` (the
  release moves between prepare and run), `values_denied`, `topology`; `HelmRun` is `Succeed`,
  `DryRunRefused` or `Fail` (`MOCK_HELM_WEBHOOK_ERROR`).
- The mock lists "7 objects" for a release but names no objects; the seven names are invented. Only
  the count is from the mock.
- Topology inputs: `inputs_ok`, `inputs_ingresses_forbidden`, `inputs_empty`,
  `inputs_workloads_forbidden`, `inputs_412` (more than the cap), `inputs_cycle`. The hand-built
  views (`view_ok`, `view_partial`, `view_capped`, `view_capped_many_failing`, `view_cycle`) are
  written by hand from the mock's TOPO text so H5 can draw every state before H3's engine exists;
  they are not engine output. The 412-input fixture's hidden-breakdown ("N more, by kind") is H3's
  to compute.
- `fixture_backend.rs` was 821 lines; its test hooks moved to `test_hooks.rs` (792 lines now).

**kubecortex-app**

- Sidebar: Helm releases and Topology are enabled (`NavItem::HelmReleases` and `Topology` map to
  `Screen::Helm` and `Screen::Topology`). The shell test's pin moved from the disabled list to the
  enabled list, with the reason in its comment; the disabled list is now Toolbox and App log. The
  built-entries test was renamed to `..._wave_1_3_4_5_and_6_...`.
- Keys `H` (Helm) and `T` (Topology) are rows of the mock's Go list (`keymap/wave6.rs`); the palette
  lists both through `NAV_GROUPS`.
- Placeholder bodies (`screens/helm.rs`, `screens/topology.rs`) read their feeds (`releases`,
  `topology`), say what they read, and name no rows. Install chart and Upgrade are drawn disabled
  with the mock's hover texts.
- `app/wave6.rs` reads the releases (every 30 s on the app clock and at once on a scope change)
  and opens the topology watch only while Topology is shown; both are closed when the screen,
  context or scope changes. `Wave6::refresh` is not bound to F5 yet (row).
- `app/helm_values.rs` holds a revealed values text for 60 s and drops it on expiry, Hide, another
  release or revision, leaving the screen, another context or scope, and a lock (`wipe`; the app
  has no lock yet). It is not `Clone`; its `Debug` hides the value; a screen gets a
  `HelmValuesView` for one frame. `Screens::helm_selection()` is a stub that returns `None` until
  H2 selects a release, so nothing revealed survives a frame today.
- `hold`, `gone` and some view fields have no non-test caller yet (`expect(dead_code)` outside
  tests, naming H2).

## Rules this wave leans on

- **A1:** unreadable revisions and releases are listed and marked; forbidden, partial, no helm and
  pending are distinct results; the topology never silently omits a forbidden kind.
- **A2:** Helm storage has no watch, so the list is a snapshot with its time.
- **A3, A4, A5:** `ReleaseStatus` closed with `Other`; rollback, uninstall and the values reveal
  are destructive and gated; bound to the revision; the race is stated above.
- **A8:** integer layout.
- **C2, C5:** only `kubecortex-api` touches upstream; diffs, tones, caps and layout are computed there.
- **D4:** a confirmed Helm run is not cancelled; the release is read again after.
- **D5:** bounded decode, iterative graph code, fuzzed decoder.
- **D7, D8:** no values in `Debug`, logs, errors or the assistant; Helm's stderr shown once, not logged.

## Not verified in this wave

**Verified on a live kind cluster with Helm v4.3.2 on 2026-11-29** (`e2e/run.sh`,
`e2e/tests/live/helm.rs`; chart `e2e/scenario/charts/ledger-svc`, releases `ledger`, `settle`,
`reports` in namespace `billing`):

- `helm rollback` and `helm uninstall` dry runs and real runs on Helm 4: the rollback of a broken
  revision (rev 2, deployed, crash-looping pods) created revision 3 and the pod recovered; a plan
  bound to a revision that moved is `Conflict { bound: 2, now: 3 }` and runs nothing; a real
  uninstall of a `failed` release removed it and its objects. A release left in `pending-upgrade`
  (helm killed with SIGKILL during `--wait`) is read as `PendingUpgrade` and `helm_block` and
  `prepare_helm` refuse it.
- Helm 4 accepts `--dry-run=server` for `rollback` (prints "Rollback was a success!" and changes
  nothing); `uninstall --dry-run` prints `release "<name>" uninstalled`.
- Helm 4.3.2 still stores releases as `sh.helm.release.v1` Secrets, decoded by kubecortex-api; the diff
  screens Secret values (key names only, no canary).
- The description `Rollback to N` is what Helm 4.3.2 writes for the rollback revision.

**The assumption "Helm refuses a new operation while the latest revision is pending" is wrong
for rollback and uninstall on Helm 4.3.2.** Observed: `helm rollback reports 1` on a
`pending-upgrade` release succeeded (revision 3), and the dry runs of rollback and uninstall are
accepted. Only `helm upgrade` refuses ("another operation (install/upgrade/rollback) is in
progress"). KubeCortex AI still blocks all three, which is the safe choice, but the sentence in
`HelmBlock::Pending::reason()` ("Helm does not start a new operation on a release in ...") is
false for two of the three buttons. The failing test
`helm::pending_block_reason_is_true_of_real_helm_for_rollback_and_uninstall` records it; fix the
wording (or lift the block for rollback), then the test passes.

Still not verified:

- Helm 3 (only Helm 4.3.2 was available), a rollback that fails an admission webhook, and the
  ConfigMap and SQL storage drivers.
- Topology on a real cluster with Services, Ingresses and EndpointSlices of the sizes in the cap
  fixtures; frame time of the painter with 150 nodes.
