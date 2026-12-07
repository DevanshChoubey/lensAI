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
  Deployments, StatefulSets and DaemonSets are read too, only for a declared one's found health.
- A CronJob's found health is its newest Job's (by the controller's `<name>-<minutes>` naming);
  its own status alone is not enough to say failed. A spec change the controller has not observed
  yet reads as the state before it: the object read does not keep `metadata.generation`.

## Deferred

- The Limited tree view (the mock's `atree=limited`): it draws dashed "cannot list" stubs under
  each owner. Wave 30 states a refused kind in a line instead. The stubs were not built.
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

## Fixes after review (2026-12-07)

- A 404 ("the server could not find the requested resource", "404 page not found") on a list or
  watch is `NotServed` at the source (`kube_backend/classify.rs`). A tool whose every watch
  answers it is not installed: no rows, no warning, the quiet "Not installed in <context>" on the
  home card and the Tool facet, whatever the presence read said when the context opened.
- No banners: every partial read in Waves 29 and 30 is one compact line
  (`screens/ops/issue_line.rs`): icon and short words ("Jobs could not be read in shop
  (refused)"), the server's words behind a click (the side pane on the list, unfolded in place
  elsewhere). Applied to the list, Sources, Projects, the home's tool cards, the Tree's and
  Changes' refused kinds, the unknown-value notice, and the Flux resources screen.
- The Tree's graph (`argo_graph.rs`, the mock's `w29Graph`): columns by depth, 210 by 64 cards,
  curves from each parent's right edge to each child's left edge, faint for dimmed nodes; −,
  level, + and Fit (to width, never above 100%); pan by scrolling. The expanded page has the
  Filters column (Kind, Sync, Health; counts follow the other picks). The app-of-apps and health
  notes are behind the (i) by the scope switch.
- Found health (`kubecortex_core::found_health`): rules from the workload controllers' status
  fields; owned objects always, a declared resource when Argo CD records none (appTree); marked
  "found" in the table and outlined on graph cards, with the (i) and the card's hover saying it is
  KubeCortex AI's reading, not the controller's verdict. No rule is "Unknown".

## Visual comparison (2026-12-07, 1600x1000, second round after review)

App renders: `cargo run -p kubecortex-app --example delivery` (wgpu adapter found), copied to
`scratchpad/dlv/w30-app-*.png`. Mock renders: headless Chrome on a copy of the mock with
`#mockbar` hidden, `scratchpad/dlv/w30-mock-*.png`. Every pair below was opened side by side.
The fixture's data is not the mock's data (both fictional). The table compares layout and states,
not names or counts.

| Screen | Mock file | App file | Match / differs (why) |
| --- | --- | --- | --- |
| Home, all tools | w30-mock-home | w30-app-home | Matches the layout. Each card has a number row with no boxes, a thin bar and an (i); Needs attention has compact lines with an edge, icon, word, link and chevron; activity rows show age, badge, object and outcome, with View all; there are four source cards and no sha; nothing scrolls. Differs: the counts (the fixture has 7 apps, the mock 14), 4 attention lines (so no "+N more"), and object names prefixed by kind. There is no "All sources" link, because there is no home pick for Sources mode. The Rollouts bar shows Paused and Other only, because core gives no healthy count. |
| Home, dark | w30-mock-home-dark | w30-app-home-dark | Same structure and colours. Same data differences as light. |
| Home, Flux not installed | w30-mock-home-flux-not-installed | w30-app-home-flux-not-installed | Matches: the quiet "Not installed in staging-eu" line with Check again, and no warning. Differs: fewer attention and activity rows (fixture). |
| Home, one tool forbidden | w30-mock-home-forbid (Rollouts) | w30-app-home-argo-forbidden (Argo CD) | Same state: a lock line, Check again, no count. The fixture refuses Argo CD and the mock refuses Rollouts. The app greys the tool's title. |
| List, Applications | w30-mock-list-apps | w30-app-list-apps | Matches: five tiles across the full width (All has its sub-line), a one-line legend with bold counts and shortened unknown values, the toolbar in one row, two-line names and sources, the urgency edge, coloured activity, Flux health as "—", right-aligned facet counts, and the unknown-value warning as one muted line. Fixed in this pass: the pressed list/cards icon was hidden under egui's selection fill, so it is now a raised sheet with dark ink. Differs: rows are 38 px high (the mock's are about 52 px, set by the shared table density). Most fixture apps have no `spec.source`, so they read "not set" (fixture). The fixture has no app with a per-row badge such as "Sync failed". |
| List, dark | w30-mock-list-apps-dark | w30-app-list-apps-dark | Matches light. |
| List, Sources | w30-mock-list-sources | w30-app-list-sources | Close. Argo CD repository rows are left out (read through the Argo CD API, see Unsupported). There is no failing-source warning line yet, because core does not provide it. |
| List, Projects | w30-mock-list-projects | w30-app-list-projects | Close. |
| List, cards | w30-mock-list-cards | w30-app-list-cards | Differs: 3 columns against the mock's 4 (the facet column is 210 px wide), and no per-card tick or Sync button. |
| List, Flux not installed (404) | w30-mock-list-flux-not-installed | w30-app-list-argo-only | Matches the header ("Flux is not installed"), the "0 Flux" in the All tile, and that there is no warning. Differs: the mock greys out a "Flux 0" facet row, while the app shows the note "Flux: not installed in staging-eu". |
| List, Flux only | (no mock state for Argo CD absent) | w30-app-list-flux-only | Flux rows, and one quiet line for Argo CD. |
| Issue in the side pane | w30-mock-page-issue-pane | w30-app-list-issue-pane, w30-app-page-issue-pane | Matches the pattern: one line with a caret, and the words in the pane. Differs: the mock's issue pane adds "what to do" and a Controller message section, and uses icon buttons. |
| Page, Graph, Everything | w30-mock-page-graph-all | w30-app-page-graph-all | Matches the header (actions top right, chips, one facts line, Last sync below), the cards, edges, Filters column (Sync lists Argo CD values only, counts right-aligned) and zoom. The pod chip reads "CrashLoopBackOff ×7", with the full text on hover. Differs: the side-pane bar leaves a 32 px band above the title. The switches are text toggles, not bordered segments. The Sync button says "Sync", not "Sync…". |
| Page, Graph, dark | w30-mock-page-graph-all-dark | w30-app-page-graph-all-dark | Matches light. |
| Page, Graph, Workloads | w30-mock-page-graph-workloads | w30-app-page-graph-workloads | Matches: the Service and ConfigMap drop out. |
| Page, Table | w30-mock-page-table | w30-app-page-table, w30-app-page-table-filtered | Matches the indented owned rows, "—" for owned sync, and the found health. Differs: Kind and Name are separate columns (the mock has one Resource column). Filters list only values that are present; the mock also lists zero values, dimmed. |
| Page, Changes | w30-mock-page-changes | w30-app-page-changes | The summary is one line, and field-level Unsupported is a muted line. Differs: Kind and Name are separate columns, there is no per-row Open, and events appear as a count column with the lines below it. |
| Page, Activity | w30-mock-page-activity | w30-app-page-activity | Matches: a full-width table with outcome pills, Rollback per row and Started by. |
