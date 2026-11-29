# Wave 11: scaling (HPA v2, VPA, KEDA, Karpenter) and secret sync (External Secrets)

Builds on Wave 10 step 0 (presence, generic watch, gated patch, Managed-by). Capability list from
`docs/research/desktop-k8s-release-features-2023-2026.md`; design only from the mock.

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
| 11a HPA v2 and VPA | lens-api, lens-core | Full HPA fields, VPA kind, chain links HPA -> workload. |
| 11b KEDA and Karpenter | lens-api | Kinds, pause/resume, do-not-disrupt, pending-pod reasons, chain links. |
| 11c External Secrets | lens-api | Kinds, trace, refresh, template. |
| 11d screens | lens-app | Scaling view, chain, Secret-sync section and trace, confirmations. After M11. |
| 11e live tests | e2e | HPA v2 against a real HPA on kind (metrics-server absent: the conditions say so, observed); hand-written CRDs for VPA, KEDA, Karpenter, ESO; each patch lands and is bound to resourceVersion. Controller effects `pending`. |

## Mock first (M11)

Scaling view with a full chain and with a broken link; HPA details with each metric type and a limited
condition; VPA recommendation; KEDA paused; Karpenter NodePool at its limit with pending pods; pin-replicas
confirmation naming the HPA and the delivery tool that will override; Secret-sync list, trace, refresh
confirmation, store not ready.

## Downloads

None.

## As built: secret sync, 11c engine half (2026-11-30)

Engine only (lens-core, lens-api). No lens-app change; the screens (11d) follow the mock.

**lens-core `esync`** (pure; backends return raw `EsyncRead`, the engine judges at an instant)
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

**lens-api**
- Backend trait gains `esync_read`, `esync_create_dry_run`, `esync_create`, kept in
  `esync/mod.rs` macros (`esync_trait_methods!`, `esync_srelens_methods!`, `esync_fixture_methods!`) so
  shared files gain one line each. The srelens implementation is in `srelens_backend/esync/` (`Secret`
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
