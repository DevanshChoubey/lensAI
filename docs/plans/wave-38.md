# Wave 38: Path tab and Traffic (survey features 5 and 6)

> Written against `c17973d` (Waves 31 to 33, 35, 36, 37 merged). Contract: `design/mock/index.html` block
> "5. Path" and "6. Traffic" and `design/mock/NOTES.md` "Feature gaps" rows 5 and 6. Mock states: `gpath`
> (degraded, nopods, unsup), `gpsrc` (checkout, ingress, route), `gprobe` (not run, ran, proxy403), `gvia`
> (pc, proxy); `gred` (values, partial, nomesh, noprom). Deep links `f5-path-*`, `f6-traffic-*`.
> This wave does not touch the SRE agent screens or Settings > SRE agent (Wave 34).

## What the code is today

1. Service and Ingress panes are `screens/kinds` panes with `ObjectTab {Overview, Metrics, History}`
   (`has_history`). A Path tab is one more `ObjectTab` on those two kinds. Deployments, StatefulSets and
   DaemonSets draw the Metrics tab through `ObjectMetricsTab::show`; Traffic is a section of that body.
2. Metrics queries are the closed `MetricQuery` enum (core) with the one `PromQL` table in
   `kubecortex_api::metrics::queries`; they are range queries drawn as charts, with units in integers.
   `ClusterBackend::prometheus_query_range` and `prometheus_probe` go through `Reach` (in-cluster proxy,
   port-forward or Wave 36's External URL, Offline checked in `external::client`). Instant queries exist
   only inside the probe.
3. Reads for Gateway routes exist (`ClusterBackend::service_routes`, `gateway_kinds`). Nothing reads
   EndpointSlices, NetworkPolicies or Ingress status for a path.
4. The workload's pods are resolved through owner references (`ClusterBackend::workload_pods`, owner
   decision 21) and every workload query joins `kube_pod_owner`; Traffic does the same.

## Calls made (each is an owner question at the end)

- **Traffic uses the closed `MetricQuery` list.** Five variants are added (`TrafficRequests`, `TrafficErrors`,
  `LatencyP50`, `LatencyP95`, `CpuThrottled`), all workload-only (a pod target is refused by name), with units
  `MilliPerSecond`, `PartsPerMillion`, `Milliseconds` and shown forms `PerSecond`, `Percent`, `Latency`. The
  PromQL stays in the one table in `metrics::queries`; no free-form query. They are asked as range queries
  and the newest sample is the figure, so the existing source, cache, probe-refusal and External URL path are
  reused and no new backend method is needed. The traffic series are **not** in `TAB_QUERIES`: the section runs
  its own probe, so a cluster without a mesh is not reported as missing an exporter. Request series are
  Istio's standard metrics (`istio_requests_total`, `istio_request_duration_milliseconds_bucket`, reported by
  the destination proxy); the mock's "mesh" names are placeholders. Other meshes are `Unsupported` with the
  reason "Istio proxy not scraped: istio_requests_total has no series", never guessed.
- **Request series are attributed by pod label and `kube_pod_owner`**, like the other workload queries. A
  scrape that leaves out the `pod` label gives no series for the workload and the tile says so.
- **The source of a Service path is named, never guessed.** The policy hop is a prediction from NetworkPolicy
  rules for a named source. Sources offered: each Ingress and each Gateway API route that targets the
  Service (their pods are known only when their address is a LoadBalancer Service's address, else the policy
  hop is "Unknown: which pods carry this traffic is not known"), and each pod group a policy allows by pod
  selector ("From pods app=checkout-api in checkout, named by a policy"). With no source chosen the hop
  lists what selects the pods and what is allowed, and is Unknown for the verdict unless nothing selects
  the pods (then it Passes).
- **Policy kinds we do not read are Unknown, not Passes.** If the cluster serves a policy kind other than
  `networking.k8s.io` NetworkPolicy (a closed list of seven kinds: `cilium.io` (two), `crd.projectcalico.org` (two),
  `policy.networking.k8s.io` (two) and `security.istio.io` AuthorizationPolicy), the policy hop is `Unsupported`
  naming the kind and group and what the NetworkPolicies alone would do. The mock's "4 policies also select
  these pods" needs reading those kinds; we say "may select" and do not count them.
