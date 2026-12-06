# Wave 29: Delivery depth

Design: the Wave 29 block of `design/mock/index.html` ("Wave 29 (2026-12-06)", the Delivery
home, `SCREENS["argo-apps"]` and the application page), approved by the owner on 2026-12-06 in
the three mock commits on this branch. This plan records what shipped, what is shown as
unsupported, and what waits.

## Shipped

### Engine (`kubecortex-core`)

- `CustomObject.lifecycle` (`ObjectLifecycle`): the deletion time, finalizers and owner
  references, filled in by the custom-kind watcher.
- `ArgoAppRow` gained the last operation, its initiator and retries, the deletion, the owning
  `ApplicationSet`, child applications (app of apps) and the health source (Argo CD 3 keeps
  resource health outside the Application: "not recorded", never Healthy). `automated.enabled:
  false` now reads as manual.
- `SyncOptions` gained Dry run, Apply only, Force, Replace and Server-side apply. Prune is off by
  default. Force and Replace are destructive and carry a warning.
- New requests, each a merge patch built from what the object shows, or refused with the reason:
  - selective sync, limited to declared resources;
  - terminate, only while an operation runs;
  - auto-sync on or off, warning when an `ApplicationSet` owns the Application;
  - rollback, refused while auto-sync is on.
- The `GitOps` list model (`gitops_items`): Argo CD Applications and `ApplicationSets` plus Flux
  Kustomizations and `HelmReleases`.
  - Urgency order and Activity wording.
  - A "Sync failed" flag even when sync says Synced.
  - Summary tiles; a health bar where unknown, unsupported and no-value objects get their own
    segments.
  - Facets (AND across groups, OR within) with counts that follow the other picks
    (`facet_counts`).
  - The Sources and Projects modes (`source_summaries`, `project_summaries`).
- Issues (`app_issues`): the controller's verdict with its message, and our own findings marked
  `FoundBy::KubeCortex`. Also the activity list with the running operation pinned, the home's
  attention lines and tool cards, and the Flux revision chain.
- The Rollouts card counts a rollout waiting at a pause step as paused, as the mock does, not only
  `spec.paused`.

### API (`kubecortex-api`)

- `prepare_argo_sync_selected`, `prepare_argo_terminate`, `prepare_argo_auto_sync` and
  `prepare_argo_rollback`, through the same prepare, dry-run and confirm path as Wave 10's sync.
- The production gate (A11) refuses terminate and rollback, and drafts no pull request for
  auto-sync.
- MCP `propose_argo_sync` takes the same six option names as the dialog: `prune`, `dry_run`,
  `apply_only`, `force`, `replace` and `server_side_apply`.

### App

- **Delivery home:**
  - One card per tool, with a health bar and counts that open the list filtered.
  - Needs attention: 5 lines, then "+N more"; each opens the side pane.
  - Recent activity across tools, and the Flux sources strip.
  - A tool that is not installed or refused gets one line and "Check again", never zeros.
- **GitOps applications list** (renamed from "Argo CD applications"; the Go to palette still
  finds the old name):
  - One table with a tool and kind line per row, and Project, Sync, Health, Source and Activity
    columns.
  - Summary tiles that filter, where a second click clears; the health bar with its legend; the
    counted facet column.
  - Most urgent first, or by name; a card view.
  - Applications, Sources and Projects modes.
  - Bulk sync, the protected-context rule, single click for the pane and double click for the
    page are kept.
  - Flux rows open the Flux pane; `ApplicationSet` rows open their own pane.
  - What was not read, or is stale, is said above the list ("Part of the list is not read"),
    never shown as an empty list.
- **Application page:**
  - Header with chips and actions.
  - Issues: 2, then "+N more"; each opens what happened, what to do and the controller's text
    folded.
  - Tree: graph and table, scopes, ticks with "Sync N resources".
  - Changes and Activity, with Rollback per row and the running operation on top.
  - A deletion disables Sync, Rollback and auto-sync, with the reason.
  - Flux pages show the revision chain.
- **Confirmation dialog:** the six sync options with the mock's descriptions. Changing one
  prepares the sync again.

## Shown as unsupported (never guessed)

- Tree Workloads and Everything scopes: the owned-object walk under each declared resource is not
  read yet. The page says so.
- Changes: field-level drift and per-resource events are not read yet.
- Other-cluster leaves and the Limited view of the tree.
- Argo CD repositories in Sources mode: Argo CD keeps repository state in its API server, which
  this app does not read. The mode says so.

## Deferred

- Per-row Sync and Reconcile buttons on the list (each pane has them), and re-sorting by column
  header (only urgency and name).
- With the side pane open, the list hides the facet column; picks still apply. The card view
  turns into the table beside a pane.
- Flux rows have no destination namespace (`spec.targetNamespace` is not read), so the filter does
  not match it.
- The freshness line above the list still counts the Argo CD Applications ("Live, watching 7
  applications") over a 15-row list; the mock's header names Argo CD and Flux objects apart.
  Missing, refused or stale `ApplicationSet` and Flux reads have their own lines in every mode.
- Sources mode has no URL column (`spec.url` is not on `FluxRow`).
- The list still needs Argo CD: on a cluster with Flux and no Argo CD, the list shows the Argo CD
  state and no Flux rows. The Flux resources screen still lists them.
- Home: there is no "Sync failed" tile, no pick reaches Sources mode, recent activity leaves
  Rollouts out, and the Rollouts screen ignores the card's filter. "Analysis failing" counts only
  analysis runs a Rollout references; the demo's run is not referenced, so it reads 0 there.
- Application page:
  - No test yet for the deletion header.
  - Issues do not jump to the Changes tab.
  - The graph has no edges or zoom.
  - Changes has no Open buttons.
- No KubeCortex CLI exposes Argo CD actions; only MCP does (`propose_argo_sync`). Terminate,
  auto-sync, rollback and selective sync are app-only.
- `pending` provenance: the terminate patch and the hook form of Force come from a summary of the
  Argo CD API server source, not a live run. Both need a live check.

## Checks

- `cargo fmt --check`.
- `cargo clippy -p kubecortex-core -p kubecortex-api -p kubecortex-app --all-targets
  --all-features -- -D warnings`.
- The core, app and delivery API tests, all offline over the demo fixture.
- No GUI run and no cluster. The CI workflow runs the full gates.
