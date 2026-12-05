# Wave 16: Prometheus as a metrics source

Supersedes task 13f (`docs/plans/wave-13.md`). Design approved by the owner on 2026-12-01; this plan
records the decisions, the phases, the rules each step leans on, the tests with their provenance and
what stays open.

Done when:

- **History comes from a Prometheus the cluster already runs** (kube-prometheus-stack, Prometheus
  Operator, VictoriaMetrics), reached through the API server's service proxy, or through a
  port-forward when the user chose it after the proxy could not reach the pod. Pod detail shows 1 h
  of CPU, memory and restarts (phase 1); nodes, workloads and PVCs follow (phase 2).
- **Every figure says where it came from** (metrics-server or Prometheus, with the sample time).
  Sources are never merged or averaged.
- **Nothing a model writes is ever sent as PromQL.** The assistant, MCP and the twin ask for a named
  query from a closed enum (phase 3); the PromQL lives in one table in `kubecortex-api`.
- **Every failure is its own state** (A1): not checked, forbidden by RBAC, refused by an auth proxy,
  control plane cannot reach the pod, unreachable, exporter missing, off. Never an empty chart.
- **KubeCortex AI never requires installing a metrics stack.** Without Prometheus the app shows
  metrics-server's "now" figures, labelled, and says history needs a Prometheus the cluster already
  runs. KubeCortex AI installs nothing, offers no install button and downloads nothing for metrics.

## Owner decisions (2026-12-01)

1. **Source:** an in-cluster Prometheus (kube-prometheus-stack, Prometheus Operator,
   VictoriaMetrics) through the API-server service proxy
   (`/api/v1/namespaces/<ns>/services/<svc>:<port>/proxy/`).
2. **Port-forward when the control plane cannot reach the pod (decided, nothing open):** when the
   service proxy answers but the API server cannot reach the Prometheus pod
   (`ControlPlaneCannotReach`), KubeCortex AI **asks with one click** before using a port-forward. It never
   switches by itself. The choice is stored per context in the `MetricsSource` setting
   (`transport: PortForward`), so after that one click the context keeps using the port-forward.
   This replaces the design's "port-forward fallback: off, later phase": the transport type and the
   classification are phase 0, the port-forward wiring (through the existing `forward.rs`) is
   phase 1, no longer phase 5.
3. **AI, MCP and the twin use named queries only** (a closed enum). Model-written PromQL is never
   accepted. The dormant `k8s.prometheusQuery` entry in the in-process agent's allowlist
   (`crates/kubecortex-llm/src/invoker.rs`) is removed and fenced (phase 0).
4. **First user-visible step: pod charts** (1 h of CPU, memory and restarts on pod detail). AI tools
   come in phase 3.
5. **Charts are drawn in egui by us.** No `egui_plot`, no new crate.
6. **External URL** (Thanos, Mimir, Grafana Cloud) later, only when the user types one for a context;
   the Offline switch blocks it. AMP / SigV4 deferred.
7. **Precedence:** metrics-server stays the source for "now" figures (Overview, Nodes columns, HPA).
   Prometheus gives history, network, disk and restarts over time. Every figure is labelled with its
   source; sources are never merged or averaged. Without metrics-server, "now" cells may come from
   Prometheus, labelled "from Prometheus, sampled T".
8. **Detection runs when a metrics screen is first opened**, not when a context is opened (D6).
9. **PvcNearFull / IR-4** is reopened through kubelet volume stats (later phase).
10. **A multi-cluster store with no selector is `Unsupported`** until the user sets a selector
    (phase 4).
11. **The e2e test on kind needs a pinned Prometheus image download.** Ask the owner first (later).

Decided with the phase 1 mock (owner, 2026-12-01):

12. **Port-forward needs the review, after a forbidden proxy and after `ControlPlaneCannotReach`:**
    the one-click "Use port-forward instead" is offered only when a `SelfSubjectAccessReview` says
    the account may use `pods/portforward` in that namespace. A review that was denied, failed or
    not made never offers it (`PortForwardAccess::{Allowed, Denied, NotChecked}`, carried by both
    `ProxyForbidden` and `ControlPlaneCannotReach`).
