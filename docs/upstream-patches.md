# Upstream (srelens) notes and patches

srelens is pinned in `Cargo.toml` (rule G1). Anything we need changed there goes upstream as a pull
request; a local workaround is recorded here until it lands (rule G2).

| Date | Issue | Workaround here | Upstream PR | Status |
|---|---|---|---|---|
| 2026-11-29 | srelens rev `e46211d0` depends on `kube` 4.0.0, which pins `serde-saphyr` 0.0.27, which needs `smallvec` < 1.16. egui 0.37 needs `smallvec` 1.16, so the two cannot share a lockfile. | egui and eframe held at 0.36 in `Cargo.toml`. | Not filed yet: move srelens to `kube` 5.x (needs `serde-saphyr` 2.x, which accepts current `smallvec`). | Open |
| 2026-11-29 | `srelens-capability`, `-kube`, `-mcp`, `-registry` and `-streams` have no `license` field in their manifests, so cargo-deny reports them unlicensed. | `[[licenses.clarify]]` entries in `deny.toml` (MIT, with the LICENSE file hash). | Not filed yet: add `license.workspace = true` to each crate. | Open |
| 2026-11-29 | `PodSummary.ready` totals `status.containerStatuses`, so a pod the kubelet has not reported on reads `0/0` where `kubectl get pods` reads `0/N` (srelens `summarise_pod`, `workloads.rs`). | `SrelensBackend` takes the total from `PodSummary.containers` (the spec's app containers) when present. | Not filed yet: total from `spec.containers`. | Open |
| 2026-11-29 | `watch_pods` / `watch_namespaces` never return an error for an unreachable or unauthorised-but-not-forbidden cluster: `watch_typed` only returns on "forbidden" and otherwise reports `Reconnecting`, so before the first list arrives there is no value to turn stale and no `ConnectionFailed` or `AuthExpired` can be reported (only errors from `ClientCache::get` and Forbidden reach us). | None: the sink has no value yet, so the screen stays in its connecting state. Needs a screen-side timeout or an upstream status carrying the last error. | Not filed yet: pass the last watcher error with `WatchStatus::Reconnecting`. | Open |
