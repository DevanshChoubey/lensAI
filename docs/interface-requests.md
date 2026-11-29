# Interface requests

A task that needs another crate's public interface changed files the request here (rule C8). The
wave reviewer decides and records the outcome.

| Date | From (task) | Crate | What is needed and why | Decision |
|---|---|---|---|---|
| 2026-11-29 | G (srelens actions and reads) | lens-api | `ClusterBackend::execute` carries the resource version but not the pod's UID, so the real delete (and the dry run, to match it) send `preconditions.resourceVersion` only. A resource version is unique across etcd, so a recreated pod also fails it; a UID would be belt and braces. Wanted if the reviewer wants it: `prepare` also returns the UID and `execute` takes it. No change made. | open |
| 2026-11-29 | Wave 3 step 0 | lens-api | `SrelensBackend` summary rows (rev e46211d0) may not carry deployment conditions, images, strategy, or node conditions, taints and zone. Task K reads raw objects through `srelens_kube` where it can; if not, an upstream srelens change is needed. Not yet checked against the pinned rev. | open |
