# Wave 11: scaling (HPA v2, VPA, KEDA, Karpenter) and secret sync (External Secrets)

Builds on Wave 10 step 0 (presence, generic watch, gated patch, Managed-by). Capability list from
a private research catalogue of public release notes (kept outside the repo); design only from the mock.

Done when:

- **One scaling view per workload**, the "scaling chain": KEDA ScaledObject (if any) -> the HPA it owns ->
  the workload -> its pending pods -> the Karpenter NodeClaims they wait on. Each link comes from an owner
  reference, a selector or a status field, never a name guess. A link the app cannot establish is drawn as
  "Not established" with the reason.
- **HPA v2 in full**: metrics (current against target, per metric type), behaviour (stabilisation windows,
  policies), conditions (`AbleToScale`, `ScalingActive`, `ScalingLimited`) with their reasons. Quantities
  are exact integers or milli-units, no floats (A1).
- **VPA** (`autoscaling.k8s.io/v1`, CRD): recommendation per container (lower bound, target, upper bound),
  update mode. Absent CRD is `NotInstalled`.
- **KEDA** (`keda.sh/v1alpha1`): ScaledObject, ScaledJob, TriggerAuthentication and
  ClusterTriggerAuthentication (names and referenced Secret names only, never values; D7); trigger types
  and their activity; pause and resume via `autoscaling.keda.sh/paused` (gated).
- **Karpenter** (`karpenter.sh/v1`): NodePools with limits and usage, NodeClaims and their conditions,
  pending pods with the scheduler's reason; protect a node or pod from disruption via
  `karpenter.sh/do-not-disrupt: "true"` (gated, reversible).
- **Pin replicas** is a gated scale whose confirmation states, from the engine, who will override it: an
  HPA or ScaledObject that owns the workload, a delivery tool that manages it (Managed-by).
- **Replica history** is what the app observed while it was open, labelled as such with the gaps stated
  as unknown. There is no Prometheus history in this wave; when Wave 13's metrics source exists it is used
  and named.
- **External Secrets** (`external-secrets.io/v1`, falling back to `v1beta1` if only that is served):
  SecretStore, ClusterSecretStore, ExternalSecret, ClusterExternalSecret, PushSecret; the trace
  store -> ExternalSecret -> target Secret -> pods that mount it or read it in env; health from the
  `Ready` condition and `refreshTime`; attention list (not Ready, or older than its refresh interval);
  force refresh via `force-sync` annotation (gated). The target Secret's data is never read; the trace shows
  key names only, from `spec.data[].secretKey`. "Synced by" markers on the existing Secret details.
- **Create from template** (ExternalSecret only) opens the YAML editor prefilled with a template drawn in
  the mock, and saves through the existing server dry run and confirmation.

## Tasks

| Task | Crate | What |
|---|---|---|
| 11a HPA v2 and VPA | kubecortex-api, kubecortex-core | Full HPA fields, VPA kind, chain links HPA -> workload. |
| 11b KEDA and Karpenter | kubecortex-api | Kinds, pause/resume, do-not-disrupt, pending-pod reasons, chain links. |
| 11c External Secrets | kubecortex-api | Kinds, trace, refresh, template. |
| 11d screens | kubecortex-app | Scaling view, chain, Secret-sync section and trace, confirmations. After M11. |
| 11e live tests | e2e | HPA v2 against a real HPA on kind (metrics-server absent: the conditions say so, observed); hand-written CRDs for VPA, KEDA, Karpenter, ESO; each patch lands and is bound to resourceVersion. Controller effects `pending`. |

## Mock first (M11)

Scaling view with a full chain and with a broken link; HPA details with each metric type and a limited
condition; VPA recommendation; KEDA paused; Karpenter NodePool at its limit with pending pods; pin-replicas
confirmation naming the HPA and the delivery tool that will override; Secret-sync list, trace, refresh
confirmation, store not ready.

