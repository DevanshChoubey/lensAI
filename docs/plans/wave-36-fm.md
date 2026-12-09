# Wave 36: field manager `kubecortex`

Goal: server-side apply (and every other write that records a field manager) uses the manager
`kubecortex`; objects the app wrote under `lensai` keep working. Owner-approved handling: a
conflict whose only conflicting manager is `lensai` is the app's own past edit. The plan says so
in plain words, and the apply forces only then. Any other manager is reported per A5, never forced.

## Where the manager is used

- `kubecortex-api` `kube_backend/patch_actions.rs` `FIELD_MANAGER` (merge patches, PUT replace,
  node shell create, pod ops, ExternalSecret create). None of these is server-side apply, so
  none can hit a field conflict; only the recorded name changes.
- `kubecortex-kube` `manifest.rs`: the real server-side apply (`apply_documents`, capability
  `k8s.applyManifest`), the dry run in `k8s.diffManifest` / `k8s.diffSecret`, and the dry run in
  `k8s.validateManifest`. These are the conflict surface.

## Tasks

1. Plan (this file).
2. Tests first (failing), in `manifest.rs` tests, using the existing in-process fake API server
   (`tower::service_fn` / local TCP listener):
   - conflict manager parsing reads every conflict group, not only the first (fail closed);
   - a 409 naming only `lensai` is classified as the app's own past edit; `lensai-x`, `kubectl`,
     `lensai` plus another manager, and an unparsable message are not;
   - apply: 409 with only `lensai`, user did not pass force -> a second PATCH with `force=true`,
     document applied, `took_over_older_version`; 409 with `kubectl` (or mixed) -> exactly one
     PATCH, no force, conflict reported;
   - dry run (diff): same classification; the doc carries the plain-words note for own past edit
     and a note naming the other managers otherwise; apply and dry run use field manager
     `kubecortex`.
   - A request-level test that every apply/dry-run PATCH carries `fieldManager=kubecortex`.
3. Implement: constants `FIELD_MANAGER` / `LEGACY_FIELD_MANAGER` in `manifest.rs`, reused by
   `kubecortex-api`; conflict classification; apply retry-with-force only for own past edit;
   dry-run notes.
4. Docs: engineering-rules A9, `docs/USAGE.md` note for users who filter `managedFields` by
   name, the design doc Names bullet, comments that said the manager keeps the old name.

## Provenance

Expected values are `derived` from Kubernetes "Server-Side Apply", section "Conflicts"
(https://kubernetes.io/docs/reference/using-api/server-side-apply/, read 2026-12-09): a conflict
arises when an apply changes a field another manager also manages; `force=true` overrides the
value and moves ownership. Manager exact-name matching is derived from the same page ("field
managers" are identified by name). Not testable without a real API server, so `pending`
(observed fixture needed): the exact wording of a multi-manager 409 message from a live server,
and that a real server reports `lensai` as the sole conflicting manager after the rename.
The tests use the message shape already used by the existing `parse_conflict` tests.
