# Wave 10: custom resources foundation and delivery (Argo CD, Flux, Argo Rollouts)

Source of the capability list: `docs/research/desktop-k8s-release-features-2023-2026.md` (public release
notes of a commercial desktop Kubernetes app, read 2026-11-30). It informs **what** to build. Nothing in it
(names, layout, wording, screenshots) is design input. The mock is the contract (F5), and every screen
below is drawn there first. Product names in this plan are the upstream open-source projects' own names
(Argo CD, Flux, Argo Rollouts), which are API group facts, not borrowed design.

Done when:

- **Operator presence is honest.** For every operator family the app knows, lens-api answers one closed
  `OperatorPresence`: `Installed { served_versions }`, `NotInstalled` (no CRD), `NotReadable { reason }`
  (CRD present, list forbidden) or `UnsupportedVersion { served, known }` (CRD present, no version this app
  parses). A screen for an absent operator says so with the CRD it looked for, never an empty list (A1).
- **Custom kinds are watched, not polled**, for the kinds this wave registers: one generic
  `Api<DynamicObject>` watcher in `srelens_backend`, reached through `srelens_kube::kube` (no new
  dependency; checked 2026-11-30: kube 4.2.1 with `runtime` is in the lock through srelens-kube 0.18.0).
- **Status fields are closed enums.** Argo CD health (`Healthy`, `Progressing`, `Degraded`, `Suspended`,
  `Missing`, `Unknown`), Argo CD sync (`Synced`, `OutOfSync`, `Unknown`), Flux `Ready` condition
  (True / False with reason / Unknown / absent), Rollout phase (`Healthy`, `Progressing`, `Paused`,
  `Degraded`). A string the app does not know is `Unsupported { reason: "unknown <field> '<value>'" }`,
  never mapped to the nearest value (A3).
- **Every action is a gated patch bound to resourceVersion** (A4/A5), with a dry run (`dryRun=All`) shown
  in the confirmation, through one new generic `gated_merge_patch(gvk, ns, name, rv, patch)` in lens-api.
  Actions that only request work from a controller (refresh, reconcile) say in the confirmation that the
  effect depends on the controller and is not verified by the app.
- **"Managed by" is shown everywhere a workload is shown**: Argo CD tracking
  (`argocd.argoproj.io/tracking-id` annotation, else the `app.kubernetes.io/instance` label only when the
  Application's tracking method says label), Flux (`kustomize.toolkit.fluxcd.io/name`,
  `helm.toolkit.fluxcd.io/name` labels), Helm (existing). Edits, scaling and deletes of a managed object
  warn that the delivery tool will revert them (this marker is reused by Waves 11 and 13).
- **No secret value** from Argo CD repository or cluster Secrets (`argocd.argoproj.io/secret-type`) is
  read past its metadata (D7). Repositories and clusters show name, URL and type only, from labels and
  non-secret keys; anything else is `Unsupported { "secret field" }`.

## Step 0 (serial, before fan-out)

Engine, no UI: `lens_core::operators` (presence, closed status enums, `ManagedBy`), the generic watcher,
`gated_merge_patch`, fixture backend states for every mock state, `SrelensBackend` stubs answering
`Unsupported { "not wired yet" }`. lens-app: a "Delivery" sidebar group and empty screens with the
not-installed state only, so the task agents do not all edit the nav file.

## Tasks (after step 0; disjoint modules)

| Task | Owner crate | What |
|---|---|---|
| 10a Argo CD engine | lens-api | Applications, ApplicationSets, AppProjects (`argoproj.io/v1alpha1`); repositories and clusters from labelled Secrets (metadata only); attention list (engine rule: not Healthy or not Synced for more than one watch interval); resources of an Application from `status.resources`; Refresh (annotation `argocd.argoproj.io/refresh: normal`) and Sync (patch `operation.sync`), single and bulk, each gated; "open web UI" only from a URL the user typed in Settings. |
| 10b Flux engine | lens-api | Sources (GitRepository, OCIRepository, HelmRepository, HelmChart, Bucket), Kustomization, HelmRelease, image automation, notification Alert/Provider/Receiver; Ready condition and last applied revision; live feed from Events of `involvedObject.apiVersion` in `*.toolkit.fluxcd.io`; reconcile (annotation `reconcile.fluxcd.io/requestedAt`), suspend and resume (`spec.suspend`), each gated. |
| 10c Rollouts engine | lens-api | Rollout and AnalysisRun (`argoproj.io/v1alpha1`); step progress from `status.currentStepIndex` against `spec.strategy.*.steps`; pause (`spec.paused`), promote and retry/abort through the status subresource fields the upstream CLI patches (exact fields derived from the upstream docs with read date in the test), each gated. |
| 10d screens | lens-app | Delivery home (per tool: counts by health, attention list), lists and details for every kind above, the action confirmations, Managed-by chip on workload details. Only after M10 is in the mock. |
| 10e live tests | e2e | Hand-written minimal CRDs (no operator image download): presence states, watch delivers a status set through the status subresource, each action's patch lands (annotation or field present, resourceVersion bound, 409 on a stale one). The controller's effect is `pending` (no controller runs). |

## Mock first (M10)

States: Delivery home with all three tools, with one tool not installed, with list forbidden; Argo CD app
list (each health and sync value, unknown value), app details with resources and history, sync
confirmation (dry run, managed-object warning, bulk of 3); Flux list with suspended and failing, reconcile
confirmation; Rollout details paused at a step with an analysis failing, promote confirmation;
Managed-by chip on Deployment details. Neutral wording, our own layout.

