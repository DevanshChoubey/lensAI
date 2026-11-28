# Upstream (srelens) notes and patches

srelens is pinned in `Cargo.toml` (rule G1). Anything we need changed there goes upstream as a pull
request; a local workaround is recorded here until it lands (rule G2).

| Date | Issue | Workaround here | Upstream PR | Status |
|---|---|---|---|---|
| 2026-11-29 | srelens rev `e46211d0` depends on `kube` 4.0.0, which pins `serde-saphyr` 0.0.27, which needs `smallvec` < 1.16. egui 0.37 needs `smallvec` 1.16, so the two cannot share a lockfile. | egui and eframe held at 0.36 in `Cargo.toml`. | Not filed yet: move srelens to `kube` 5.x (needs `serde-saphyr` 2.x, which accepts current `smallvec`). | Open |
| 2026-11-29 | `srelens-capability`, `-kube`, `-mcp`, `-registry` and `-streams` have no `license` field in their manifests, so cargo-deny reports them unlicensed. | `[[licenses.clarify]]` entries in `deny.toml` (MIT, with the LICENSE file hash). | Not filed yet: add `license.workspace = true` to each crate. | Open |
