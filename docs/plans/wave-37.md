# Wave 37: History, References, Problems by cause (survey features 1 to 4)

> Written against `7f20d32` (Wave 36 merged). Mock: `design/mock/NOTES.md` "Feature gaps" (rows 1 to 4,
> deep links `ghist`, `grefs`, `gprob`, `gpview`, `gseen`), block "Feature gaps" of `design/mock/index.html`.
> Wave 32 (`kubecortex_api::sre`, `docs/plans/wave-32.md`) is the engine this wave wires to the Problems
> screen. `IssueBook::apply_run`, the issue store, persistence and the MCP outbox stay Wave 34's wiring; this
> wave does not touch them.

## What the code is today (findings that shape the plan)

1. **Problems is the legacy list.** `Api::problems` runs `kubecortex_core::find_problems` over the four
   watches and the screen (`screens/problems/`) draws `Vec<Problem>` (9 kinds, severities Failing and Stuck).
   `kubecortex_api::sre::detect_all` already wraps that function for six of its 24 detectors, so the two share
   one implementation of "what is a crash loop". Nothing calls `detect_all` or `group_findings` outside tests.
2. **No collector.** `sre::Inputs` is filled by nobody. Of its inputs the app can fill pods, deployments, nodes,
   events and `server_version` today. IR-5 to IR-8 (references, deleting, load balancers, volumes, budgets,
   operator conditions) have no backend read, and `pod_controllers` (IR-3, owner grouping) is `not_wired`.
3. **Object panes build sections in the api.** `ClusterBackend::object_details` reads the object and builds
   `ObjectDetails` sections (`kube_backend/details`); the panes draw them (`screens/object_details`). A new
   section reaches every pane that shows details with no per-pane UI.
4. **Tabs.** Deployment, StatefulSet, DaemonSet, node and claim panes share `ObjectTab {Overview, Metrics}`
   (`screens/metrics/object_tab.rs`); pods have `DetailTab`. Kinds other than those have no tab bar.
5. **The cluster keeps no spec history.** Only three truthful sources exist for the History tab: events
   (about an hour, `involvedObject` field selector), the revisions the cluster itself keeps (a Deployment's
   ReplicaSets with `deployment.kubernetes.io/revision`; StatefulSet and DaemonSet revisions are
   `ControllerRevision`s), and `metadata.managedFields[].time` (the last write of each field manager, not a
   change log). The app records nothing about spec changes today.

## Calls made (each is an owner question at the end)

- **History shows only what the cluster returns.** No app-side recorder: a recorder needs a raw watch, a
  retention choice and a store (NOTES "History retention" is still open). So the mock's "Spec" and "Status"
  rows with diffs are **not built**. Rows are: Event, Revision (with the images that changed, read from the
  two revisions' pod templates, never values of env), and Written (a field manager's last write time). Three
  states are kept apart: *read and empty* ("Nothing returned"), *not readable* (403, "Events: no access"), and
  *not recorded* (the one line that says spec and status changes before now are not kept by the cluster and
  this app records none). "Nothing changed" is never drawn.
- **Problems grouping is Wave 32's `group_findings`, unchanged.** Its words are "on the same node", "pointing
  at the same missing object", "depending on the same failing object", "from the same owner". The mock's
  "same Helm release" and "same pod: the claim waits for it" grouping are not in `GroupKind`; they are not
  drawn and are listed as differences. Owner grouping uses `pod_controllers` (IR-3), wired in this wave.
- **Detectors in the mock that Wave 32 does not have:** "Aggregated API unavailable", "Helm hook failing",
  "Volume claim waiting". `DetectorKind::ALL` is pinned at 24 and persisted by name, so they are **not
  added and not drawn**. The mock's "24 checks ran" line becomes the truth: `Detection::ran()` of 24.
- **Counts agree.** One function in the api (`ProblemsView::count`) gives the badge, the header line and both
  views, so they cannot differ.