13. **A port-forwarded pod that restarts or moves** is reconnected to a new ready pod behind the
    same Service on its own, and the status says so. Phase 1 wiring.
14. **More than 8 series:** the 8 with the highest peak in the range are drawn, and the hidden
    ones are named. A sum over the drawn series is never shown as a total.
15. **Step ladder:** `step = max(15 s, ceil(range / 250))`, rounded up to the next of 15 s, 30 s,
    1 m, 90 s, 2 m, 5 m, 6 m, 10 m, 15 m, 30 m, 40 m, 1 h, so a range never has more than 250
    points. 15 m and 1 h give 15 s, 6 h gives 90 s, 24 h gives 6 m. **7 d gives 1 h, not 40 m:**
    604800 / 2400 = 252 steps (253 points), over the limit, so the rule as stated rounds 2420 s up
    to 3600 s (169 points). **Decided (2026-12-01): 7 d -> 1 h.** The "never more than 250 points"
    rule wins; the 40 m in the note was an arithmetic slip. The mock's 40 m text is fixed in
    phase 1.
16. **"Now" stays on the Metrics tab** with the history (UI only).
17. **`MetricsSourceStatus::NoneFound`:** detection ran and found no candidates. An empty
    `Detected` is never used for that.
18. **`Configured`** (set by the user, not checked yet) keeps its variant and gets its own card in
    the UI later.

Decided for phase 2 (owner, 2026-12-01, with the Wave 17 mock):

19. **Metrics is a tab** (Overview | Metrics) on the node, workload (Deployment, StatefulSet,
    DaemonSet) and PVC details, like the pod detail.
20. **Node pod count comes from kube-state-metrics.** The exact metric is `pending` until observed
    on a real cluster (the table uses `kube_pod_info` with its `node` label).
21. **Workload history pods** are the pods Prometheus attributes to the workload through
    `kube_pod_owner`, with the owner chain (Deployment to ReplicaSet) resolved through the API's
    owner references, never by name. Replaced pods are included (every ReplicaSet the Deployment
    controls, scaled to zero or not). Without kube-state-metrics the charts are `Unsupported`
    with the reason. Pods of ReplicaSets that no longer exist are not counted, and the UI says so.
    The chart header's "workload total" is the workload's own query, never a sum of the drawn
    lines. This closes open item 3.
