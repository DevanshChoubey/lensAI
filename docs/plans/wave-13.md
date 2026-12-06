# Wave 13: more built-in kinds and workspace

Disjoint from Waves 10 to 12 (different modules), so it can run alongside them. Capability list from
a private research catalogue of public release notes (kept outside the repo); design only from the mock.

Done when:

- **Gateway API view** (`gateway.networking.k8s.io`): GatewayClass, Gateway (listeners with attached-route
  counts and conditions), HTTPRoute, GRPCRoute, TLSRoute, TCPRoute, ReferenceGrant, BackendTLSPolicy;
  a Service's "Routes" section from `backendRefs`; parent and backend links from fields only.
  Experimental kinds that are not served are `NotInstalled`.
- **Admission view**: ValidatingWebhookConfiguration and MutatingWebhookConfiguration (rules, failure
  policy, namespace and object selectors, the Service or URL they call, timeouts),
  ValidatingAdmissionPolicy and its bindings (`admissionregistration.k8s.io/v1`, GA in 1.30),
  MutatingAdmissionPolicy where served (alpha or beta; absent on kind 1.30, observed via discovery). CEL
  expressions shown as text with the validation messages.
- **Device resources (DRA)**: DeviceClass, ResourceClaim, ResourceClaimTemplate, ResourceSlice; claims per
  pod, devices per node. The API is GA in 1.34; on an older cluster the screen states which version is
  served or that none is (kind 1.30: none by default, observed via discovery).
- **Applications view**: workloads grouped by `app.kubernetes.io/name`, `instance` and `part-of`, with a
  "No app labels" group; status rolled up by an engine rule written in the plan's test.
- **Aggregated logs** for a Deployment, StatefulSet, DaemonSet or Job: every current pod's container
  streams merged by timestamp, each line labelled with its pod; a pod that cannot be read is listed, never
  silently dropped; capped and virtualised (D10).