- **Live checks.** DNS and TCP use the standard library through tokio (`lookup_host`, `TcpStream`); TLS and
  HTTP are one `reqwest` GET (reqwest and rustls are in the workspace) so the TLS row is "Passed" when the
  request completed, "Failed" with the error when the handshake failed after TCP connected, and "Unknown"
  when the request failed in a way that does not say which (timeout). **Certificate subject, issuer and
  expiry are not shown**: reading them needs a TLS client and an X.509 parser as direct dependencies,
  which this wave does not add (owner question). From this computer only for Ingress hosts, blocked by the
  Offline switch (`OfflineGate`) before any socket is opened. Through the proxy: `GET
  /api/v1/namespaces/{ns}/services/{name}:{port}/proxy/` with the user's own credentials; no pod is created.
  A 403 shows the server's `message` in one compact line with the side pane for details. Checks run only on
  the button; nothing runs on opening the tab.
- **The proxy path asked is `/`, not `/healthz`.** The app cannot know the service's health path; the mock's
  `/healthz` is an example. The row says "GET / answered 200 OK" and what the status means is not judged
  beyond 2xx-3xx passes, 4xx-5xx fails with the code.
- **Throttling is a share of CFS periods** (`container_cpu_cfs_throttled_periods_total` over
  `container_cpu_cfs_periods_total`), cAdvisor, which the existing probe already checks.

## Screens

### Path tab (Service and Ingress panes)

Header chips (Service only): "Start from" buttons, one per source. Verdict line: first Broken hop is named
("Broken at hop N: ..."), else an Unknown hop ("Not known whether traffic gets through"), else a Degraded
hop, else "Reaches ready pods". Hop list: number, name, one line, state chip (Passes, Degraded, Broken,
Not checked, Unknown). Hops after the first Broken one say "Not checked: an earlier hop is broken."
Footer: "Worked out from the objects, read at HH:MM:SS. No traffic was sent." Then **Live checks**: intro line,
buttons ("Run from this computer" on Ingress only, "Run through the API server proxy"), result table
(Check, Result, Detail, Took) with "Ran from this computer / through the API server proxy at HH:MM:SS" and the
scope line. A refused proxy is one line ("Can't run through the proxy: no permission.") plus the server's
reason; the full text opens in the side pane (one line, no banner). Offline: one line "Offline is on: nothing
is sent from this computer." The read of the objects failing partially is one compact line, hops that
needed the unread kind say Unknown with the reason.

Hops (derived K1 to K5):

| Start | Hops |
|---|---|
| Ingress | Rule (host and path to Service and port), Address (status.loadBalancer), Service, Ready pods, Network policy |
| Gateway route | Gateway (listener, Programmed), Route (Accepted, ResolvedRefs, rule), Service, Ready pods, Network policy |
| Service | Service, Ready pods, Network policy (with a source line when one is chosen) |

Service hop: exists in the namespace; the port asked exists; its `targetPort` (a name is resolved against the
named container ports of the selected pods, a number is used as is) is written in the line. A Service with no
selector says so (its endpoints are hand-made): Ready pods then come from the EndpointSlices as read.
`ExternalName` Services say Unsupported ("an ExternalName Service has no pods").
Ready pods: from EndpointSlices labelled `kubernetes.io/service-name` (`endpoints[].conditions.ready`; a
missing `ready` is true per the API); 0 ready is Broken, some not ready is Degraded naming the ready ones.

### Traffic section (workload Metrics tab, between "Now" and "History")

Tiles: Requests (per second), Errors (5xx share of requests), Latency p50, Latency p95, CPU throttled.
Per-pod table (Pod, Requests, Errors, p95, Throttled); a pod with no series is "No series: <why>". Odd pod
out: marked with a badge and one line. Source line: "From Prometheus ns/svc, via ..., last 5 minutes, read
HH:MM:SS. Requests from `istio_requests_total` and `istio_request_duration_milliseconds_bucket`; throttling
from `container_cpu_cfs_throttled_periods_total`. Errors count 5xx answers only."
States: values; partial (a pod has no series: "Partial: 1 of 3 pods has no request series (suffix). The
workload figures leave it out." The workload tile figures are still the workload's own query, which includes
only series that exist); nomesh (the three request tiles are Unsupported with the reason, "This is not
zero", throttling shown); noprom ("Not set: no Prometheus is set for CONTEXT ... Metrics source settings",
one line). A source that is set but cannot be asked is one line with its state words, not the same as Not
set. Pods table hidden when the request series are Unsupported.

## Backend and Api calls