## Downloads

None.

## Scaling: as built (engine half, branch `wave10/w11-scaling`)

Screens come later; `kubecortex-app` is untouched. Built: `kubecortex-core::scaling` (pure), the real and
fixture backends' one new read `scaling_inputs`, and `Api` methods for the read, the replica
history and the three confirmed actions.

**Shape.** The backend only reads and parses into one value, `ScalingInputs` (workloads, HPAs, VPAs,
KEDA, Karpenter, unschedulable pods, pod events). Each tool is a `ToolRead`: `Read`, `NotInstalled`,
`NotReadable` or `UnsupportedVersion`, so "none" never stands for "forbidden" or "not installed".
Every link, row and sentence is then derived by pure functions: `scaling_home`, `scaling_chain`,
`overriders`, `pin_replicas`, `pause_scaled_object`, `resume_scaled_object`, `protect`.

**Reused.** `OperatorFamily` gained `Keda`, `Karpenter`, `Vpa` (`OperatorFamily::SCALING`; `ALL`
stays the three delivery tools) and their presence probe. Actions go through `prepare_merge_patch`
and `confirm_merge_patch` (`dryRun`, bound to the shown resourceVersion, conflict never retried).
HPA v2 comes from `k8s-openapi` through `kubecortex_kube`; no new dependency.