- **Additive screen.** The existing Problems table, its columns and its tests stay as they are
  (`Kind`, `Evidence`, AI CLI). The new rows (the nine detectors that have no `Problem` form) join the same
  table; "By cause" regroups the same rows. A legacy problem whose finding is still waiting out its hold
  time is a row of its own, so every row appears once in both views.
- **New since last look** is kept in memory per context until the app quits: the first look at a context
  marks nothing new (the mock's `first` state), Mark as seen stores the time. Persisting across restarts needs
  a settings field; owner question.
- **IngressClass** is in the mock's Ingress references but `ReferenceKind` (Wave 32, shared shape) has none,
  and StorageClass and Role references need more lists. This wave checks ConfigMap, Secret, ServiceAccount
  and Service. An `optional: true` reference (`configMapKeyRef.optional`, `envFrom ... optional`) that is
  missing is shown as "Missing, optional" in the pane and is **not** a `ReferenceCheck` row (not broken).

## Slices (commit and push each; the cut line is after slice 4)

| # | Slice | Result |
|---|---|---|
| 0 | This plan | pushed |
| 1 | **IR-5 and References** (feature 2) | the extractor and checker in `kubecortex-api`; backend `references`; pane section "References" on Deployment, StatefulSet, DaemonSet, pod, Ingress |
| 2 | **Collector and Problems view** (features 3 and 4, headless) | `Api::problems_view`, `ProblemsView`, wired IR-3, `Detection` and `group_findings` over live inputs, `What changed before` through `changes.rs` |
| 3 | **IR-6, IR-7, IR-8** | `deleting`, `load_balancers`, `volumes`, `budgets`, `operator_conditions` reads with fake-API tests |
| 4 | **Problems screen** | By cause and One row each, New and Mark as seen, the "N checks could not run" line, detector names; badge from `ProblemsView::count` |
| 5 | **History tab** (feature 1) | `ChangeHistory` read, `History` tab on the panes of the mock, link from What changed before |
| 6 | **Renders** | `examples/w37_survey.rs` and `mock_*.png` pairs; fixes |

Cut line: if the session ends before slice 6, slices 1 to 4 are a coherent PR and History is reported as
not built; slices 5 and 6 never ship half-drawn.

## Interface requests

Closed by this wave (status updated in `docs/interface-requests.md`): **IR-5** (ConfigMap, Secret,
ServiceAccount, Service references; StorageClass and Role stay open), **IR-3** (`pod_controllers`),
**IR-6**, **IR-7**, **IR-8**. Still open: IR-1 (certificates, workload config), IR-2, the sighting log, and
the baselines. Those detectors say `Unsupported` on the coverage line.
`ClusterBackend` gains `references`, `deleting`, `load_balancers`, `volumes`, `budgets`,
`operator_conditions`, `events_for` and `revisions_of`, all with the default `not_wired`
(`Unsupported`), so other backends compile unchanged (rule C8: filed here and in the table).

## Tests and provenance

- **derived K1** (Kubernetes API reference, read 2026-12-09): which pod-spec fields name a ConfigMap, Secret,
  ServiceAccount: `https://kubernetes.io/docs/reference/kubernetes-api/workload-resources/pod-v1/`
  (`spec.serviceAccountName`, `volumes[].configMap|secret|projected.sources`, `containers[].envFrom`,
  `env[].valueFrom.configMapKeyRef|secretKeyRef`, `imagePullSecrets`) and Ingress
  (`spec.rules[].http.paths[].backend.service.name`, `spec.defaultBackend`, `spec.tls[].secretName`):
  `https://kubernetes.io/docs/reference/kubernetes-api/service-resources/ingress-v1/`.
- **derived K2**: HTTP 404 is "does not exist", 403 is "not allowed" (never "missing"):
  `https://kubernetes.io/docs/reference/using-api/api-concepts/` and the API conventions on `Status`.
  Secrets are read with `Accept: application/json;as=PartialObjectMetadata;g=meta.k8s.io;v=v1` so no data is
  returned; asserted through `Seen.accept` in the fake API server.
- **derived K3**: Deployment revision is the ReplicaSet annotation `deployment.kubernetes.io/revision`
  (`https://kubernetes.io/docs/concepts/workloads/controllers/deployment/`, "Rolling back"). A rollback
  re-uses the old ReplicaSet with a new revision number, so a ReplicaSet's `creationTimestamp` is **not** the
  time of its revision; the Revision row therefore carries no time of its own except for the newest
  revision's ReplicaSet, and says so (derived: a rollback test with a 2-hour-old ReplicaSet).
- **derived K4**: `managedFields[].time` is the last time that manager wrote
  (`https://kubernetes.io/docs/reference/using-api/server-side-apply/`, "Field management").
- **derived P** (product choice): thresholds are Wave 32's defaults, arithmetic written in each test.
- **derived M** (mock NOTES): row words (Found, Missing, Unknown, Failing, Stuck, At risk), group titles.
- Anything not found in those pages (event reasons, PDB condition wording) is `pending` in its test.
- Fixture rows supply **inputs**; no test copies a finding the engine produced.

## UI waves: render and compare (rule F6)

`crates/kubecortex-app/examples/w37_survey.rs` renders to `/tmp/claude-1000/s/868911555718/scratchpad/w37/`;
the mock states are shot with `google-chrome --headless=new ... --screenshot=mock_<state>.png` from the NOTES
deep links. The pairs and the differences are recorded in "As built" below.

## As built

Built (PR "Wave 37: History, References, Problems by cause"):

- **References (feature 2).** `kube_backend::references`: extraction from specs, checks by name (Secrets by
  `get_metadata`, never data), the pane section and the cluster read (IR-5). Pane section on pods, Deployments,
  StatefulSets, DaemonSets and Ingresses. Open only when something is missing.
- **Reads (IR-3, IR-5, IR-6, IR-7, IR-8).** `kube_backend::problem_reads` against the scripted fake API server;
  fixture inputs in `fixture_backend::problems`.
- **Problems by cause (features 3 and 4).** `kubecortex_api::sre::view` (one count, Wave 32 detectors and
  `group_findings`), `Api::problem_reads` / `Api::problems_view`, the screen's By cause / One row each, the
  one compact "checks could not run" line, the badge from `ProblemsView::count`.
- **History (feature 1), as a recorder and a tab.** `kubecortex_api::changes_log::ChangeRecorder` (per-context,
  in memory, 100 rows per object and 5000 objects, Secrets never recorded, credential-named values hidden, manager
  from `managedFields`), fed every 15 s by `ClusterBackend::object_snapshots` (full objects of Deployments,
  StatefulSets, DaemonSets, Services, Ingresses, ConfigMaps, claims and Pods, plus Warning events). The History
  tab (`screens/history_tab.rs`) is on those kinds' panes: kind chips, Diff, By column with its note, All /
  Warnings / Spec and status, the Started row, "Nothing changed", and the events-refused line. The earlier
  cluster-kept section was removed. Spec changes feed `ProblemReads`' `changes` ("What changed before").
- **Problems by cause as the mock draws it.** Heading bar per cause with "What changed before" links, Object with
  namespace and check subtitle, summary line with last-looked time (`[problems_seen]` in settings.toml), New chips,
  Mark as seen, toggle top-right. Aggregated API unavailable: `ClusterBackend::api_services`, `ApiServiceState`,
  `DetectorKind::AggregatedApiUnavailable`.

Not built, and why:

- "Open issue" row buttons: this build has no issue page, so no dead button.
- Helm revisions and GitOps syncs as change sources: only recorded spec changes feed "What changed before".
- Normal events, Helm revision rows and the "Started failing at ..." summary and 15-minute tint in History.
- Hooks links and the Helm hook rows of the mock; admission-refusal input for the partial state.
- A "What changed before" link opens the list screen of the object's kind, not its History tab.

Renders: `crates/kubecortex-app/examples/w37_survey.rs` (see the PR for the pair list).
