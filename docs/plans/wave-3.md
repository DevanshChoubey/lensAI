# Wave 3: deployments, nodes, events, problems, command palette

KubeCortex AI (formerly lens-oss). Names below are the current ones.

Done when: the Deployments, Nodes, Events and Problems screens of the mock show live data from
the fixture backend and, once the upstream task lands, from a real cluster; Scale and Restart a
deployment, Cordon, Uncordon and Drain a node run through the Wave 2 confirmation gate (typed name
on protected contexts, dry run shown, bound to the resource version); the command palette opens
every screen and every action the gate offers; and the keyboard map in the mock works. Anything a
screen cannot source (see "What the mock shows that Wave 3 cannot source") is shown as
unsupported or left out, never filled in.

## Step 0: interfaces (kubecortex-core, kubecortex-api)

`kubecortex-core`:

- `ResourceKind` gains `Deployment` (namespaced) and `Node` (cluster-scoped); every match over it
  is exhaustive, no `_ =>`.
- `DeploymentRow { namespace, name, desired, ready, updated, available: u32, rollout:
  RolloutState, paused, strategy: DeploymentStrategy, images, conditions:
  Vec<DeploymentCondition>, created }`. `RolloutState { Complete, InProgress, Stalled,
  ReplicaFailure { reason }, Other(String), Unknown }` is worked out from the conditions by
  `RolloutState::from_conditions` (rule C5). `DeploymentStrategy { RollingUpdate { max_surge,
  max_unavailable }, Recreate, Other(String) }`.
- `NodeRow { name, ready: NodeReady, roles, unschedulable, kubelet_version: Option<String>, internal_ip, zone,
  allocatable_pods: Option<u32>, taints, pressures: Vec<NodePressure>, conditions, created }`.
  `NodeReady { Ready, NotReady, Unknown }` (Unknown is what the mock calls unreachable);
  `NodePressure { Memory, Disk, Pid, NetworkUnavailable }`; `NodeTaint`, `TaintEffect`.
- `pods_per_node(&[PodRow]) -> BTreeMap<String, u32>`: terminated and unscheduled pods are not
  counted. `reason_counts(&[EventRow], warnings_only) -> Vec<EventReasonCount>` for the Events
  "Reasons" panel.
- `Problem { severity, kind, object, summary, since, freshness }`, `Severity { Failing, Stuck }`,
  `ProblemKind { CrashLoop, ImagePull, Pending, NodeNotReady, NodeUnreachable, NodePressure,
  RolloutStuck, ReplicaFailure, Unavailable }`, and the pure
  `find_problems(&ProblemInputs) -> Vec<Problem>` (sorted by severity, object, kind; a pod
  pending less than `PENDING_GRACE` (5 minutes) is not a problem). `Freshness::least_fresh`
  combines the inputs' freshness.
- `Action` gains `ScaleDeployment { replicas: u32 }`, `RestartDeployment`, `CordonNode`,
  `UncordonNode`, `DrainNode`. Risk: `DeletePod`, `DrainNode` and `ScaleDeployment { replicas: 0 }`
  are Destructive; the rest Write. Verbs: Scale, Restart, Cordon, Uncordon, Drain.
- `ActionOutcome` gains `Partial { done, remaining: Vec<String> }` for a drain that cordoned and
  evicted some pods but left others.

`kubecortex-api`:

- `ClusterBackend` gains `watch_deployments(ctx, scope, sink)` and `watch_nodes(ctx, sink)`.
  `watch_events` is reused with `involved: None` for the Events screen. `prepare` and `execute`
  handle the new actions.
- `Api::watch_deployments`, `Api::watch_nodes`; `Api::problems(&ContextId, &ProblemSources)` (pods and deployments are passed with the scope they were opened with),
  `Api::event_reasons(&Watch<EventRow>, warnings_only)`, `Api::pods_per_node(&Watch<PodRow>,
  &NamespaceScope)` (a one-namespace pod list gives `Unsupported`: it cannot count a node).
- `Api::problems` is a pure function over the latest snapshots of the watches the screen has
  open. It returns `None` while the first lists arrive; a missing, forbidden or partial input makes
  the result `Partial` and names it (A1); the result's freshness, and each problem's, is the least
  fresh input's, so a problem worked out from a dropped watch is marked stale (A2).
- `FixtureBackend` implements everything with fictional data modelled on the mock (6 deployments
  with `ledger-sync-api` and `payments-gateway` stalled; 4 nodes: one under memory pressure, one
  cordoned on an older kubelet, one unreachable). `Scenario` gains `deployments`, `nodes`,
  `drain_blocked`.