## Downloads

None. Operator images and upstream CRD manifests are not fetched; tests use hand-written CRDs whose shape
is derived from the upstream API reference (read date in the test).

## As built: step 0 (engine half, 2026-11-30)

Engine only. No lens-app change: the "Delivery" sidebar group and its not-installed screens are a
separate task after the mock lands (M10 is not in `design/mock/index.html` yet, so the fixture states
below follow the "Mock first (M10)" list in words, not a drawn screen).

**lens-core `operators`** (pure, no cluster call)
- `OperatorFamily` (closed: `ArgoCd`, `Flux`, `ArgoRollouts`; later waves add a variant) with the probe CRD
  name, group, plural and the versions the app parses (Argo CD and Rollouts `v1alpha1`, Flux `v1`).
- `OperatorPresence` (`Installed { served_versions }`, `NotInstalled { crd }`, `NotReadable { reason }`,
  `UnsupportedVersion { served, known }`), made from `CrdSeen` by `OperatorPresence::judge`. When more than
  one applies, an unreadable lookup or forbidden list wins over the version check.
- `ArgoHealth`, `ArgoSync`, `RolloutPhase`, `FluxReady` with `parse`; an unknown string is
  `UnknownStatus`, whose `reason()` is `unknown <field> '<value>'`. No wildcard arms, no nearest mapping.
- `ManagedBy` (`ArgoCd { app }`, `Flux { kind, name }`, `Helm { release }`, `None`) and `managed_by(labels,
  annotations, Option<&ArgoTracking>)`. Rules as in "Done when". Decisions the plan left open: the Argo CD
  instance label counts only under `ArgoTracking::Label` (with the context's label key), never when the
  method is unknown; precedence Argo CD, then Flux, then Helm; Helm means the `meta.helm.sh/release-name`
  annotation; a tracking-id that is not `app:group/Kind:ns/name` claims nothing.
- `CustomObject` (metadata, `resource_version`, labels, annotations, other top-level fields as JSON; `data`,
  `stringData`, `binaryData` are dropped, D7) and `GatedPatchTarget`. `serde_json` joined `lens-core`.

**lens-api**
- `ClusterBackend::operator_presence`, `watch_objects`, `prepare_merge_patch`, `gated_merge_patch`, each with
  a default answering "not wired yet" (so no other test double changed).
- `SrelensBackend`: presence from `get_opt` on each probe CRD plus a `list` access review (403 on the CRD is
  `NotReadable`; any other failure is an error, not a state); `watch_objects` is one generic
  `Api<DynamicObject>` + kube-runtime `watcher` through `srelens_kube::kube`, sharing the reducer and the
  event loop (`raw_watch::pump`, extracted from `run`) with the typed watches; the merge patch is
  `Patch::Merge` with `metadata.resourceVersion` set, `fieldManager=lens-oss`, `dryRun=All` first, a 409 as
  `ActionOutcome::Conflict` (the existing `patch_outcome`). So the "not wired yet" stubs of the brief were not
  needed here: all four generic pieces are real. Not built: Argo CD, Flux and Rollouts specific reads and
  actions (10a to 10c), and the Deployment "managed by" input (interface request).
- `Api::prepare_merge_patch(MergePatchRequest) -> MergePatchPlan` and `Api::confirm_merge_patch`: the same
  gate as every action (locked, context epoch, dry run `Accepted`, typed name on protected contexts). A
  `NotOffered` dry run is refused (a patch must be dry-run). `controller_dependent` appends `CONTROLLER_NOTE`
  to the effect. A stale version at prepare is a `Rejected` dry run (the gate cancels); a version that moves
  after prepare is a `Conflict`, never retried.
- Fixture: `Scenario::delivery` (`DeliveryScenario`), wired into the demo contexts. `staging-eu`: all three
  tools installed, seven Argo CD apps covering every health and sync value plus one unknown health string
  (`Hibernating`), five Kustomizations (failing, suspended, no Ready condition, reconciling), a Rollout paused
  at step 1 of 3 and a failed AnalysisRun. `kind-dev`: Rollouts not installed. `prod-payments`: Argo CD list
  forbidden, Rollouts served at an unknown version. `edge-lab`: unsupported. The fixture backend tracks object
  versions (a good patch moves it) and records accepted patches (`applied_patches`).

**Tests and provenance**
- lens-core `operators::status`: parse tables from gitops-engine `pkg/health/health.go`, argo-cd
  `types.go` `SyncStatusCode`, argo-rollouts `types.go` `RolloutPhase`, the Flux Kustomization docs `Ready`
  condition, argo-cd operator-manual health docs (all read 2026-11-30). `operators::presence`: derived from
  "Done when". `operators::managed`: derived from "Done when" and the Argo CD resource-tracking docs (read
  2026-11-30).
- lens-api `api::tests_delivery`: presence states, watch delivery, status parsing on delivered objects, the
  gated patch (accepted, stale at confirm = conflict, stale at prepare = rejected dry run, second use of an old
  version, protected context, epoch cancel, empty version), all derived from "Done when" and rules A4/A5.
  `srelens_backend::merge_patch`, `operators`, `custom::objects`: body binding, CRD served versions, 403 vs
  other failures, `DynamicObject` conversion and the event loop on a fed stream.
- `pending` (needs a cluster, 10e on kind): that a real API server answers 409 for a stale version in a merge
  patch and honours `dryRun` on custom resources, and that a CRD watch delivers status set through the status
  subresource. No controller runs in tests (decision P3).
