# Wave 13: more built-in kinds and workspace

Disjoint from Waves 10 to 12 (different modules), so it can run alongside them. Capability list from
`docs/research/desktop-k8s-release-features-2023-2026.md`; design only from the mock.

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
- **Offline switch**: one setting that blocks every outbound call the app itself makes (assistant
  provider, update checks); cluster API servers are unaffected; the assistant panel and twin say "Offline
  switch is on".

## Tasks

| Task | Crate | What |
|---|---|---|
| 13a network and admission kinds | lens-api, lens-core | Gateway API, admission. |
| 13b DRA and applications | lens-api, lens-core | DRA kinds, app grouping. |
| 13c aggregated logs | lens-api | Merge, labels, cap. |
| 13d workspace | lens-app, lens-api | Saved searches, columns, pinned contexts, split view, deep links. |
| 13e access and editor | lens-api | SA kubeconfig, API version switch. |
| 13f metrics | lens-api | Prometheus discovery, fixed queries, charts' data. |
| 13g offline switch | lens-api, lens-app | The setting and its states. |
| 13h screens | lens-app | All of the above after M13. |
| 13i live tests | e2e | Gateway API CRDs hand-written; webhooks and VAP real on kind 1.30; DRA absent state; aggregated logs from a 3-replica Deployment; SA kubeconfig used to list pods. |

## Mock first (M13)

One state per bullet above, plus each absent or unsupported state.

## Downloads

None. A kind node image at 1.34 (to test DRA present) would be a download and waits for the owner's yes.