- `UpstreamBackend` answers the new watches with `Unsupported` ("not wired in this build yet") and
  the new actions with an error ("nothing was changed"). `kubecortex_backend/tests_stubs.rs` pins
  this and is deleted by the upstream task, as Wave 2 task G deleted its stubs test.

### Decisions

**Drain is cordon plus evictions that honour PodDisruptionBudgets.** `DrainNode` does exactly:
(1) set `spec.unschedulable = true` on the node, then (2) create an Eviction for every pod on the
node that a drain would evict, through the eviction subresource, which the API server refuses
while a PodDisruptionBudget would be violated. It is meant to skip what
`kubectl drain` skips by default: DaemonSet-managed pods, mirror (static) pods, and pods already
terminated. As built, the fixture has no owner data and counts every non-terminated pod on the
node, so its numbers include DaemonSet pods; task K implements the real skip list. It does not delete
pods directly, and it does not force: a pod with no controller is evicted and not recreated, an
`emptyDir` is lost; the effect text says so. A pod an eviction cannot take (budget, or any
refusal) stays; the outcome is then `ActionOutcome::Partial { done, remaining }` naming each pod
left and why, never `Done`. The node stays cordoned after a partial drain; the user uncordons it.

**A server dry run exists for drain, as a composite (unverified: see "Unverified").** No single call drains, but both of its
calls accept `dryRun`: the node patch (`PatchParams.dry_run`) and each Eviction
(kube-core 4.2.1: `EvictParams.post_options.dry_run`, a `PostParams`, sends `dryRun=All` on the
Eviction create; the same struct's `delete_options` is a `DeleteParams` with its own `dry_run`). The backend's
`prepare` runs the cordon dry run and one eviction dry run per pod and folds them into one
`DryRun::Accepted { summary }` ("cordon node X; evict N pods; M blocked by a PodDisruptionBudget:
...") or `Rejected`. If the cluster cannot dry-run an eviction (an old server, or a refused
verb) the backend returns `NotOffered`, which the gate refuses: fail closed.

**Reconciling the wave-2 "as built" gate rule.** Wave 2 said the gate refuses when the action
supports a dry run and the dry run is not `Accepted`, and that an action without a dry run would
set `supports_dry_run` false. Two choices were possible for drain: mark it `supports_dry_run =
false` (so it could be confirmed with no preview) or keep the rule and have the backend produce a
composite preview. The second is chosen: `supports_dry_run` is true for every Wave 3 action
including drain, the gate rule is unchanged, and no per-action override is added. Why: drain is
the most dangerous action in the app (it moves a whole node's workload); a rule that let it
through with no preview because "no single call exists" would turn the safest-looking case into
the least-checked one. The cost is that a cluster that cannot dry-run evictions cannot be
drained from here; that is a refusal the user can understand, and `kubectl drain` remains. Task K
must make the drain dry-run summary say that evictions are previewed one by one and that pods may
change between preview and confirmation: the resource version binds the cordon only, and the
server checks each eviction again when it runs (A5). The fixture's summary and the `effect()` text
do not say this yet; it is a requirement on task K, not as built. That an eviction dry run reports
PodDisruptionBudget blocks at all is unverified (see "Unverified"): the composite preview rests
on it.

**Version binding.** Scale, Restart, Cordon and Uncordon send the object's `resourceVersion` as a
precondition, so a changed object is a `Conflict`, never retried (A5). A node's version moves
whenever the kubelet posts status, so conflicts on node actions are expected and not a bug; the
dialog already says "start again". (Derived from how node status updates work; not yet observed
against a cluster.)

**Restart** sets the pod template annotation `kubectl.kubernetes.io/restartedAt` to the time
read from the injected `Clock`, never `SystemTime::now()` in the backend (A7). **Scale** uses the
deployment's `replicas` field; replicas above `i32::MAX` are refused before any call (the API
field is a 32-bit integer; A8).

## Tasks (after step 0)

| Task | Owns | Needs |
|---|---|---|
| K. upstream deployments, nodes and actions | `crates/kubecortex-api/src/kubecortex_backend/` (replaces `stubs.rs`, `tests_stubs.rs`; extends `reads.rs`, `actions.rs`) | step 0 |
| L. Deployments screen, and the generalised confirmation request | `kubecortex-app/src/screens/deployments/`, `kubecortex-app/src/confirm/` (replaces `request_delete` with a request for any `Action`, scale's replicas input, the partial-outcome view) | step 0, Wave 1 F, Wave 2 H |
| M. Nodes screen | `kubecortex-app/src/screens/nodes/` | step 0, Wave 1 F, L's confirm change |
| N. Events and Problems screens | `kubecortex-app/src/screens/events/`, `kubecortex-app/src/screens/problems/` | step 0, Wave 1 F |
| O. Screen registration, command palette and keyboard map | `kubecortex-app/src/palette/`, `kubecortex-app/src/keymap.rs`, `kubecortex-app/src/screens/mod.rs`, `kubecortex-app/src/shell/` (registration only), `kubecortex-app/src/app.rs` (registration only) | step 0, Wave 1 F |

Task K detail: its own kube calls with `dryRun` and a `resourceVersion` precondition (as Wave 2
G); watches over the raw objects so conditions, images, strategy and zone are available (the
current upstream summary rows do not carry them; if they cannot be sourced from the pinned upstream
rev, an upstream patch is the alternative and is filed in `docs/interface-requests.md`); the
`Clock`-injected restart stamp; the drain composite dry run, failing closed with `NotOffered`;
eviction through the Eviction subresource only.

Only L edits `kubecortex-app/src/confirm/`. The shared screen registration (`Screens` in
`kubecortex-app/src/screens/mod.rs`, the `Screen` enum and nav groups in `kubecortex-app/src/shell/`, and the
wiring in `kubecortex-app/src/app.rs`) is owned by task O, which lands first as a one-line-per-screen
registration; L, M and N then fill their directories. Any other shared type is filed in
`docs/interface-requests.md`.

## What the mock shows that Wave 3 cannot source

Shown as unsupported or omitted, never faked:

- CPU and memory use (needs metrics-server; no metrics in this wave).
- The "older" kubelet badge: needs the control-plane version.
- Delete deployment, Roll back, Node shell: not in the action set.
- Helm problems, ReplicaSets and pods in the deployment detail, the progress-deadline countdown,
  "Ask why", grouping problems by owner.
- `since` for CrashLoop and ImagePull problems (pod rows carry no transition time).
- The mock's Restart and Cordon without a confirmation, and its typed first-label node name.
  One rule for Wave 3: every one of the five actions goes through `Api::prepare` and
  `Api::confirm` and opens the confirmation dialog with the dry run shown (A4), including the
  Write-risk ones, although `ActionRisk::needs_confirmation` is false for Write. The typed name
  is the object's name on protected contexts, as in Wave 2. The mock is wrong on this point and is
  not changed here (design/ is not touched).
- Partial drain copy ("partly done", "Not done: ..."): the mock has no such state; the words in
  `confirm/view.rs` are new.

## Not in Wave 3

Metrics, the AI helper, Helm, port-forward, exec/shell, editing YAML, multi-cluster views, any
action beyond the five above.

## Unverified

- Condition reason strings (`ProgressDeadlineExceeded`, `NewReplicaSetAvailable`, ...) and node
  condition semantics are derived from memory of the Kubernetes docs; test provenance marks them
  `pending` until observed on a cluster.
- Whether an Eviction with `dryRun=All` on a real API server reports a PodDisruptionBudget block
  (rather than succeeding without checking budgets). The composite drain preview rests on it; if
  it does not, drain must be `NotOffered` and so refused until another preview exists.
- That kube 4.2.1 and the pinned upstream rev let task K send eviction and node patch dry runs
  with a `resourceVersion` precondition.
- Node `resourceVersion` churn from kubelet heartbeats.
- The deployment `ReplicaFailure` and node `Unknown` readiness mapping to the mock's wording.
- `Api::problems` is partial for a single-namespace pods or deployments list (named in the
  result); it is complete only with all-namespaces lists.
- Nothing in this step touches a live cluster.

## Task K as built (upstream deployments, nodes and actions)

Files: `crates/kubecortex-api/src/kubecortex_backend/` gains `raw_watch.rs` (the watch loop and its pure
reducer), `deployments.rs`, `nodes.rs` (watch plus exact converters), `patch_actions.rs` (scale,
restart, cordon, uncordon), `drain.rs` (calls) and `drain_plan.rs` (pod selection, eviction
answers, summaries). `stubs.rs` and `tests_stubs.rs` are deleted: they pinned the "not wired"
answers this task replaces on purpose.

- **Watches** are kube-rs watchers over `Api<Deployment>` and `Api<Node>`; upstream's summaries
  lack what the screens need and its generic loop is private (`docs/upstream-patches.md`). Rows
  are replaced only when a list finishes or an object changes; a re-list marks the shown rows
  stale until it ends; a 403 ends the watch with a `Forbidden` failure; any other error is retried
  with backoff, and before the first list it is shown as a failure rather than as nothing. Forbidden
  namespaces are **not** reported as `Partial`: like the pod watch, every update is `Complete`
  and a 403 fails the whole watch. An object that cannot be converted exactly fails the update
  naming it.
- **Absent values**: status counts the API omits read 0; `spec.replicas` absent reads 1 (the
  API default); `allocatable.pods` absent reads 0 and `nodeInfo` absent reads an empty kubelet
  version, because `NodeRow` cannot say "unreported" (filed in `docs/interface-requests.md`).
  Taints are listed as the API reports them, including the automatic `unschedulable` taint.
- **Patches** are JSON merge patches on the object itself (not the scale subresource), carrying
  `metadata.resourceVersion`, sent with `dryRun=All` and then for real, field manager `kubecortex`.
  The dry run `Accepted` summary is built from the object the server returns and is `NotOffered`
  if that object does not show the change.
- **Restart stamp**: the backend now holds an `Arc<dyn Clock>` (default `SystemClock`; a
  crate-private `with_clock` for tests). Until `kubecortex-app` passes its own clock the production stamp
  is the system clock, read inside the backend; filed. The dry run and the real call each stamp
  their own time. Format: RFC 3339 UTC, whole seconds.
- **Drain**: cordon dry run, then one list of the pods with `spec.nodeName`, then one eviction
  dry run per evictable pod (8 in flight, order kept). Skipped: pods whose controller is a
  DaemonSet, mirror pods, phase `Succeeded`/`Failed`, and pods already being deleted. Pods with
  no controller are evicted and the summary counts them. Answers: 2xx accepted; 429 blocked
  (named a PodDisruptionBudget when the Status cause is `DisruptionBudget` or the text says so);
  404 gone; 401/403 on the dry run `Rejected`; any other code on the dry run `NotOffered`; no
  answer on the dry run an error. The real run re-lists, evicts one pod at a time in sorted
  order with no retry and no wait, and ends `Done` only if every eviction was accepted or the pod
  was already gone; otherwise `Partial` with one line per pod. After a successful cordon no path
  returns `Failed` or `Conflict`. "Accepted" means the server accepted the eviction, not that the
  pod has exited. The summary promises no eviction count: each dry run is independent, so a
  budget with one disruption left can pass several pods.
- **Evictions carry no preconditions and no `deleteOptions`**: kube-core 4.2.1 serialises the
  body key as `delete_options`, which the API would ignore (see upstream patches).

Resolved from source (offline): kube 4.2.1 builds `dryRun=All` on both the patch and the Eviction
URL and the patch body carries `metadata.resourceVersion` (request-building tests); the upstream
rev has no raw-object watch and no eviction helper, so these calls are ours.

Still unverified (needs a real API server; the tests that touch them are marked `pending` in
their provenance): that a stale `resourceVersion` in a merge-patch body answers 409; that an
Eviction with `dryRun=All` reports a PodDisruptionBudget block (and the `DisruptionBudget` cause
string, and 429 for it); that the API server accepts the eviction body kube-rs sends (no
`apiVersion`/`kind`); node `resourceVersion` churn from kubelet heartbeats; the condition reason
strings; that the dry-run response echoes the patched fields. The field docs used as provenance
are those compiled into `k8s-openapi` 0.28 (the API reference text), read offline; the
kubernetes.io pages were not re-fetched.

## Wave 3 complete (2026-11-29)

Merged: K, O, N, L, M (main 90716b5). Differences from the mock that stay, by decision: no CPU or
Memory columns and no Overview metrics (Wave 4); no bulk select, Columns menu or All/Failing/
Pending chips on Deployments; no node shell or kubelet log (Wave 5); "Ask why" on Problems
(Wave 7); table cells cut long text with the full text on hover where the mock wraps.

Close-out task (before Wave 4 step 0):

- [x] `kubecortex-app` passes its clock to `UpstreamBackend` (accepted request).
- [x] `NodeRow.allocatable_pods` and `kubelet_version` become `Option` (accepted request); K's
  converter and M's `pods_text`/`version_text` follow.
- [x] Deployments and Nodes keymap scopes (Up, Down, Open, FocusFilter, CloseDetail) in the one
  `BINDINGS` table, shown in the overlay and hint bar (accepted request).
- [x] The Problems freshness line names its sources ("watching pods, deployments, nodes and events", the four Problems inputs), as the
  mock does, instead of "watching N problems".
- [x] Plural agreement in the fixture drain summary ("1 pods").
