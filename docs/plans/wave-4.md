# Wave 4: other kinds, Secrets, custom resources, Overview

Done when every sidebar entry from StatefulSets to Roles opens a live list with a detail panel
(as the mock's `KINDS` table and `kindDetail` show), Secrets list keys and sizes with values
hidden and a confirmed, time-limited reveal, Custom resources list discovered kinds by API group
(forbidden kinds marked) and open a kind's instances with its printer columns, and Overview shows
ready counts, needs attention, capacity (metrics or an honest "no metrics server"), objects by
kind and recent warnings; the Nodes list gains CPU and Memory columns from the same metrics. All
in the mock (`design/mock/NOTES.md`: Overview, Other kinds, Secrets, Custom resources); the
revealed-value states are added to the mock before task R starts.

## Step 0: interfaces (kubecortex-core, kubecortex-api)

### Lists: one generic shape, one entry per sidebar list

- `ResourceKind` gains `StatefulSet, DaemonSet, Job, CronJob, Service, Ingress, NetworkPolicy,
  ConfigMap, Secret, HorizontalPodAutoscaler, PersistentVolumeClaim, PersistentVolume,
  StorageClass, ServiceAccount, RoleBinding, ClusterRoleBinding` (closed, rule A3; `as_str`,
  `is_namespaced` exhaustive).
- `KindList` (kubecortex-core, closed): one variant per sidebar list from StatefulSets to Roles
  (fourteen: `StatefulSets, DaemonSets, Jobs, CronJobs, Services, Ingresses, NetworkPolicies,
  ConfigMaps, Autoscalers, VolumeClaims, Volumes, StorageClasses, ServiceAccounts, Roles`).
  `KindList::kinds() -> &'static [ResourceKind]` (Roles = RoleBinding + ClusterRoleBinding; the
  others one kind) and `KindList::columns() -> &'static [&'static str]`, matching the mock's
  `KINDS` columns. Secrets are not a `KindList`: they have their own shape below.
- `KindRow { kind: ResourceKind, name, namespace: Option<String>, created: Option<SystemTime>,
  cells: Vec<Cell> }`, cells in `columns()` order (a test per list pins the length).
- `Cell { Text(String), Count { have: u32, want: u32, tone: Tone }, Status { tone: Tone, label:
  String }, Time(SystemTime), Duration(Duration), None, Unknown { reason: String } }`,
  `Tone { Ok, Warn, Bad, Idle }`. Every tone is set by the converter in kubecortex-api: the UI maps a
  cell to a widget and never compares numbers (C5). `Cell::sort_key(&self) -> CellKey` (kubecortex-core,
  total order: None and Unknown last) is the only sort the screens use.
- `ClusterBackend::watch_kind(ctx, list: KindList, scope, sink: WatchSink<KindRow>)`. For Roles
  the backend runs both watches and kubecortex-api merges them: rows sorted by (namespace, name, kind),
  freshness the least fresh of the two, scope `Partial` naming the one that is forbidden or
  failing. The merge is in kubecortex-api, never in the screen.
- `KindDetail { row: KindRow, facts: Vec<(String, Cell)>, sections: Vec<DetailSection> }`,
  `DetailSection { title, body: SectionBody }`, `SectionBody { Rows { columns: Vec<String>,
  rows: Vec<Vec<Cell>> }, Links(Vec<ObjectLink>), Pills(Vec<(Tone, String)>), Note(String) }`,
  `ObjectLink { target: ObjectRef, label: String, tone: Option<Tone> }`: Service endpoints,
  Ingress rules and TLS, Job pods, CronJob runs, HPA target, PVC volume, RoleBinding subjects.
  `ClusterBackend::get_kind_detail(&ObjectRef) -> BoxFuture<QueryResult<KindDetail>>`.

### Secrets and the reveal

- `SecretRow { name, namespace, type_: String, keys: Vec<SecretKey { name, bytes: u64 }>,
  created }`. Values never appear in a row, a detail, a log line, an error, a `Debug` or a
  `Display` (D7). `ClusterBackend::watch_secrets(ctx, scope, sink)` and `get_secret(&ObjectRef)`.
- The reveal is not an `Action` (`Action` is `Copy` and its outcome is not a place for a value).
  It is its own gated read in kubecortex-api:
  - `Api::prepare_reveal(target: ObjectRef, key: String) -> Ticket<Result<RevealPlan,
    QueryError>>`: the backend reads the secret's metadata (resource version, that `key` exists,
    its size) and runs a `SelfSubjectAccessReview` for `get secrets` in that namespace. The plan
    holds target, key, resource version, the permission-check line ("Permission check: get
    secrets allowed"), the context epoch and `needs_typed_name` (the context is protected, as for
    every action).
  - `Api::reveal(plan, Confirmation) -> Ticket<Result<Revealed, QueryError>>`: the same gate
    checks as `Api::confirm`, through one shared private function (epoch unchanged, typed name
    on protected contexts, permission allowed). The backend reads the secret; a resource version
    other than the plan's is `Conflict` (A5), not the newer value.
  - `Revealed { key, expires_at }` holds the value in a wrapper with no `Debug`, `Display`,
    `Serialize` or `Clone`, zeroed on drop; `expires_at` = clock + 60 s. The app drops it on
    expiry, Hide, context switch, namespace switch and lock. It never goes into `ActionOutcome`,
    tracing fields, the assistant or the app log.
  - Risk: rule A4 lists secret reveal as destructive, so the confirm uses the destructive style.
    One key per reveal (the mock's default setting; "reveal all keys" is not built).
  - `ClusterBackend::prepare_reveal(&ObjectRef, &str)` and `reveal_secret_key(&ObjectRef, &str,
    resource_version) -> BoxFuture<Result<Revealed, QueryError>>`.

### Custom resources

- `ClusterBackend::discover(ctx) -> BoxFuture<QueryResult<Vec<ApiGroupKinds>>>`,
  `ApiGroupKinds { group, kinds: Vec<CrdKind> }`, `CrdKind { group, version, kind, plural,
  namespaced, access: Access { Listable, Forbidden } }` (a `SelfSubjectAccessReview` or a 403 on
  list decides access). `ResourceKind` stays closed: custom kinds travel as `CrdKind`.
- `ClusterBackend::watch_custom(ctx, CrdKind, scope, sink: WatchSink<CustomList>)`,
  `CustomList { columns: Vec<String>, rows: Vec<KindRow> }`: the columns travel with the rows.
  Task P asks the server for the Table representation (`Accept: application/json;as=Table;
  v=v1;g=meta.k8s.io`, through kube's raw request) so the server evaluates the printer columns;
  no JSONPath evaluator and no new dependency. Cells: strings `Text`, integers `Text` of the exact
  integer, `date` `Time`, anything the engine cannot render exactly `Unknown`. If the Table
  request is not possible, the columns are Name, Namespace, Age only, and the list says why.

### Overview and metrics

- `ClusterBackend::node_metrics(ctx) -> BoxFuture<QueryResult<Vec<NodeUsage>>>` (`metrics.k8s.io`;
  not served is `Unsupported { reason: "no metrics server" }`, never zero), `NodeUsage { node,
  cpu_millis: u64, memory_bytes: u64, at: SystemTime }`, quantities parsed exactly (no floats);
  `server_version(ctx) -> BoxFuture<QueryResult<String>>`.
- `Api::overview(ctx, sources: OverviewSources) -> Option<QueryResult<Overview>>`:
  `Overview { nodes_ready: Count, pods_running: Count, deployments_available: Count,
  control_plane: Option<String>, attention: Vec<Problem> (first five, engine order), capacity:
  QueryResult<Capacity>, by_kind: Vec<KindCount { list, count: Option<u32>, not_ready:
  Option<u32>, state: CountState { Counted, Loading, Forbidden, Failed } }>, warnings:
  Vec<EventRow> (latest five) }`. A kind whose watch has not answered is `Loading`, never 0
  (A1). `Capacity` excludes NotReady nodes and names them, as the mock says.
- `Api::node_usage(nodes, metrics) -> per-node CPU and memory cells` for the Nodes list.

### Watch lifecycle (who opens what)

- Pods, deployments, nodes and events stay as now (opened when a context opens).
- A `KindList`, Secrets and a custom kind's list open when its screen is shown and drop when
  another screen is shown or the context switches. Discovery runs once per context open.
- Overview, while shown, opens the extra watches its objects-by-kind table needs
  (StatefulSets, DaemonSets, Jobs, Services, Ingresses, ConfigMaps, Secrets) and polls
  `node_metrics` every 15 s; they drop when Overview is left.
- `Feeds` gains `kind: Option<Feed<KindRow>>`, `secrets`, `custom`, `discovery`, `metrics`,
  `overview`. Task Q wires all of it in `app.rs` and `screens/mod.rs` (the N lesson: wiring
  belongs to the registration task, not to the screen tasks).

### Fixtures and stubs

- `FixtureBackend` serves the mock's rows for every list (names and values from
  `design/mock/index.html` `KINDS`, `SECRETS`, `CRD_GROUPS`, with the mock as provenance), plus:
  one forbidden list, one Partial list, Roles with ClusterRoleBinding forbidden, secret keys with
  sizes and fictional values, a cluster with metrics and one without.
- upstream: every new method returns `Unsupported { reason: "not wired yet" }` until task P.
- Step 0 also fixes what its additions break: exhaustive matches over `ResourceKind` in kubecortex-app
  (`screens/events/link.rs::for_object`, and any other), and every `ClusterBackend` test double
  (`examples/logs.rs`, `screens/logs/tests.rs`, others found by the compiler), by delegation.

### Step 0 as built

Decisions where the text above left a choice or contradicted itself. Each deviation has a row in
`docs/interface-requests.md`.

- **Kinds.** `ResourceKind` gained the 16 variants (`StatefulSet` to `ClusterRoleBinding`).
  `ClusterBackend::watch_kind` takes a `ResourceKind`, not a `KindList`: Roles is two backend
  watches (`RoleBinding`, `ClusterRoleBinding`) and `Api::watch_kind(list)` merges them, so the
  backend never sees a list that is two kinds. `KindList::{kinds, columns, of_kind, title,
  readiness_column}` hold the mock's columns; a test pins each column count.
- **Rows.** `KindRow.kind` is `Option<ResourceKind>` (`None` for a custom resource, whose kind is
  not in the closed enum). `Cell::sort_key` returns a `CellKey` whose derived order puts `None`
  then `Unknown` after every value of any variant; sorts are stable.
- **Roles merge** (`api/merge.rs`, pure): rows sorted by (namespace, name, kind), a missing
  namespace first; freshness is the least fresh half; scope is `Partial` naming each half that is
  forbidden, failing, unsupported or still connecting (`ClusterRoleBinding: forbidden`); with
  nothing readable it waits while any half connects, else it is the first half's typed error with
  both halves named.
- **Reveal.** `prepare_reveal` returns `RevealCheck { resource_version, bytes, permission }` and
  `Api::prepare_reveal` makes the `RevealPlan` (bound to the context epoch, and to the resource
  version). `reveal_secret_key` returns a `SecretValue` (no `Debug`, `Clone`, `Display` or
  `Serialize`; zeroed by hand on drop), not `Vec<u8>`. `Api::reveal` and `Api::confirm` share one
  private function, `actions::gate_refusal` (epoch, then the middle check, then the typed name on
  a protected context); the middle check is the dry run for an action and the permission check
  for a reveal. Existing confirm messages are unchanged and their tests pass untouched. A gate
  refusal is `QueryErrorKind::Refused`; a moved resource version is `QueryErrorKind::Conflict`
  (never retried, never the newer value). `Revealed::expires_at` is the `Api` clock plus
  `REVEAL_LIFETIME` (60 s); `Api` takes the time, the backend does not.
- **New error kinds.** `QueryErrorKind::{Conflict, Refused}` were added because the spec's
  Conflict and refusal had no home. The exhaustive matches in `kubecortex-app` and `kubecortex-api` list them
  (no `_ =>`); the screens treat both like `Other` until a task gives them wording.
- **Overview.** `Api::overview(context, &OverviewSources)` is `None` until something has
  answered. `Count { have, of, state, unmet }` with `CountState::{Counted, Partial, Loading,
  Forbidden, Failed}`: a watch not opened or still connecting is `Loading` with no number, never
  0; a single-namespace scope makes a count `Partial`. `KindCount.kind` is a `ResourceKind`
  (the table has pods, deployments and secrets rows, which are not `KindList`s). `Overview.capacity`
  is `Option<QueryResult<Capacity>>`: `None` until metrics answer, `Unsupported` ("no metrics
  server") when there are none.
- **Capacity.** Only `Ready` nodes count; every other node is in `Capacity.excluded` with its
  real state (the fixture's `ip-10-4-1-90` models a silent kubelet, so it is `Unknown`, which
  also excludes). A ready node with no sample, or no reported allocatable, makes the result
  `Partial` naming the node. `NodeRow` gained `allocatable_cpu_millis` and
  `allocatable_memory_bytes` (`Option<u64>`), since the text above never said where allocatable
  comes from. `Api::node_usage(&[NodeRow], &QueryResult<Vec<NodeUsage>>)` is an associated
  function (no `self`); tones warn from 80% and bad from 90%, percent rounded down.
- **Numbers.** `Cell::Number(u64)` is an exact whole number sorted by value (9 before 10); Keys,
  Desired, Bound roles and Replicas use it.
- **Quantities.** `parse_cpu_millis` and `parse_bytes` are exact `u128` arithmetic, rounding up
  as Kubernetes does (`MilliValue`, `Value`), errors `Invalid`, `Negative`, `Overflow`; no floats.
- **Fixtures.** `staging-eu` has every list, secrets, discovery (the mock's six groups, with
  `Constraint` forbidden), a `Certificate` custom list, metrics (the mock's CPU and memory
  figures, memory rounded to a whole KiB) and version `v1.34.2`. `prod-payments` has Services
  forbidden, Network policies `Partial` (without `ledger-sync`), Roles without the cluster-wide
  half, no metrics server, version `v1.33.7`. A kind with no script is `Unsupported`, never an
  empty list. Secret values are fictional strings and only a reveal returns them.
- **upstream.** Every new method answers `Unsupported { reason: "not wired yet" }` (reveal steps
  fail with `Other` and read nothing). `api_resource` returns `None` for the 16 new kinds, so
  `get_yaml` on one says it is not wired yet.
- **Test doubles.** `kubecortex_api::delegate_wave4_reads!(self, field)`, `delegate_reveal!(self, field)`
  and `unscripted_wave4!()` (doc-hidden macros) forward or stub the ten new methods, so a future
  backend method breaks one place, not five doubles. `self` is passed in because macro hygiene
  hides the caller's `self`.
- **Scope.** `Api::watch_kind` watches a cluster-scoped kind (Volumes, Storage classes, the
  `ClusterRoleBinding` half of Roles) in `All` whatever the screen's scope, so a namespace never
  hides its rows; backends inherit this.
- **`Revealed` has a `Debug`** that prints the key, the expiry and `<hidden>`; the spec's "no
  Debug" is about the value wrapper (`SecretValue`), which has none.
- **Known gaps.** A fixture watch with an empty script never answers (Loading), while a kind
  with no script entry says `Unsupported`; `kind-dev` and `prod-payments` have an empty secrets
  script. The fixture's
  `watch_custom` ignores the scope.
- **Watch lifecycle.** `Watch` now owns a list of tasks, so the merged Roles watch cancels both
  halves on drop.

### Task P as built

`crates/kubecortex-api/src/kubecortex_backend/` now answers every Wave 4 method; `wave4.rs` and its two
stub tests are deleted.

- **Lists (`kinds/`).** `watch_kind` for the 15 generic kinds, cells in `KindList::columns()`
  order, tones decided in the converter, a guard that refuses a row whose cell count differs from
  the column count. Integers are `Cell::Number`; anything not exact is `Cell::Unknown`. Ready
  tone: all ready ok, none of some bad, part warn, 0/0 idle (the mock paints any shortfall red;
  a part-ready set warns here). A headless service's type reads `Headless`, as the mock does.
  CronJob "Next run" is `Unknown` (no cron evaluator) or `suspended`.
- **Joins.** Services need EndpointSlices and Service accounts need RoleBindings and
  ClusterRoleBindings (cluster-wide). While a helper loads or is forbidden the dependent cell is
  `Unknown` and the scope is `Partial` naming it; a dropped helper makes the list stale.
- **Details.** `get_kind_detail` rereads the object, rebuilds the row, and adds the sections of
  the mock's `kindDetail` (pods, endpoints, ingress rules and TLS secret links, recent jobs, HPA
  target and conditions, PVC/PV links, parameters, key sizes, policy effect, subjects, bound
  roles). A secondary list that cannot be read is a note plus `Partial`, never an empty section.
- **Secrets.** Lists, details and the reveal check read a `SecretMeta` of our own whose values
  deserialise to their decoded length only (integer base64 arithmetic) and whose `Debug` shows
  names and sizes; a value never reaches a row, detail, error, log or `Debug` (sentinel tests).
  `reveal_secret_key` compares the planned resourceVersion (`version_matches`, pure) and answers
  `Conflict` on mismatch; the typed `Secret` is used only there and every buffer is zeroed.
  `get_yaml` stays `None` for secrets.
- **Discovery.** From the CRD list (not API discovery: a `.k8s.io` suffix cannot tell custom from
  built-in kinds), storage version if served else the first served, access from a
  SelfSubjectAccessReview for `list` (8 at a time). An access review that fails is `Partial`
  naming the kind, not Forbidden; a forbidden CRD list is a `Forbidden` error.
- **Custom lists.** The Table representation, polled every 5 s (a Table is not available on a
  watch). Priority 0 columns; strings text, integers `Number` (a negative one is text), floats
  `Unknown`, dates `Time` (the relative `Age` text is replaced by the creation timestamp). No
  Table (406 or another body): Name/Namespace/Age and `Partial { missing: ["printer columns:
  why"] }`. **Deviation:** wave-4.md said integers are Text; they are exact `Number`. Table date
  semantics were derived from the API concepts page, not checked against a live server.
- **Metrics and version.** `node_metrics`: 404 is `Unsupported("no metrics server")`, 503 and
  other failures are errors, a bad quantity fails the read naming the node. `server_version`
  is the API server's `gitVersion`.
- **Node allocatable.** `nodes.rs` already filled `allocatable_cpu_millis` and
  `allocatable_memory_bytes` in step 0; task P added a test with exact figures.
- **Not done / unverified.** Nothing was run against a cluster. `get_kind_detail` and
  `watch_custom`'s network paths have no offline test beyond their pure parts.

## Tasks (after step 0)

| Task | Owns | Needs |
|---|---|---|
| P. upstream: kinds, details, secrets and reveal, discovery and Table lists, metrics, version | `kubecortex-api/src/kubecortex_backend/` | step 0 |
| Q. Other-kinds screen (one generic list and detail for the fourteen lists), all Wave 4 registration and feed wiring | `kubecortex-app/src/screens/kinds/`, `screens/mod.rs`, `app.rs`, `shell/` (registration), palette entries | step 0 |
| R. Secrets screen with the confirmed reveal (value, countdown, Hide, expired) | `kubecortex-app/src/screens/secrets/`, the reveal view in `confirm/` | step 0, Q, mock states |
| S. Custom resources screen | `kubecortex-app/src/screens/crds/` | step 0, Q |
| T. Overview screen, and CPU and Memory columns on Nodes | `kubecortex-app/src/screens/overview/`, `screens/nodes/` (columns only) | step 0, Q |

P and Q run in parallel after step 0; R, S and T in parallel after Q. Every UI task renders PNGs
and is compared with the mock before merge.

## Rules this wave leans on

A1 (forbidden, partial and loading lists say so; never 0 for unknown), A2 (metrics are a
snapshot with a time), A3 (closed kinds), A4 (reveal is destructive), A5 (reveal bound to the
resource version it was confirmed for), C5 (cells and tones computed in kubecortex-api), D7 (secret
values: never logged, never in errors, never sent to the assistant, dropped on expiry, switch
and lock), D10 (lists stay virtualised).

- Review change (lead): Ready counts are red on any shortfall, as the mock and the Deployments list
  paint them, and grey at 0/0. Job completions short of the target are amber while the job runs
  and red once it has failed.

## Wave 4 merged

Step 0 (a32483b), P and Q (89e7de4), T (b7c1b8d), R (3308424) and S (481fbfb) merged, each UI
task after a screenshot review against the mock. Gates green (kubecortex-app 326, kubecortex-api 297,
kubecortex-core 80 tests). Not run against a live cluster. Step 0 and Q interface changes accepted at
wave review (`docs/interface-requests.md`).

Close-out (before Wave 5 step 0):

- [x] `Capacity` carries `cpu_percent`, `memory_percent` and a tone; Overview rings only map them (C5).
- [x] Tones on `KindCount` (not ready) and `Count`; the stat cards and Objects by kind stop choosing tones.
- [x] Numeric sort key for node CPU and Memory cells; the columns become sortable.
- [x] `events/link.rs::for_object` opens the Wave 4 kinds' list screens, so Problems and Events links work for them.
- [x] HPA `CPU now / target` as a toned `Status`; `ObjectLink.detail` for endpoint IPs and TLS expiry, shown in the detail panel.
- [x] Keyboard map scopes for the Secrets, Custom resources and kinds screens where missing.
