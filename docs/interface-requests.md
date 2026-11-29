# Interface requests

A task that needs another crate's public interface changed files the request here (rule C8). The
wave reviewer decides and records the outcome.

| Date | From (task) | Crate | What is needed and why | Decision |
|---|---|---|---|---|
| 2026-11-29 | G (srelens actions and reads) | lens-api | `ClusterBackend::execute` carries the resource version but not the pod's UID, so the real delete (and the dry run, to match it) send `preconditions.resourceVersion` only. A resource version is unique across etcd, so a recreated pod also fails it; a UID would be belt and braces. Wanted if the reviewer wants it: `prepare` also returns the UID and `execute` takes it. No change made. | open |
| 2026-11-29 | Wave 3 step 0 | lens-api | `SrelensBackend` summary rows (rev e46211d0) may not carry deployment conditions, images, strategy, or node conditions, taints and zone. Task K reads raw objects through `srelens_kube` where it can; if not, an upstream srelens change is needed. Not yet checked against the pinned rev. | open |
| 2026-11-29 | K (srelens deployments, nodes, actions) | lens-api | Follow-up to the Wave 3 step 0 row above: the deployment and node rows are sourced from the raw objects through kube-rs inside `lens-api`, so no srelens change is needed for them. Reviewer: close that row. | open |
| 2026-11-29 | K | lens-api / lens-app | The restart stamp must come from an injected `Clock` (A7), but `SrelensBackend::new(paths)` has no clock and `lens-app/src/main.rs` calls it. K added a `clock` field defaulting to `SystemClock` and a crate-private `with_clock`. Wanted: `lens-app` builds the backend with the same `Arc<dyn Clock>` it gives `App::new` (make `with_clock` public, or add a `new_with_clock`). No change made to `lens-app`. | open |
| 2026-11-29 | K | lens-core | `NodeRow.allocatable_pods: u32` and `kubelet_version: String` cannot say "the kubelet has not reported yet": K maps an absent `status.allocatable.pods` to 0 and an absent `status.nodeInfo` to an empty string. Wanted: `Option<u32>` and `Option<String>`, so a screen shows "not reported" instead of 0. | open |
| 2026-11-29 | L (deployments, confirm) | lens-app (keymap, task O) | The keymap has no Deployments scope, so the screen handles Up/Down (move), Enter (open detail), Esc (close detail) and `/` (focus filter) through egui focus while the list has it. Wanted: a Deployments scope with Up, Down, Open, FocusFilter and CloseDetail, listed in the keys overlay. No change made to `keymap.rs`. | open |
