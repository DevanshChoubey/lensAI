# Wave 30: Delivery gaps

Design: the Wave 29 block of `design/mock/index.html` (owner approved 2026-12-06), unchanged.
Wave 30 closes the gaps Wave 29 left as unsupported or open where the mock already draws them.
It stacks on PR 58 (`ux/delivery-mock`).

## Shipped

### Engine (`kubecortex-core`)

- `FluxRow.url`: `spec.url` of a GitRepository, OCIRepository or HelmRepository. A Bucket has no
  `spec.url` (it has `endpoint` and `bucketName`), so it stays `None`.
- `FluxRow.destination`:
  - A Kustomization's `spec.targetNamespace`, with no fallback (Flux gives it no default).
  - A HelmRelease's `spec.targetNamespace`, falling back to the HelmRelease's own namespace (Flux
    documents that default).
  - Provenance: derived from the Flux docs, read 2026-12-07.
- `SourceSummary.url`, for the Sources mode's URL column.
- `GitOpsSort` (`Urgency`, `Name`, `Project`, `Activity`) and `sort_items`. Ties fall back to name,
  kind and namespace, so the order never depends on the read.
- The owned walk, `owned_tree` (`delivery/owned.rs`):
  - It reads ReplicaSets, Jobs and Pods (`OwnedKind`) in the Application's destination namespace
    and matches owners by kind and name. Kubernetes forbids cross-namespace owner references
    (owners-and-dependents docs).
  - It is bounded: 3 levels (`OWNED_DEPTH`), 200 objects (`OWNED_CAP`), and a cycle guard.
  - A kind that is not read goes in `not_read` and is never drawn as empty.
  - `owned_scope` walks only an Application on this cluster (`https://kubernetes.default.svc` or
    `in-cluster`) that names a destination namespace. That the two names mean the same cluster
    is `pending`: no page read states it.
- `resource_events`: a resource's events with those of what it owns, newest first; 5 shown, then
  how many more.
- Rollouts:
  - `RolloutRow.paused_since`: the earliest `status.pauseConditions[].startTime`. Derived from
    argo-rollouts `types.go`, read 2026-12-07.
  - `RolloutPick` (`Paused`, `AnalysisFailing`): the predicate the Rollouts card counts with.
  - `rollout_activity`: a timed pause as a Recent activity line ("Paused at step 2 of 3").

### Api (`kubecortex-api`)

- `Api::watch_owned(context, OwnedKind, namespace)`: a mapped watch over the generic object
  watch. It adds no new read path.
- Fixture variants, all fictional (`fixture_backend/wave30.rs`):
  - `demo_without_argo`
  - `demo_with_owned`
  - `demo_checkout_deleting`
  - `demo_checkout_degraded`
  - `demo_with_rollout_pause`

### App

- `GitOps` list:
  - A cluster with Flux and no readable Argo CD lists the Flux rows. One line says Argo CD is
    absent, refused (this is a refusal, not an empty list) or unsupported. The home's Flux count
    lands on a list that is not empty.
  - Sources mode has a URL column. The namespace facet uses the Flux destination.
  - The Name, Project and Activity headers sort, with an arrow. "Most urgent first" returns to
    the default order.
  - The freshness line counts "N Argo CD and M Flux objects".
  - Each row has Sync (an Application) or Reconcile (a Kustomization or HelmRelease), through the
    existing confirmation. These are off while the object is being deleted or suspended, with
    the reason. ApplicationSets have no row action. The button is the icon only, with a
    tooltip.
- Application page:
  - The Tree's Workloads and Everything scopes show the owned ReplicaSets, Jobs and Pods,
    indented under their declared resource, in the table and in the graph.
    - Owned rows say "owned" for sync and "no controller verdict" for health. A Pod's phase is
      shown as reported.
    - Workloads keeps the workload kinds only (the mock's `W29_WL`).
    - Lines under the tree say which kinds could not be read and why, what was outside the
      namespace, and where the walk stopped.
  - Changes lists, for each declared resource, its 5 newest events and those of what it owns,
    then "N more". The expanded page has the mock's "Recent events" column with the count.
  - Every issue has "Review changes", which opens Changes. An issue about a declared resource
    also puts that resource first. The mock labels a resource's issue "Open <resource>" and keeps
    "Review changes" for drift; here one button does both, because the resource's own page is
    not built yet.
  - Changes repeats the not-read lines, because the events of a kind that was not read are
    missing from its lists.
- Delivery home:
  - Recent activity includes rollout pauses.
  - The Rollouts card's numbers open the Rollouts screen narrowed by the same predicate: "k of
    n", and a chip that removes the filter. The card's "Open Rollouts" drops a filter left by a
    number, as the mock's card title does.

### Tests

All the new and changed tests pass locally. One older timing test,
`screens::logs::tests::twenty_thousand_lines_lay_out_only_the_rows_in_view`, failed once in a
full app run under load. This wave does not touch it, and it passed three times when run alone.

- Core:
  - `delivery/flux.rs` (url and destination)
  - `tests_w30.rs` (Flux facet, source URL, sorts)
  - `tests_w30_owned.rs` (walk and events)
  - `tests_w30_rollouts.rs`
- Api: `tests_delivery_w30.rs` (owned rows, Forbidden Jobs).
- App (`app/tests_w30/`):
  - `flux_only.rs`
  - `list.rs` (URL column, facet, sorts, row actions)
  - `page.rs` (Tree scopes, Changes events, issue jump, deletion header)
  - `home.rs` (Recent activity, Rollouts filter)
- Old tests changed in their own commit (e79410d), worked by hand from the mock:
  - `tests_w18_third.rs`: the freshness line counts Argo CD and Flux objects apart (8 and 7 in
    the demo).
  - `tests_w29_list.rs`: sorting by name is the Name header, not a button.

## Still Unsupported, and why

- Field-level differences from Git: Argo CD does not keep them in the Application's status, and
  there is no Argo CD API client.
- Argo CD repository rows in Sources mode: the repository state is read by the Argo CD API, not
  from Kubernetes objects.
- Leaves on other clusters: an Application that deploys to another cluster says so, and its
  owned objects and events are not read here.
- Owned kinds other than ReplicaSets, Jobs and Pods (for example a StatefulSet's or DaemonSet's
  ControllerRevisions, or objects an operator creates): the tree says which kinds it reads.

## Deferred

- The Limited tree view (the mock's `atree=limited`): it draws dashed "cannot list" stubs under
  each owner. Wave 30 states a refused kind in a line instead. The stubs were not built.
- The tree's facet filter (`w29Facets` over Kind, Sync and Health) and graph zoom.
- On the side pane, the mock puts each resource's event count under its differences. Here the
  events are listed under the table instead.
- Rollouts in Recent activity show pauses only, and only when `pauseConditions[].startTime` is
  set. A promotion or an abort has no time in a Rollout's status. The base demo's rollout records
  no start time, so the demo's Recent activity has no Rollouts line. Only the
  `demo_with_rollout_pause` variant has one.
- The row action is an icon-only button, 28 points square, as in the mock's `w29RowAct`. Its
  word is the tooltip and its full name ("Sync checkout") is the accessible label. Every mock
  column fits in a 1600-point window (test `at_1600_wide_every_mock_column_and_the_row_action_are_drawn`).
- The Argo CD one-line state on a Flux-only cluster mirrors the mock's Flux wording ("not
  installed in this context", "a refusal, not an empty list"). The mock draws no Argo CD-absent
  line of its own.