- **Saved searches** and **saved column choices** per kind, in settings.
- **Pinned contexts** with a user-chosen colour and short name (closes U3's "no context alias setting").
- **Split view**: two content panes side by side, each with its own screen, keyboard focus moved by a key
  drawn in the keyboard map.
- **Deep links**: `<app>://context/<ctx>/<kind>/<ns>/<name>` handled at launch and by a running instance;
  registered by the user's desktop entry (local, no download). A link to a context the user does not have
  says so.
- **ServiceAccount kubeconfig**: gated; TokenRequest with a duration the user picks; written to a file the
  user picks with 0600; the token never in logs, Debug or errors (D7).
- **Editor**: switch the API version shown (for kinds served at more than one), managedFields hidden by
  default.
- **Metrics source**: Prometheus or VictoriaMetrics found through the service proxy (or a URL typed in
  Settings) gives CPU, memory and restart charts for pods, workloads and nodes; without it, metrics-server
  numbers only, labelled. Queries are fixed PromQL written in the plan's tests, never typed by a model.
  **Superseded by Wave 16** (`docs/plans/wave-16.md`, owner decisions 2026-12-01).
- **Offline switch**: one setting that blocks every outbound call the app itself makes (assistant
  provider, update checks); cluster API servers are unaffected; the assistant panel and twin say "Offline
  switch is on".

## Tasks

| Task | Crate | What |
|---|---|---|
| 13a network and admission kinds | kubecortex-api, kubecortex-core | Gateway API, admission. |
| 13b DRA and applications | kubecortex-api, kubecortex-core | DRA kinds, app grouping. |
| 13c aggregated logs | kubecortex-api | Merge, labels, cap. |
| 13d workspace | kubecortex-app, kubecortex-api | Saved searches, columns, pinned contexts, split view, deep links. |
| 13e access and editor | kubecortex-api | SA kubeconfig, API version switch. |
| 13f metrics | kubecortex-api | **Superseded by Wave 16** (`wave-16.md`); not built here. Was: Prometheus discovery, fixed queries, charts' data. |
| 13g offline switch | kubecortex-api, kubecortex-app | The setting and its states. |
| 13h screens | kubecortex-app | All of the above after M13. |
| 13i live tests | e2e | Gateway API CRDs hand-written; webhooks and VAP real on kind 1.30; DRA absent state; aggregated logs from a 3-replica Deployment; SA kubeconfig used to list pods. |

## Mock first (M13)

One state per bullet above, plus each absent or unsupported state.

## Downloads

None. A kind node image at 1.34 (to test DRA present) would be a download and waits for the owner's yes.

## As built: 13a (engine)

Engine only (kubecortex-core, kubecortex-api, e2e). No kubecortex-app and no mock changes; the Wave 13 mock pass comes
later. Branch `wave10/w13-net-admission`.

**kubecortex-core** (new modules, shared files touched only for `mod` and `pub use` lines in `lib.rs`):
- `known.rs`: `Known<T>` (`Value` or `Unsupported { reason }`), the `closed_enum!` macro (`wire`, and
  `parse(field, value)` that never maps an unknown string to the nearest value, A3), `KindServed`
  (`Served { version }`, `NotInstalled { group, kind }`, `UnsupportedVersion { served, known }`),
  `pick_version`, and `KindServed::unsupported_reason` (names the group and kind looked for).
- `gateway.rs`: `GatewayKind` (8 kinds, group, plural, scope, known versions in preference order),
  `GatewayKindState`, `GwCondition` (status closed `True/False/Unknown`, reason and message verbatim),
  `Health` and `health_of` / `route_health` / `worst_health`, `GatewayRow` (typed `GatewayFacts`),
  `GatewayDetail` (`ListenerView` with attached-route counts and conditions, `ParentView`,
  `BackendView`, `GrantFrom/To`, `AncestorView`), and the pure `service_routes(ns, name, routes, grants)`.
- `admission.rs`: `AdmissionKind` (6 kinds), `AdmissionKindState`, closed enums (`FailurePolicy`,
  `SideEffects`, `MatchPolicy`, `ReinvocationPolicy`, `Operation`, `RuleScope`, `SelectorOp`,
  `ValidationAction`, `ParamNotFound`, `PatchType`), `WebhookView`, `ClientTarget` (service or URL),
  policy, binding and mutation views. CEL is text only.

**kubecortex-api**: seven new `ClusterBackend` methods with `Unsupported` defaults (`gateway_kinds`,
`list_gateway`, `get_gateway`, `service_routes`, `admission_kinds`, `list_admission`, `get_admission`),
so the wrapper test doubles need no change. `Api` tickets in `api/net.rs` (`gateway_kinds`,
`gateway_list`, `gateway_detail`, `service_routes`, `admission_kinds`, `admission_list`,
`admission_detail`). `UpstreamBackend` reads in `kubecortex_backend/gateway/` and `admission/` (parse is pure
over JSON), with shared `net_read.rs` (discovery through `Client::list_api_groups` and
`list_api_group_resources`, dynamic reads) and `net_json.rs`. kube is reached only through
`kubecortex_kube::kube` (C2). Presence comes from discovery, not from CRDs, so a user who may not list CRDs
still gets an answer. `FixtureBackend`: `Scenario.net` (`NetScenario`); `staging-eu` has Gateway API (no
`TLSRoute` or `TCPRoute`), webhooks, a policy and a binding, and no `MutatingAdmissionPolicy`;
`kind-dev` has none of the Gateway API kinds.

**Rules applied.** A kind not served is `Unsupported` with the group and kind (never an empty list).
Statuses, `failurePolicy`, `sideEffects` and the other closed fields parse closed; a reason string is kept
verbatim. A listener with no status has `attached_routes: None`, never 0. A route status for a parent the
spec no longer lists is kept. An object with no name, or a creationTimestamp that is not RFC 3339, fails
the read naming it. `Fail` webhooks are counted per configuration (`fail_closed`); an unknown failure
policy is not counted. A cross-namespace backendRef is `Granted` only when a ReferenceGrant in the
Service's namespace matches the route's group, kind and namespace and the Service (by name or any name).

**Provenance and limits.** Tests are `derived`, with the reasoning in each; every fact not confirmed
against a reference page is marked `pending:` inside the test that depends on it. Pages fetched on
2026-11-30 and only in part (the fetch tool returns an excerpt, then the rest by offset).
Confirmed: Gateway API spec characters 0 to 300000 of 338458 (kinds and versions per kind, `allowedRoutes`,
TLS modes, ParentReference group and kind defaults and namespace rule, ListenerStatus, RouteParentStatus,
ReferenceGrant from/to, PolicyStatus ancestors, the need for a ReferenceGrant); the validating and
mutating webhook configuration pages (failurePolicy Fail, matchPolicy Equivalent, timeoutSeconds 10,
sideEffects None or NoneOnDryRun in v1, reinvocationPolicy Never or IfNeeded default Never, selectors,
matchConditions); ValidatingAdmissionPolicy (spec fields, failurePolicy Fail, Validation fields, reason
values); the binding (policyName, validationActions Deny, Warn, Audit).
**Not confirmed, so `pending`**: BackendObjectReference defaults (group empty, kind Service) and the
BackendRef weight default 1; BackendTLSPolicy field names; WebhookClientConfig (service port default 443);
RuleWithOperations (operations values, scope values and default); MatchResources sub-fields; ParamRef and
`parameterNotFoundAction` values; and everything about `MutatingAdmissionPolicy` (its reference page
returned 404; it is read at `v1`, `v1beta1` or `v1alpha1` as served, with the 1.32 to 1.34 shapes, and kind
1.30 does not serve it). Two applied defaults rest on that (port 443, scope `*`, backend group and kind).

**A1 decisions.** A listener with no `port` is `None`, not 0. Every controller's status for one parentRef
is kept (one `ParentView` per status entry). `route_health` claims `Healthy` only when every parent has
status and all are healthy; one silent parent makes it `NoStatus` (a failing parent still wins). The fixture
answers a missing object with a `QueryResult::Error`, as the real server's 404 does, and `Unsupported` only
for a kind not served.

**Live tests** (`e2e/tests/live/net.rs`, scenarios `e2e/scenario/20-net-crds.yaml` and `21-net.yaml`; `run.sh` deletes the net objects by explicit name, applies the CRDs, waits for `Established`, then applies the rest): hand-written
minimal Gateway API CRDs (GatewayClass, Gateway, HTTPRoute at v1, with the `unapproved` api-approved
annotation that `*.k8s.io` CRDs need), a Gateway whose status the test writes through the status
subresource, a ValidatingWebhookConfiguration (failurePolicy Ignore, a Service that does not exist,
selectors that match no scenario object), a ValidatingAdmissionPolicy and an Audit-only binding. They
compile with `cd e2e && cargo build --tests --offline --features kubecortex-api/fixtures` and are **unrun**: the
kind cluster is shared and the owner runs the suite. Without that feature the e2e crate does not build:
`kubecortex-api` uses `TwinSeed`, which is gated on `fixtures`, and `e2e/Cargo.toml` (as on main) does not enable
it. That is not caused by this task and is left as is. The `e2e/` directory is main's (it was not on this
branch's base), unchanged except for this task's additions: the root `Cargo.toml` gets `exclude = ["e2e"]`,
and `e2e/run.sh`, `e2e/src/scenario.rs` and `e2e/tests/live/main.rs` get a few lines.

**Open.** No watch (list reads are snapshots, re-read on demand); no Service "Routes" section is wired into
`KindDetail` yet (that is the screen task 13h, using `Api::service_routes`); Gateway API status written by a
real controller, `MutatingAdmissionPolicy` against a served cluster, and an unreadable object inside a list
(which fails the whole list naming it) are `pending` until the live run.