`kubecortex-core`: `path.rs` (`PathHop`, `HopState`, `PathVerdict`, `PathReport`, `PathCall`, `PathSource`,
`LiveVia`, `LiveCheck`, `LiveRow`, `LiveReport`); `traffic.rs` (`TileState`, `TrafficTile`, `TrafficPod`,
`TrafficReport`, `OddPod`, `odd_pod_out`).

`kubecortex-api`:
- `path` module: pure `work_out(inputs) -> PathReport`; `PathInputs` is plain data (service facts, slices,
  selected pods' named ports, policies, other policy kinds, ingress or route facts).
- `ClusterBackend::path_inputs(object, source)` (default `Unsupported`, rule C8, filed in
  `docs/interface-requests.md` as IR-9) reads the objects: Service, EndpointSlices, pods by selector,
  NetworkPolicies of the namespace, served policy groups, the Ingress (and IngressClass name), the
  LoadBalancer Services for an address. `ClusterBackend::service_proxy(...)` (IR-10): one GET of `/` through the API server's `services/proxy`;
  the checks from this computer are the `LiveProbe` seam in `kubecortex-api` (`NetProbe`). `Api::path(object, source) -> Ticket<PathReport>`,
  `Api::live_check(object, via) -> Ticket<LiveCheckReport>`.
- `metrics::queries::traffic_query` (the PromQL); `Api::workload_traffic(workload) ->
  Option<Ticket<QueryResult<TrafficReport>>>` (own probe, five totals and four per-pod asks);
  `kubecortex_core::odd_pod_out` (pure).
- `FixtureBackend`: scripted path inputs per Service/Ingress and a `traffic` map on `PromScenario`; live
  checks are fake (a table of scripted outcomes keyed by host/service). No socket is opened by any test or
  example.

## PromQL per tile (window W = 300 s; `OWN` = `max by (namespace, pod) (kube_pod_owner{owners})`; `J` =
`* on (namespace, pod) group_left () OWN`; ns and owners escaped by `escape_label_value`)

| Tile | Total | By pod |
|---|---|---|
| RequestRate | `sum(rate(istio_requests_total{reporter="destination",namespace="NS"}[Ws]) J)` | `sum by (pod) (...)` |
| ErrorShare | `sum(rate(istio_requests_total{reporter="destination",namespace="NS",response_code=~"5.."}[Ws]) J) / sum(rate(istio_requests_total{reporter="destination",namespace="NS"}[Ws]) J)` | the same with `sum by (pod)` on both sides |
| LatencyP50 / P95 | `histogram_quantile(Q, sum by (le) (rate(istio_request_duration_milliseconds_bucket{reporter="destination",namespace="NS"}[Ws]) J))` | `sum by (pod, le)` |
| CpuThrottled | `sum(rate(container_cpu_cfs_throttled_periods_total{namespace="NS",container!="",container!="POD"}[Ws]) J) / sum(rate(container_cpu_cfs_periods_total{...same}[Ws]) J)` | `sum by (pod)` both sides |

Values are read by `parse_sample_scaled`: rates as thousandths per second, shares as parts per million,
latency as milliseconds, all rounded up as Wave 16 does. Ratios divide by `(all > 0)` so a pod with no requests
has no series, not a NaN; the 5xx numerator is `(bad or 0 * all)` so no 5xx series reads as 0. The error-share
query is therefore `(BAD or 0 * ALL) / (ALL > 0)`.

## Odd pod out (derived P, product choice; the arithmetic is written in each test)

Among pods that have a series for the figure, with at least 3 such pods, pod X is far on a figure when the
others' median M (integers; the median of an even count is the lower middle) and X's value V satisfy:
- p95: `V >= 4 * M` and `V - M >= 100 ms`;
- error share: `V - M >= 50 000 ppm` (5 percentage points);
- throttled share: `V - M >= 200 000 ppm` (20 percentage points).
X is the odd pod out when it is far on at least one figure and no other pod is far on any figure. With two
or more far pods none is marked (a spread, not an odd one); fewer than 3 pods with series marks none. The line
under the tiles names the figures: "p95 is N times the other pods', and P% of its CPU periods are throttled".

## Tests and provenance

