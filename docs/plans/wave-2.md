# Wave 2: the confirmation gate, delete pod, pod detail, logs

Done when: selecting a pod opens the detail panel (Overview, YAML read-only, Events, Logs tabs as
in the mock); Delete opens the confirmation (context with colour, namespace, kind, name, effect,
dry-run result; typed name on protected contexts) and runs bound to the resource version it was
confirmed for; switching context cancels a pending confirmation; logs stream with a "N lines
dropped" marker when the UI falls behind. All in the mock already.

## Step 0: interfaces (kubecortex-core, kubecortex-api)

`kubecortex-core`:

- `ResourceKind { Pod, Namespace, Event }` (closed; later waves add variants, rule A3).
- `ObjectRef { context, namespace: Option<String>, kind: ResourceKind, name }`.
- `Action { DeletePod }` with `risk() -> ActionRisk` (DeletePod is Destructive), `verb()`
  ("Delete") and `effect(&ObjectRef) -> String` ("Deletes pod api-1 in payments on staging-eu.
  Its controller, if any, creates a replacement.").
- `DryRun { Accepted { summary }, Rejected(QueryError), NotOffered { reason } }`.
- `ActionOutcome { Done { summary }, Conflict { confirmed_version, message }, Cancelled { reason },
  Failed(QueryError) }`.
- `PodDetail { row: PodRow, labels, annotations (BTreeMap), containers: Vec<ContainerDetail>,
  conditions: Vec<PodCondition>, owner: Option<OwnerRef { kind: String, name }>,
  pod_ip: Option<String>, qos_class: Option<String>, service_account: Option<String> }`.
- `ContainerDetail { name, image, ready, restarts: u32, state: ContainerState,
  last_termination: Option<ContainerState> }`;
  `ContainerState { Running { started: Option<SystemTime> }, Waiting { reason, message },
  Terminated { reason, exit_code: i32, finished: Option<SystemTime> }, Unknown }`.
- `PodCondition { kind: String, status: ConditionStatus { True, False, Unknown, Other(String) },
  reason, message }`.
- `EventRow { namespace, involved: (ResourceKindName = kind String, name), event_type:
  EventType { Normal, Warning, Other(String) }, reason, message, count: u32,
  first_seen: Option<SystemTime>, last_seen: Option<SystemTime> }`.
- `LogLine { seq: u64, text: String }` (control characters other than tab removed, rule D5).
- `StreamState { Connecting, Open, Ended, Failed(QueryError) }`.

`kubecortex-api`:

- `BoxFuture<T = ()>` (default keeps Wave 1 code unchanged).
- `ClusterBackend` gains: `prepare(&Action, &ObjectRef) -> BoxFuture<Result<(String /*resourceVersion*/,
  DryRun), QueryError>>` (reads the object, then server-side dry run bound to that version);
  `execute(&Action, &ObjectRef, resource_version: &str) -> BoxFuture<ActionOutcome>` (real call
  with a resourceVersion precondition, so a changed object is a Conflict, never retried, A5);
  `get_pod(ctx, ns, name) -> BoxFuture<QueryResult<PodDetail>>` (Snapshot freshness);
  `get_yaml(&ObjectRef) -> BoxFuture<QueryResult<String>>` (managedFields removed, unknown fields
  kept, A9); `watch_events(ctx, scope, involved: Option<ObjectRef>, sink: WatchSink<EventRow>)`;
  `stream_logs(LogRequest, LogSink) -> BoxFuture`.
- `ActionPlan` (in kubecortex-api; opaque fields): action, target, resource version, effect, dry run,
  risk, the context epoch it was prepared in, and `needs_typed_name`.
- `Api::prepare(action, target) -> Ticket<Result<ActionPlan, QueryError>>`;
  `Api::confirm(plan, Confirmation { typed_name: Option<String> }) -> Ticket<ActionOutcome>`:
  refuses (`Cancelled`) when the context epoch changed since prepare, when the plan's dry run was
  not `Accepted` and the action has no NotOffered override, or when the context is protected and
  `typed_name` does not equal the target name. The gate lives here so the UI, CLI and MCP share
  it (A4).
- `Api::set_protected(&ContextId, bool)`, `Api::cancel_pending(&ContextId)` (bumps the epoch; the
  app calls it on context or namespace switch, A5).
- `Api::get_pod`, `Api::get_yaml` return tickets; `Api::watch_events` returns a `Watch<EventRow>`.
- `LogRequest { context, namespace, pod, container: Option<String>, previous: bool,
  tail_lines: Option<u32> }`; `Api::stream_logs(req) -> LogStream`: a bounded ring (default
  20,000 lines) with `lines_after(seq) -> (Vec<Arc<LogLine>>, dropped_before: u64)`, `state()`,
  `generation()`, cancel on drop. Oldest lines are dropped and counted, never lost silently (D3).
- `FixtureBackend` implements all of it (delete succeeds or conflicts per scenario; logs from a
  script, including a burst that overflows the ring).

### Step 0 as built (clarifications to the above)

- The gate refuses when the action supports a dry run (`Action::supports_dry_run`, true for
  DeletePod) and the dry run is not `Accepted`; a `Rejected` dry run is always refused. There is
  no per-action NotOffered override yet: an action without a dry run would set
  `supports_dry_run` to false.
- Extra `kubecortex-core` items the gate needs: `Action::target_kind`, `Action::supports_dry_run`,
  `ResourceKind::{as_str, is_namespaced}`, `sanitize_log_text`.
- Backends do not decide freshness (A2): `Api::get_pod` and `Api::get_yaml` replace whatever
  freshness the backend set with `Snapshot { at: clock.now() }`.
- `ClusterBackend::prepare` returning an empty resource version is an error in `Api::prepare`;
  a confirmation is never bound to a made-up version.
- `Api::stream_logs_with_capacity(req, n)` exists for tests; `Api::stream_logs` uses
  `DEFAULT_LOG_CAPACITY` (20,000). `lines_after(seq)` counts from 1: `lines_after(0)` returns
  everything held, and `dropped_before` is how many lines after `seq` were evicted before the
  first line returned.
- Fixtures: logs and YAML are scripted per `(namespace, pod)`; `previous` and `tail_lines` are
  ignored. A fixture delete returns `Done` but does not remove the pod from the scripted lists.
- Task G (merged) wired `UpstreamBackend` for real and deleted `api/tests_kubecortex_stubs.rs`.
  Deletes carry a `resourceVersion` precondition only, not the UID: the frozen `execute` has no
  UID, and a resourceVersion already changes when a pod is replaced (open request in
  `docs/interface-requests.md`). Verified on a live kind cluster (v1.30.0) on 2026-11-29 by the
  `e2e/` suite (`e2e/run.sh`): contexts, pod, deployment, node and event lists and states
  (CrashLoopBackOff, ImagePullBackOff, Pending), logs (current and previous), Problems, and the
  gated pod delete bound to the resourceVersion (a stale plan is a `Conflict`, the pod stays).
  Open items from the live run: `docs/plans/wave-7c-e2e.md`.

## Tasks (after step 0)

| Task | Owns | Needs |
|---|---|---|
| G. upstream actions and reads | `kubecortex_backend.rs` (+ a `kubecortex_backend/` split if it passes 800 lines) | step 0 |
| H. Confirmation dialog and delete pod | `kubecortex-app/src/confirm.rs` | step 0, Wave 1 F |
| I. Pod detail panel | `kubecortex-app/src/screens/pod_detail/` | step 0, Wave 1 F |
| J. Logs view | `kubecortex-app/src/screens/logs.rs` | step 0, Wave 1 F |
