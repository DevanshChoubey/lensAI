# Wave 4: other kinds, Secrets, custom resources, Overview

Done when every sidebar entry from StatefulSets to Roles opens a live list with a detail panel
(as the mock's `KINDS` table and `kindDetail` show), Secrets list keys and sizes with values
hidden and a confirmed, time-limited reveal, Custom resources list discovered kinds by API group
(forbidden kinds marked) and open a kind's instances with its printer columns, and Overview shows
ready counts, needs attention, capacity (metrics or an honest "no metrics server"), objects by
kind and recent warnings; the Nodes list gains CPU and Memory columns from the same metrics. All
in the mock (`design/mock/NOTES.md`: Overview, Other kinds, Secrets, Custom resources); the
revealed-value states are added to the mock before task R starts.

## Step 0: interfaces (lens-core, lens-api)

### Lists: one generic shape, one entry per sidebar list

- `ResourceKind` gains `StatefulSet, DaemonSet, Job, CronJob, Service, Ingress, NetworkPolicy,
  ConfigMap, Secret, HorizontalPodAutoscaler, PersistentVolumeClaim, PersistentVolume,
  StorageClass, ServiceAccount, RoleBinding, ClusterRoleBinding` (closed, rule A3; `as_str`,
  `is_namespaced` exhaustive).
- `KindList` (lens-core, closed): one variant per sidebar list from StatefulSets to Roles
  (fourteen: `StatefulSets, DaemonSets, Jobs, CronJobs, Services, Ingresses, NetworkPolicies,
  ConfigMaps, Autoscalers, VolumeClaims, Volumes, StorageClasses, ServiceAccounts, Roles`).
  `KindList::kinds() -> &'static [ResourceKind]` (Roles = RoleBinding + ClusterRoleBinding; the
  others one kind) and `KindList::columns() -> &'static [&'static str]`, matching the mock's
  `KINDS` columns. Secrets are not a `KindList`: they have their own shape below.
- `KindRow { kind: ResourceKind, name, namespace: Option<String>, created: Option<SystemTime>,
  cells: Vec<Cell> }`, cells in `columns()` order (a test per list pins the length).
- `Cell { Text(String), Count { have: u32, want: u32, tone: Tone }, Status { tone: Tone, label:
  String }, Time(SystemTime), Duration(Duration), None, Unknown { reason: String } }`,
  `Tone { Ok, Warn, Bad, Idle }`. Every tone is set by the converter in lens-api: the UI maps a
  cell to a widget and never compares numbers (C5). `Cell::sort_key(&self) -> CellKey` (lens-core,
  total order: None and Unknown last) is the only sort the screens use.
- `ClusterBackend::watch_kind(ctx, list: KindList, scope, sink: WatchSink<KindRow>)`. For Roles
  the backend runs both watches and lens-api merges them: rows sorted by (namespace, name, kind),
  freshness the least fresh of the two, scope `Partial` naming the one that is forbidden or
  failing. The merge is in lens-api, never in the screen.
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
  It is its own gated read in lens-api:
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
- srelens: every new method returns `Unsupported { reason: "not wired yet" }` until task P.
- Step 0 also fixes what its additions break: exhaustive matches over `ResourceKind` in lens-app
  (`screens/events/link.rs::for_object`, and any other), and every `ClusterBackend` test double
  (`examples/logs.rs`, `screens/logs/tests.rs`, others found by the compiler), by delegation.

## Tasks (after step 0)

| Task | Owns | Needs |
|---|---|---|
| P. srelens: kinds, details, secrets and reveal, discovery and Table lists, metrics, version | `lens-api/src/srelens_backend/` | step 0 |
| Q. Other-kinds screen (one generic list and detail for the fourteen lists), all Wave 4 registration and feed wiring | `lens-app/src/screens/kinds/`, `screens/mod.rs`, `app.rs`, `shell/` (registration), palette entries | step 0 |
| R. Secrets screen with the confirmed reveal (value, countdown, Hide, expired) | `lens-app/src/screens/secrets/`, the reveal view in `confirm/` | step 0, Q, mock states |
| S. Custom resources screen | `lens-app/src/screens/crds/` | step 0, Q |
| T. Overview screen, and CPU and Memory columns on Nodes | `lens-app/src/screens/overview/`, `screens/nodes/` (columns only) | step 0, Q |

P and Q run in parallel after step 0; R, S and T in parallel after Q. Every UI task renders PNGs
and is compared with the mock before merge.

## Rules this wave leans on

A1 (forbidden, partial and loading lists say so; never 0 for unknown), A2 (metrics are a
snapshot with a time), A3 (closed kinds), A4 (reveal is destructive), A5 (reveal bound to the
resource version it was confirmed for), C5 (cells and tones computed in lens-api), D7 (secret
values: never logged, never in errors, never sent to the assistant, dropped on expiry, switch
and lock), D10 (lists stay virtualised).