22. **With no metrics-server, "now" stays unknown.** No Prometheus value stands in for it. This
    supersedes the last sentence of decision 7 ("Without metrics-server, 'now' cells may come
    from Prometheus").
23. **No PVC near-full notice yet**; it comes later with `PvcNearFull` (decision 9).
24. **(The VPA filter question is handled in another change.)**
25. **GiB is shown with tenths.** Used is rounded up; free, available and capacity are rounded
    down, so a figure never shows more room than there is. KubeCortex AI applies the same direction to
    the node's "memory available" in MiB (a room figure); listed for the owner to confirm.

## Networking failures this handles, and how each is diagnosed

The service proxy is two hops: KubeCortex AI to the API server (the connection every other screen uses),
then the API server to the Prometheus pod's IP and port. Each hop fails differently, and each
failure is a distinct `MetricsSourceStatus` (A1). Classification reads the **body shape first**, then
the status code: a Prometheus envelope (`{"status": "error", "errorType": ...}`) is Prometheus's own
answer even on a 503 (its query timeout); a Kubernetes `Status` object is the API server speaking;
anything else came from whatever sits behind the proxy.

| What happened | What KubeCortex AI sees | Status | What the user can do |
|---|---|---|---|
| The user may not use `services/proxy` | 403 with a `Status` object, reason `Forbidden` | `ProxyForbidden { detail, port_forward }` | Ask for `get` on `services/proxy` in that namespace. If a `SelfSubjectAccessReview` allows `pods/portforward`, one click: "Use port-forward instead" (decision 12). |
| The API server cannot reach the pod: CNI overlay not routable from the control plane (Calico or a custom CNI on EKS), private GKE without the firewall rule from the control plane to the node port, a security group or NetworkPolicy blocking control plane to node:9090 | 503 (or 500) `Status` whose message reads "error trying to reach service: dial tcp ...: i/o timeout / connection refused / no route to host" | `ControlPlaneCannotReach { detail, port_forward }` | If the `pods/portforward` review allows it, one click: "Use a port-forward instead" (API server to kubelet to pod, which does not need the control plane on the pod network). Stored per context. |
| No ready pod behind the Service | 503 `Status`, "no endpoints available for service" | `Unreachable { detail }` | Check the Prometheus pods. |
| An auth proxy in front of Prometheus (kube-rbac-proxy, oauth2-proxy) refuses the caller | 401 or 403 whose body is not a `Status` object | `BackendAuthRefused` | Grant the user the proxy's permission, or point KubeCortex AI at the unprotected port. |
| The API server itself refuses the credentials | 401 `Status` | not a metrics state: the context's normal `AuthExpired` | Sign in again. |
| Prometheus answers with an error | Prometheus envelope, `status: "error"` (any HTTP code) | a query error with `errorType` and `error`, not a source state | Depends on the error (bad query is a bug in our table; timeout: try a shorter range). |
| The answer is too large or too slow | more than 4 MiB, or more than 10 s | a query error (`BodyTooLarge`, `Timeout`) | Shorter range. |

Provenance: the `Status` object shape and the `Forbidden` and `Unauthorized` reasons are `derived`
from the Kubernetes API conventions (read 2026-12-01). The 503 proxy messages ("error trying to reach
service", "no endpoints available for service") are **not documented** on the pages read, so those
expected values are `pending` until observed on a real cluster (open item 4).

## Types (phase 0)

**kubecortex-core `metrics`** (new module):

- `MetricQuery`: closed enum. Pod/container: `CpuUsage`, `MemoryWorkingSet` (cAdvisor), `Restarts`,
  `OomKills`, `LastTerminatedReason` (kube-state-metrics), `NetRx`, `NetTx`, `FsRead`, `FsWrite`.
  Node: `CpuUsed`, `MemAvailable`, `FsFree` (node-exporter), `PodCount`. PVC: `VolumeUsedBytes`,
  `VolumeCapacityBytes`. Each has a `MetricUnit` (`Millicores`, `Bytes`, `BytesPerSecond`, `Count`)
  and a target scope.
- `MetricTarget`: `Pod(ObjectRef)`, `Workload(ObjectRef)`, `Node(String)`, `Pvc(ObjectRef)`.
  Workload queries are the pod queries summed over the pods the engine resolves through owners
  (IR-3), never by name match.
- `MetricRange` (15 m, 1 h, 6 h, 24 h, 7 d) with `step = max(15 s, ceil(range / 250))` rounded up
  to the next value of `STEP_LADDER` (decision 15).
- `MetricSeries { labels, unit, points }`, `MetricPoint { at_millis, value: i64 }`. Integer
  units only (A8), rounded up. `MetricGap` names what a partial answer is missing (non-finite or
  unreadable samples, series beyond 8 not drawn (the lowest peaks), no data before T, Prometheus warnings).
- `MetricSource`: `MetricsServer` or `Prometheus(PrometheusEndpoint)`, where the endpoint carries
  namespace, Service, port, flavour and `MetricsTransport`.
- `MetricsTransport`: `ServiceProxy` or `PortForward`.
- `MetricsSourceStatus`: `NotChecked`, `NoneFound`, `Detected { candidates }` (never empty),
  `Configured(PrometheusEndpoint)`, `Reachable { flavour, version }`,
  `ProxyForbidden { detail, port_forward: PortForwardAccess }`, `BackendAuthRefused { status }`,
  `ControlPlaneCannotReach { detail, port_forward }`, `Unreachable { detail }`, `ExportersMissing { which }`,
  `Off`.
- `MetricsSource` (per-context setting): `Auto`, `InCluster { namespace, service, port, transport }`,
  `Off`. `External { ... }` is phase 4.
- `quantity::parse_sample_scaled(text, scale)`: exact decimal-string to integer, rounded up, no f64;
  `NaN` and the infinities are a distinct `NonFinite` result; SI suffixes are refused.

**kubecortex-kube `prometheus`**: typed `thiserror` errors; sample values kept as validated decimal
strings (no f64 in the API); non-finite or unparseable samples make the answer partial; a forbidden or
failed Service list is an error, never "none found"; a range query with the provider limits (range
5 min to 7 d, step at least 15 s, at most 250 points; every series returned, the caller picks the
8 to draw); a 4 MiB body cap and a 10 s
timeout; the proxy failure classification above.

**kubecortex-api `metrics`**: `queries.rs` holds the named-query PromQL table, one module, each query
declaring the series and labels it needs; the capability-probe query builder
(`count by (__name__)` over the needed metrics) and its verdict (`Unsupported { "kube-state-metrics
not scraped: <metric> has no series" }`); the conversion from decimal strings to integer series; the
mapping from a proxy failure to `MetricsSourceStatus`. `ClusterBackend` gains
`prometheus_query_range` and `prometheus_probe` (interface requests, below), taking a `MetricQuery`
and a `MetricTarget`, never a PromQL string, answering `not wired yet` by default.

## Query layer rules

- cAdvisor queries filter `container!="",container!="POD"`. A node-exporter join needs a `node`
  label; it is never inferred from `instance`.
- Label values are escaped as the provider templates do (`kubecortex-plugin-host` `render`): a backslash
  and a double quote get a backslash; inside a regex matcher the value is first quoted as Go's
  `regexp.QuoteMeta` does. A value with a control character is refused, not sent.
- Ranges: 15 m, 1 h, 6 h, 24 h, 7 d; `step = max(15 s, range / 250)` rounded up to the ladder
  (decision 15), end aligned to the step. A `rate()` window is `max(5 m, step)`. At most 8 series,
  those with the highest peak; more is `Partial` naming the hidden ones. No total over drawn series. Gaps are never interpolated. A
  range beyond retention is `Partial { "no data before T" }`.
- Single-flight cache keyed by (context, source, query, target, range, step), TTL one step (15 s for
  instant queries), at most 4 queries in flight per source, 10 s timeout, 4 MiB body cap (phase 2 for
  the cache; timeout and cap in phase 0).
- `services/proxy` Forbidden is typed distinctly; phase 1 confirms it with a SelfSubjectAccessReview.

## Phases

0. **(this change)** Bring `prometheus.rs` up to the rules; the core types (with
   `MetricsTransport` and `ControlPlaneCannotReach`); the decimal parser; the range query; the
   named-query table; the probe builder; the proxy failure classification; the interface requests;
   fence the invoker allowlist. **No UI.**
1. Auto-detect and the service proxy; the user picks or confirms in Settings → Context → Metrics
   source; **port-forward through the existing `forward.rs`, offered with one click after
   `ControlPlaneCannotReach`, or after `ProxyForbidden` when the `pods/portforward` review allows
   it, the choice stored per context; a restarted or moved pod is reconnected behind the same
   Service on its own, shown in the status**; pod detail shows 1 h of CPU, memory
   and restarts, drawn in egui. Mock first (F5).
2. Node, workload and PVC queries, network and disk, all ranges, the cache, source labels.
3. `read_metric` (assistant `ReadTool`), `query_metric` (MCP), twin IR-2, memory baseline, OOM peak.
4. External URL with bearer or basic auth, Mimir tenant, cluster selector.
5. SigV4 (AMP).

### UI states for the phase 1 mock

- **Settings → Context → Metrics source:** one state per `MetricsSourceStatus` variant, including
  `ControlPlaneCannotReach` with its one-click "Use a port-forward instead"; several candidates (the
  user picks one); the transport in use; Off.
- **Pod detail charts:** loading; values with source and sample time; gaps; partial (series capped,
  or retention); Unsupported with its reason ("kube-state-metrics not scraped ..."); "metrics-server
  only: now, no history"; Off; proxy forbidden; control plane cannot reach (with the button).
- Range picker: 15 m, 1 h, 6 h, 24 h, 7 d (phase 1 may ship 1 h only; phase 2 makes all five live; the mock shows the picker).

## Tests (E, A6)

| Area | Provenance |
|---|---|
| Response format edge cases: error inside a 200, scalar, `NaN`, infinities, exponent values (`1e+00`), empty matrix, warnings | `derived` from the Prometheus HTTP API page, https://prometheus.io/docs/prometheus/latest/querying/api/, read 2026-12-01. The page names `NaN`, `Inf` and `-Inf` and shows `"1e+00"`; the literal `+Inf` spelling is not on it, so that one spelling is `pending`. |
| Decimal parser: exact values, rounding up, overflow, refusal of SI suffixes | `derived`, worked by hand in the test; proptest over integer parts. |
| Range limits and step | `derived` from `kubecortex-registry/src/extensions/providers.rs:37-45` and the design's step rule, worked in the test. |
| `Status` object, 403 Forbidden, 401 Unauthorized | `derived` from the Kubernetes API conventions (`kubernetes/community` `api-conventions.md`, read 2026-12-01). |
| 503 "error trying to reach service ...", "no endpoints available" | `pending` (not documented on the pages read; observe on a real cluster). |
| Named-query PromQL: the cAdvisor filter, the `node` label requirement, escaping, every variant built | `derived` from the design. Metric and label names (cAdvisor, kube-state-metrics, node-exporter, kubelet) are `pending` until checked against each exporter's docs or a recording. |
| Real cluster recordings under `testdata/prometheus/<flavour>-<version>/` | `pending` (owner-run cluster). |
| No model-facing allowlist carries free PromQL | structural, no expected value. |

FixtureBackend scenarios (present, proxy forbidden, backend auth refused, control plane cannot reach,
kube-state-metrics missing, several candidates, both sources present and disagreeing), the injected
`Clock` for the cache and kittest for every mock state are phases 1 and 2.

## Rules this wave leans on

- **A1:** forbidden, cannot reach, unreachable, exporter missing and "none found" are distinct;
  non-finite or unreadable samples make the answer partial and say so. **A3:** closed enums, no
  `_ =>`. **A6:** provenance above. **A7:** series sorted by labels. **A8:** no floats; integer
  units, rounded up. **A10:** the model only names a query.
- **B2, B3, B6:** no panics in library code, `thiserror` errors, documented public items.
- **C2, C3, C5, C8:** kubecortex-app talks to `kubecortex-api` only; no new trait; units and statuses come
  from the engine; trait changes through `docs/interface-requests.md`.
- **D5:** response bodies are untrusted: capped at 4 MiB, parsed without panics. **D6:** detection
  only when a metrics screen opens; nothing installed, nothing downloaded.
- **E3, E7:** no test loosened; fictional names only.

## Open items

1. ~~Port-forward after `ProxyForbidden`~~: decided (decision 12).
2. **Fuzzing.** The repo has no `cargo-fuzz` setup; the parser gets a deterministic never-panics test
   and proptest in phase 0. A fuzz target is open.
3. ~~Workload targets~~: decided (decision 21). Owners are resolved through the API's owner
   references and matched in Prometheus by `kube_pod_owner`.
4. **Proxy error wording** (503 bodies) is `pending` until observed on a cluster where the control
   plane cannot reach the pod network.
5. **Exporter metric names** in the query table are `pending` (see Tests).
6. The kind e2e needs a pinned Prometheus image download: owner's yes first.
7. ~~7 d step~~: decided, 7 d -> 1 h (decision 15).
8. ~~`FilteredToolInvoker::call_tool` passthrough~~: done. A name off the allowlist (and every
   `NEVER_MODEL_FACING` name) is refused before dispatch with `LlmError::ToolNotAllowed { name }`,
   which the agent loop feeds back to the model as a failed result.
9. ~~`k8s.prometheusQuery` registered~~: done. The capability is deleted from kubecortex-kube and no
   longer registered, so neither kubecortex-capability-mcp nor the palette can expose it; a registry
   test pins that no capability's id, summary or input schema takes PromQL. `topology.rs` keeps
   its fixed instant queries as an internal Rust call (`prometheus::instant_query`). App metric
   providers (`extensions.queryProvider`) are not free PromQL: the template is the installed
   app's manifest, the caller only names a resource, and variables are escaped.
10. ~~`ControlPlaneCannotReach` without a review~~: done (decision 12).

## Phase 0 as built

- **Commits** (branch `wave16/prometheus-p0`): the plan; kubecortex-core types and the exact sample
  parser; the kubecortex-llm fence; kubecortex-kube's Prometheus client; kubecortex-api's query table, probe,
  conversion and `ClusterBackend` methods; the phase 1 mock decisions folded in.
- **kubecortex-core:** `metrics` (types above, `STEP_LADDER`, `PortForwardAccess`) and
  `quantity::parse_sample_scaled`.
- **kubecortex-kube `prometheus`:** `discover`, `instant_query`, `range_query` with `RangeRequest`;
  `classify_response` and `ProxyFailure`; `escape_label_value`, `quote_meta`. Values stay validated
  decimal text (`Decimal`); timestamps are read through `serde_json::Number::to_string`.
- **kubecortex-api `metrics`:** `promql(query, target, range)` (the only `PromQL` builder),
  `required_series`, `probe_promql`, `probe_verdict` / `ProbeVerdict`, `convert_range` /
  `MetricAnswer` (highest-peak cut, gaps, `scope()`), `present_names`, `classify_failure` /
  `FailureVerdict` (an API-server 401 is `ContextAuthExpired`, not a source state).
- **Fences:** `FilteredToolInvoker` refuses unlisted names at dispatch; `k8s.prometheusQuery` is
  gone from kubecortex-kube and the registry (catalog snapshot regenerated); tests pin both, and the
  assistant and MCP tool lists.
  `ClusterBackend::{prometheus_query_range, prometheus_probe}` default to `not wired yet`; the
  fixture inherits that.
- **Deviations from the design:**
  - kubecortex-kube keeps its own copies of the range limits (300 s to 7 d, step at least 15 s, at most
    250 points): the registry's are private and the registry depends on kube.
  - `Configured` carries the endpoint; `Detected` is never empty (`NoneFound`); `MetricPoint` is in
    Unix milliseconds (`at_millis`); `MetricRange` is an enum of the five ranges.
  - `MetricsSource::External` is not added (phase 4).
  - The 8-series cut moved from kubecortex-kube to kubecortex-api, because the highest peak needs exact
    values (decision 14); the kube parser test that cut by label order now asserts every series is
    kept.
  - Pod network queries are not container-filtered (counters belong to the pod sandbox) and use
    `max by (interface)` so copies are never added; `pending` a recording.


## Phase 1 as built

- **Commits** (branch `wave16/prometheus-p1`): kubecortex-kube buildinfo and the port-forward
  transport; kubecortex-core's source view, per-context setting and chart model; kubecortex-api's
  detection, source check, port-forward and fixture states; the app's pod Metrics tab, charts and
  Settings > Context; mock states the build reaches; kittests.
- **kubecortex-api:** `metrics_open` (detection or the check of a set Service, once, on the first
  metrics screen), `metrics_check`, `set_metrics_source`, `metrics_use_candidate`,
  `metrics_use_port_forward` (only when the status offers it), `metrics_use_proxy`,
  `pod_metrics_history`, `pod_usage_now`; `build_chart` turns a range answer into a `ChartModel`
  (runs, gaps with their reason, header, ticks, hidden series). The fixture scripts each source
  state (`PromScenario`, `with_gaps`, `with_debug_containers`).
- **kubecortex-app:** the pod detail's Metrics tab (`screens/pod_detail/metrics_tab.rs`), charts
  painted with egui (`screens/charts`: geometry is a pure function with unit tests; f32 is layout
  only), and Settings > Context (`screens/settings/context_pane.rs`) with one card per
  `MetricsSourceStatus`.
- **Deviations from the mock:**
  - 1 h at 15 s draws 241 points (both ends of the window are sample times); the mock says 240.
  - The "Not offered" list and the "matched by" text are not shown: detection does not return the
    Services it skipped or the rule that matched.
  - "Chosen at" for a port-forward and "Set by you at" are not shown: the setting stores no time.
    The reason a port-forward was chosen holds only within the session.
  - The port-forward's "runs only while a metrics screen is open" is not claimed.
  - Mock phrases with no backing field (kube-rbac-proxy, the port name KubeCortex AI tried, "0 of 1 pods
    are ready", "a SelfSubjectAccessReview agrees" on the plain 403) were dropped; the cards use
    the API server's message as reported.
  - "Choose a Service" with nothing found is disabled with its reason (a typed Service is later).
  - "In-cluster Service" is disabled unless a Service is already set; "Change" on a set Service
    goes back to Auto (the mock opened the candidate list). Both are now in the mock notes.
  - Notes and gap tags name the day on the 24 h and 7 d ranges ("no data before 12 Jan 08:00").
  - A failed save of the source is written to the Settings note, shown on the Context pane; when
    it came from the pod tab, the tab itself shows nothing.
- **Mock states added while building, approved by the owner on 2026-12-01:** couldn't look, can't
  reach without port-forward, Service not found and other failures (card: `couldntlook`,
  `netunreachnopf`, `nosvc`, `otherfail`; pod tab: the same four plus `lost`, a lost history
  request, and `charterr`, one chart not read). Ten states in all; shots in `design/mock-shots-w17/`.
- **Phase 2 mock (Wave 17, 2026-12-01, approved by the owner):** Metrics tabs on node, Deployment,
  StatefulSet, DaemonSet and PVC details, plus network and filesystem I/O charts on the pod tab. States,
  deep links and shots: `design/mock/NOTES.md` (Wave 17) and `design/mock-shots-w17/`.
- **Open:** the SelfSubjectAccessReview verb for `pods/portforward` is `pending` until observed;
  a 404 from metrics-server is ambiguous (not installed, or the pod has no sample yet) and both
  read as "no metrics server" for "Now" (interface-requests row).

## Phase 2 as built

Branch `wave17/prometheus-p2`. Each mock state (`design/mock/NOTES.md`, Wave 17) and the kittest
that reaches it over `FixtureBackend`. Tests live in `crates/kubecortex-app/src/screens/metrics/`
(`tests_node.rs`, `tests_workload.rs`, `tests_claim.rs`, `tests_pod.rs`, `tests_extra.rs` for the o-states
added while building, approved by the owner 2026-12-01); s01 is in `screens/settings/tests_context.rs`.

| State | Scenario | Test |
|---|---|---|
| n01 node values | `PromScenario::demo()` | `n01_node_values_now_and_history_with_a_hover_read_out` |
| n02 node pods chart | `demo()` | `n02_node_pod_count_chart_comes_from_kube_state_metrics_on_the_second_row` |
| n03 node loading | range queries held (`HoldRanges`) | `n03_node_loading_draws_nothing_until_prometheus_answers` |
| n04 node gaps | `with_object_gaps()` | `n04_node_gaps_are_named_and_never_joined` |
| n05 node partial | `with_short_retention()`, 7 d | `n05_node_at_seven_days_has_no_data_before_the_source_retention` |
| n06 node joined 2 d ago | `demo()`, ip-10-4-1-90, 7 d | `n06_node_that_joined_two_days_ago_has_no_data_before_it_joined_and_no_sample_now` |
| n07 node capped mountpoints | `with_many_mountpoints()`, 24 h | `n07_node_with_eleven_mountpoints_draws_the_eight_highest_and_names_the_rest` |
| n08 node exporter missing | `without_node_exporter()` | `n08_node_exporter_missing_makes_its_three_charts_unsupported_and_keeps_the_pod_count` |
| n09 no node label | `without_node_label()` | `n09_node_exporter_without_a_node_label_is_unsupported_never_inferred_from_instance` |
| n10 node cached | `demo()`, 6 h, away and back within a step | `n10_node_cached_result_says_its_age_and_the_step_it_is_kept_for` |
| n11 node source off | setting `Off` | `n11_node_source_off_links_to_settings_and_keeps_now` |
| n12 node proxy forbidden | proxy answers 403 | `n12_node_proxy_forbidden_offers_port_forward_and_the_rule` |
| n13 node range 7 d | `demo()`, 7 d | `n13_node_at_seven_days_steps_one_hour` |
| w01 Deployment values | `demo()`, checkout-api | `w01_deployment_values_total_is_its_own_query_and_pods_come_from_owner_references` |
| w02 Deployment loading | `HoldRanges` | `w02_deployment_loading_draws_nothing_and_keeps_now` |
| w03 Deployment gaps | `with_object_gaps()` | `w03_deployment_gaps_are_named_for_the_workload` |
| w04 Deployment partial | `with_short_retention()`, 7 d | `w04_deployment_at_seven_days_has_no_data_before_its_pods_first_sample` |
| w05 Deployment capped | `with_old_replica_set()`, 24 h | `w05_deployment_capped_draws_eight_pods_names_the_rest_and_keeps_the_total` |
| w06 kube-state-metrics missing | `without_kube_state_metrics()` | `w06_deployment_without_kube_state_metrics_is_unsupported_never_matched_by_name` |
| w07 Deployment cached | `demo()`, 6 h, away and back | `w07_deployment_cached_result_says_its_age` |
| w08 Deployment source off | setting `Off` | `w08_deployment_source_off` |
| w09 Deployment proxy forbidden | proxy answers 403 | `w09_deployment_proxy_forbidden` |
| w10 Deployment crashloop | `demo()`, payments-gateway | `w10_deployment_crashlooping_pods_count_restarts_and_start_inside_the_hour` |
| w11 StatefulSet pending pod | `demo()`, fraud-score | `w11_statefulset_pending_pod_has_no_series_and_no_total_now` |
| w12 DaemonSet pod on NotReady node | `demo()`, node-exporter | `w12_daemonset_pod_on_the_notready_node_has_no_sample_now_and_no_total_share` |
| v01 PVC values | `demo()`, data-fraud-score-0 | `v01_claim_values_requested_from_the_api_and_used_against_capacity` |
| v02 PVC loading | `HoldRanges` | `v02_claim_loading_draws_nothing_and_keeps_the_spec` |
| v03 PVC gaps | `with_object_gaps()` | `v03_claim_gaps_are_named_for_the_volume_claim` |
| v04 PVC partial | `with_short_retention()`, 7 d | `v04_claim_at_seven_days_has_no_data_before_the_source_retention` |
| v05 volume stats missing | `without_volume_stats()` | `v05_claim_without_volume_stats_is_unsupported_not_zero_use` |
| v06 PVC cached | `demo()`, 6 h, away and back | `v06_claim_cached_result_says_its_age` |
| v07 PVC source off | setting `Off` | `v07_claim_source_off_keeps_the_spec` |
| v08 PVC proxy forbidden | proxy answers 403 | `v08_claim_proxy_forbidden` |
| v09 PVC pending, no volume | `demo()`, data-fraud-score-1 | `v09_pending_claim_has_no_volume_yet_not_zero_use` |
| p01 pod network, filesystem | `demo()`, payments-gateway pod | `p01_pod_network_and_filesystem_show_each_line_latest_never_a_sum` |
| p02 pod filesystem Unsupported | `without_pod_fs()` | `p02_pod_filesystem_unsupported_keeps_the_other_charts` |
| p03 pod cached | `demo()`, 6 h, away and back | `p03_pod_cached_result_says_its_age_on_every_chart` |
| p04 pod gaps, network | `with_gaps()` | `p04_pod_gaps_run_through_the_network_and_filesystem_charts` |
| p05 pod partial, network | `demo()`, checkout pod, 7 d | `p05_pod_at_seven_days_network_and_filesystem_carry_the_same_no_data_before` |
| p06 pod capped, network | `with_debug_containers()` | `p06_pod_capped_containers_never_cap_network_and_filesystem` |
| p07 pod restarts Unsupported | `without_kube_state_metrics()` | `p07_pod_without_kube_state_metrics_makes_only_restarts_unsupported` |
| s01 exporters missing | Settings > Context | `s01_missing_exporters_say_which_phase_two_charts_they_turn_off` |
| o01 history request lost | `Rig::LoseRanges` (range task dies) | `o01_history_lost_names_it_and_draws_nothing` |
| o02 workload history not read | `Rig::RefuseObjects` | `o02_workload_history_not_read_when_the_api_refuses_its_owners` |
| o03 node now not read | `Rig::RefuseNodeMetrics` (metrics-server answers an error) | `o03_node_now_not_read_names_the_error_and_keeps_the_history` |
| o04 claim not read | `Rig::RefuseObjects` | `o04_claim_requested_not_read_when_the_api_refuses_the_claim` |
| o05 workload with no pods | `workloads` entry with no pods | `o05_workload_with_no_pods_now_says_so_not_zero` |
| o06 claim Lost | `claims` entry phase Lost | `o06_lost_claim_has_no_volume_not_zero_use` |