- **derived K1** Kubernetes API reference, Service/EndpointSlice/Ingress/NetworkPolicy (read 2026-12-10):
  `https://kubernetes.io/docs/reference/kubernetes-api/service-resources/service-v1/`,
  `.../endpoint-slice-v1/`, `.../ingress-v1/`, `.../policy-resources/network-policy-v1/`. Port and
  `targetPort` rules, named ports, EndpointSlice `conditions.ready` (nil means ready), Ingress `status.loadBalancer`.
- **derived K2** NetworkPolicy semantics (`https://kubernetes.io/docs/concepts/services-networking/network-policies/`):
  a pod is isolated for ingress when some policy with `Ingress` in `policyTypes` selects it; then only
  traffic matching a rule of some policy is allowed (policies add); a policy with no `ingress` rules and
  `Ingress` type denies all; an empty `podSelector` selects all pods of the namespace; a peer with only a
  `podSelector` means the policy's own namespace; a peer `namespaceSelector` alone means every pod of the
  matching namespaces; an `ipBlock` peer is not evaluated for pod sources (Unknown). Enforcement is by the network plugin.
- **derived K3** HTTP 403 from the API server on `services/proxy` is "not allowed" (API concepts, Status).
- **derived K4** Gateway API `HTTPRoute` status conditions `Accepted` and `ResolvedRefs`, Gateway `Programmed`
  (`https://gateway-api.sigs.k8s.io/reference/spec/`).
- **derived I** Istio standard metrics `istio_requests_total` (labels `reporter`, `response_code`) and
  `istio_request_duration_milliseconds` (`https://istio.io/latest/docs/reference/config/metrics/`). Whether a
  given scrape keeps the `pod` label is `pending` (no recorded exporter output): the PromQL strings are
  asserted for shape only and carry `pending` in their test names; no value is claimed observed.
- **derived P** product thresholds above; **derived M** mock words (hop names, chips, lines).
- Fixture inputs are inputs only; no test copies a report the engine built. Live-check rows in tests are
  scripted outcomes for a fake, never the network.
- Kinds of test: unit (hop engine per hop and first-broken rule, policy prediction, odd pod out, PromQL
  shapes and refusals, number formats), api tickets over the fixture, UI tests with `egui_kittest` that
  `wait_until` the exact text (verdict line, button, result rows), a test that opening the tab sends nothing
  (the fake counts live checks).

## Slices

| # | Slice |
|---|---|
| 0 | This plan |
| 1 | Core types, hop engine and policy prediction (headless, pure) |
| 2 | Traffic: `MetricQuery` variants, PromQL, odd pod out, number formats (headless, pure) |
| 3 | Backend: reads, service proxy, live probe, fixture backend, Api tickets |
| 4 | Screens: Path tab, Traffic section |
| 5 | Renders: `examples/w38_path.rs`, `mock_*.png` pairs, fixes |

## UI waves: render and compare (rule F6)

`crates/kubecortex-app/examples/w38_path.rs` renders to `/tmp/claude-1000/s/868911555718/scratchpad/w38/`
over `FixtureBackend`; mock states are shot with headless Chrome from the NOTES deep links as `mock_*.png`.
Pairs and remaining differences are recorded under "As built" when the wave ends.

## As built (2026-12-10)

Built: the Path tab (`screens/path_tab.rs`, `ObjectTab::Path` for Services and Ingresses), the hop engine and
NetworkPolicy prediction (`kubecortex-api/src/path/`), the reads (`kube_backend/path_reads.rs`, `path_parse.rs`),
the service-proxy GET (`kubecortex-kube/src/service_proxy.rs`), the live probe seam (`live.rs`: `NetProbe` from
this computer with DNS, TCP, a reqwest HTTPS GET; `ScriptedProbe` for tests), `Api::path`, `Api::live_check`,
the Traffic section (`screens/metrics/traffic.rs`), `Api::workload_traffic`, five `MetricQuery` variants, the
pure `odd_pod_out`, demo fixtures (`path::fixtures`, `PromScenario::{with_traffic, without_mesh,
without_pod_traffic}`), and `examples/w38_path.rs`. `Services` gained `live_probe` (tests and renders put a
scripted probe there). Opening a tab reads objects only; the live checks run on a button press.

Cut line: nothing from the mock is cut except the items under "Differences from the mock" below.

### Renders compared (rule F6)

`/tmp/claude-1000/s/868911555718/scratchpad/w38/`, `<state>.png` (app) beside `mock_<state>.png` (mock, 1600x1000
headless Chrome from `#screen=...&gpath=...` links): gpath-degraded, gpath-nopods, gpath-unsup, gpsrc-checkout,
gpsrc-ingress, gpsrc-route, gprobe-notrun, gprobe-ran, gprobe-proxy403, gvia-pc, gvia-proxy, gred-values,
gred-partial, gred-nomesh, gred-noprom.