**The chain.** Six stages, five links; each established link names its source field: ScaledObject to
HPA (`status.hpaName` and the HPA's `ownerReference`), HPA to workload (`spec.scaleTargetRef`), workload
to pods (`ownerReferences`, through the ReplicaSet), pod to NodeClaim, NodeClaim to NodePool (owner
reference preferred, label `karpenter.sh/nodepool`; a conflict between them is not established).
Names that merely look alike are never linked. A missing link is `NotEstablished` with a reason, or
`NotApplicable` when the stage before it is absent.

**Event-based link.** Pod to NodeClaim exists only as the Karpenter `Nominated` event, not a field.
It is `LinkEvidence::Event` (reason, reporting component, time), expires with the event (about an
hour), is accepted only from component `karpenter` for that pod and only when the named NodeClaim was
read. Pods the evidence does not reach are listed as `unlinked`.

**Tests and provenance.** `kubecortex-core` scaling: 38 tests, all `derived` (from the Kubernetes HPA, KEDA,
VPA and Karpenter references, rule text, or the approved mock's states). `kubecortex-api`: HPA conversion
(5 metric types, matching by identity, no metrics server) `derived` from the `autoscaling/v2` reference
and the HPA task page; owner-chain resolution `derived` from owner-reference semantics; fixture-backed
`Api` tests (history gaps, pin naming its overriders, stale version conflict, pause/resume/protect).
`e2e/tests/live/scaling.rs` (compile-checked; **not run**): real HPA on kind, hand-written CRDs in
`e2e/scenario/30-scaling-crds.yaml` and `31-scaling.yaml`.

**Pending, and why.**
- The `Nominated` message format (`Pod should schedule on: nodeclaim/<name>`) and the
  `FailedScheduling` wording are recalled from Karpenter, not observed. Observe on a cluster with
  Karpenter before trusting the link in production.
- Controller effects (does KEDA stop on pause, does an HPA undo a pin, does Karpenter honour
  do-not-disrupt) are pending (decision P3): the app asks, and says it does not verify.
- A real API server's `409` for a stale resourceVersion in a merge patch is derived, observed only
  once the live suite runs.
- KEDA `status.health` entries carry no trigger name, so trigger-to-health pairing is not shown:
  linking by position or name is forbidden.
- Replica history is in memory for the session: the mock's "app closed" gap is not persisted across
  runs. Gaps from dropped watches, failed reads and silence are recorded.
- Not built: the attention item "VPA target above request" (container requests are not read);
  Argo Rollouts as a scaling target in the workload list; a VPA or KEDA kind served at an unparsed
  version is `UnsupportedVersion`, not guessed.
- Tests were written together with the code, not strictly red first.
## As built: secret sync, 11c engine half (2026-11-30)

Engine only (kubecortex-core, kubecortex-api). No kubecortex-app change; the screens (11d) follow the mock.

**kubecortex-core `esync`** (pure; backends return raw `EsyncRead`, the engine judges at an instant)
- `OperatorFamily::ExternalSecrets` (probe CRD `externalsecrets.external-secrets.io`, versions `v1`, `v1beta1`).
  `EsoVersion::pick` prefers `v1` and falls back to `v1beta1`; the version served is on the view and used
  for every write.
- `EsyncInputs::new` reduces every object by allow-list (store provider settings, templates, `data` and
  `remoteRef` properties are dropped); Secrets arrive as metadata only and pods as `PodSecretUses` (names
  and keys, never env literals). A test proves values are dropped (D7).
- `EsyncState` (`NotInstalled`, `NotReadable`, `UnsupportedVersion`, `Installed(view)`); the view has
  stores, ClusterSecretStores, ExternalSecrets, ClusterExternalSecrets, attention (not Ready, stale) and
  `PUSH_SECRET_NOT_READ`.
- `EsRow`: `Ready` (closed, unknown status is `Unsupported`), `RefreshState` (`Fresh`, `Stale`,
  `NotPeriodic`, `Unknown`), `KeyNames` (`Known` from `spec.data[].secretKey`; `Unsupported` for `dataFrom`
  and `target.template`), `CreationPolicy`, the target Secret and which field named it.
- `EsyncView::trace` links store, ExternalSecret, Secret and pods, each naming its source field or the
  reason it is not established; `synced_by` gives `Owner`, `Targeted`, `NotSynced` or `Unknown`.
- `EsyncView::force_sync` builds the merge patch `force-sync=<unix seconds>` plus warnings (docs: FAQ).
- `ExternalSecretForm` (typed) with `problems`, `to_value`, `to_yaml`, `target`.

**kubecortex-api**
- Backend trait gains `esync_read`, `esync_create_dry_run`, `esync_create`, kept in
  `esync/mod.rs` macros (`esync_trait_methods!`, `esync_kubecortex_methods!`, `esync_fixture_methods!`) so
  shared files gain one line each. The upstream implementation is in `kubecortex_backend/esync/` (`Secret`
  list via `list_metadata`, so the server sends no data).
- `Api::{esync, secret_synced_by, force_sync_of, prepare_force_sync, prepare_esync_create,
  confirm_esync_create}`. Force sync reuses `gated_merge_patch` (dry run, `resourceVersion`).
- New (there was no create path for custom objects): ExternalSecret-only dry-run-then-POST behind the
  same gate (locked app, epoch, accepted dry run, typed name on protected contexts). Anything that is not
  an `ExternalSecret` of the target's version, name and namespace is refused, so a Secret cannot pass.
  An existing object is a conflict, never an overwrite.
- Fixture: ESO objects are scripted into `delivery.objects`; `Scenario.esync` holds Secret metadata, pod
  uses and the create log. Demo: `staging-eu` has stores and four states (fresh, stale, failing,
  `dataFrom`), `kind-dev` is not installed, `prod-payments` serves `v1beta1` only.
- e2e (compile-checked only, not run): `22-esync-crds.yaml`, `23-esync.yaml`, `tests/live/esync.rs`.

**Pending (not verified in the docs read, so Unsupported or Unknown, never assumed)**
- The default `secretStoreRef.kind` (an omitted kind is `Unsupported`), the default `refreshInterval`,
  `status.binding.name`, PushSecret's served version (PushSecrets are listed as not read), and the
  ClusterExternalSecret force-sync annotation key (the FAQ says `external-secrets.io/force-sync`).
- What the controller does after a force sync (decision P3); observed behaviour needs a real operator.
