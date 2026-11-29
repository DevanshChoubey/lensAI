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