### Differences from the mock

- The mock draws "Service" Broken after a Broken "Address" (dashboards); the engine marks hops after the first
  Broken one Not checked, as the brief says.
- Certificate subject, issuer and expiry are not shown in the TLS row (needs a direct TLS client and X.509
  parser dependency, not added).
- The proxy GET is `/`, not `/healthz`; the 403 detail is one inline line, not a side pane link.
- "N policies of kind X also select these pods" is "may select", uncounted. Ingress-controller and Gateway
  pods are not resolved, so a path from an Ingress or route has an Unknown "From" sender where the mock
  draws a concrete pod group.
- The mock draws the source choice as a segmented control; the app draws wrapped buttons with the labels the
  policies and routes give ("From pods app=checkout-api in checkout"). Hop numbers are tinted circles but the
  mock's connecting line between hops is not drawn.
- Wording the fixtures cannot know is plain ("1 of 3 endpoints ready: payments-gateway-1", no "crash-looping",
  no ClusterIP, no "3 ready"). The mock's hop text is data of its own.
- Traffic tiles carry no tone colour (the mock paints 640 ms and 31% warn or bad): the wave defines no
  threshold for a tile, and the app does not invent one. The odd pod out has a rule.
- The odd line states figures against the other pods' median ("p95 is 1.9 s against 118 ms on the other
  pods") rather than "16 times", which would be a rounded claim. No "(limit 1 CPU)": limits are not read.
- With no request series (`nomesh`) the table and odd line are not drawn, as in the mock, though per-pod
  throttling exists.
- The source line does not name the transport ("via the API server proxy") and does not set metric names in
  monospace.

### Review changes (2026-12-10)

- The Services list's Endpoints column and the Path tab's "Ready pods" hop now read the same endpoints.
  The demo list had a typed "0 of 2" while the scripted path said "1 of 3" and the demo pods say 1 of 3;
  the fixture list now takes the count from the scripted path facts when there are some, the typed
  demo values follow the demo pods, and `the_services_list_and_the_ready_pods_hop_count_the_same_endpoints`
  checks both in each state. The real list and the hop already shared one rule (ready unless
  `ready` is false, every entry one endpoint).
- The source choice is one segmented row with short labels ("From checkout-api pods", "From Ingress
  shop", "From HTTPRoute web"); the namespace is added only where two groups would read the same.
- Hop numbers are joined by the thin connector line; the odd pod's table row is tinted, its name bold,
  and the odd line starts with the warning icon.
- Provenance moved from `pending` to `observed` (read 2026-12-10) for the Istio metric and label names,
  the cAdvisor throttling counters, `NetworkPolicy` (`networking.k8s.io/v1`), `AdminNetworkPolicy`,
  `BaselineAdminNetworkPolicy`, `AuthorizationPolicy` (`security.istio.io/v1`) and the Cilium kind
  names. The PromQL derivations are written in `tests_queries.rs`. Still `pending`: the `_bucket`
  series and `le` label, the `cilium.io` group string, Calico's `crd.projectcalico.org` group, every
  plural resource name. Found while checking: the Network Policy API project now lists
  `ClusterNetworkPolicy` as the successor of the two admin kinds; it is not in the closed list yet.

### Owner questions kept open

- The proxy GET stays `/`: the app does not assume a Service has `/healthz`. Any status the Service
  answers is a result; the page says which path was called.
- Traffic tiles stay untoned: the wave defines no threshold, and the app does not invent one. The only
  highlighted thing is the odd pod, whose rule is derived and tested.

### Differences left after the review (all 15 pairs checked)

- gpsrc-route: the mock's route passes and the policy hop is Broken; the app's demo route `web` has a
  Gateway whose Programmed is False, so the path is Broken at hop 1 and the rest are Not checked, and no
  proxy button is offered because the route names a port the Service does not have. The sender behind a
  Gateway is not resolved, so the policy hop cannot be Broken there.
- gred-partial: the mock says why a pod has no series ("its proxy is not scraped"); the app says "No series"
  because the source does not tell the cause. Tile p95 has no warm tone (no threshold).
- All pairs: the mock's window chrome, tab strip and the Type column differ (not part of this wave).
