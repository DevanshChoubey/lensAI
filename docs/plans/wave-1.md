# Wave 1: a real window on a real cluster, read-only

Goal: open the app, see your kubeconfig contexts in the rail, open one, and browse Namespaces and
Pods with the freshness line telling the truth. Nothing changes a cluster in this wave (no
confirmation gate yet; that is Wave 2 with delete pod as its first action).

Done when:

- The shell matches the mock's layout and tokens: rail, sidebar, tab bar, freshness line, scope
  chip, both themes (`design/mock/index.html` is the contract).
- Contexts come from the user's kubeconfig without contacting any cluster (rule D6).
- Opening a context starts watches; Pods and Namespaces lists update live; dropping the watch
  turns the line stale with the drop time; forbidden, partial, empty and disconnected each draw
  their own state, never an empty table (A1, A2).
- Switching context cancels its streams (D4). The UI thread never blocks (D1).
- All gates green; `kubecortex-core` and `kubecortex-api` tests run against fixtures only (E4).

## Step 0: freeze the interfaces (done)

Landed first, before any task (rule C8). Tasks build on these and do not change them; a needed
change goes to `docs/interface-requests.md`.

- `kubecortex-core`: `ContextId`, `ContextInfo`, `NamespaceScope`, `QueryResult<T>` (`Value(Snapshot)`,
  `Unsupported`, `Error`), `Snapshot { value, freshness, scope }`, `ResultScope`, `QueryError`
  with `QueryErrorKind` and `Target`, `NamespaceRow`, `PodRow`, `PodPhase`, `NamespacePhase`,
  `ReadyCount`. All serialisable, so a later web mode can send them over the wire.
- `kubecortex-api`: `Api` (owns a two-thread tokio runtime), `Ticket<T>` / `TicketPoll`, `Watch<T>`
  (latest result plus a generation counter; dropping it cancels), `ClusterBackend`,
  `WatchSink<T>` (backends report rows, drops, failures; the sink stamps freshness with the
  injected clock), `Repaint`, `BackendError`.

## Tasks (after step 0)

Each task owns its files; none edits another task's public interface.

| Task | Owns | What |
|---|---|---|
| A. Kubeconfig and age | `kubecortex-api/src/kubeconfig.rs`, `kubecortex-core/src/age.rs` | Read contexts from `KUBECONFIG` / `~/.kube/config` with no network; `kubecortex_core::human_age(Duration) -> String` matching kubectl's `HumanDuration` (derived provenance from the apimachinery source) |
| B. upstream backend | `kubecortex-api/src/kubecortex_backend.rs` | `ClusterBackend` over `kubecortex-kube` `watch_pods` / `watch_namespaces`; map `Reconnecting` to `dropped()`, Forbidden to `QueryErrorKind::Forbidden`; parse summaries into `PodRow` |
| C. Fixture backend | `kubecortex-api/src/fixture_backend.rs`, `fixtures/` | Public `FixtureBackend` (behind a `fixtures` feature) replaying fictional scenarios: live, dropped, forbidden, partial, empty, signed out; used by the app's UI tests |
| D. Theme and assets | `kubecortex-app/src/theme.rs`, `assets/` | Tokens from the mock's `:root` (light and dark), Geist fonts embedded, Phosphor icons, shadows and radii |
| E. Shell | `kubecortex-app/src/shell/` | Rail (labelled, health rings), sidebar, tab bar, freshness line widget, scope chip; `egui_kittest` tests for each non-value state |
| F. Lists | `kubecortex-app/src/screens/` | Namespaces and Pods screens on a virtualised table (D10), status pills, forbidden / partial / empty / connecting states |

A, B, C and D start at once. E needs D; F needs D and E.

## Open points

- Geist is SIL OFL 1.1. It is an asset, not a crate, so `cargo-deny` does not see it, but it needs
  a line in `NOTICE` and `LICENSING.md`.
- `egui-phosphor` version for egui 0.36; if none fits, embed the Phosphor font (MIT) directly.
- upstream exposes list/watch through its registry; task B confirms the call shape at rev e46211d0
  and files any gap in `docs/upstream-patches.md`.

## Out of scope (later waves)

Web / in-cluster mode (its own wave, after the desktop shell): the same egui UI built for the
browser (eframe's WebAssembly target), talking to a `kubecortex-api` server that runs in the cluster
and ships as a Helm chart. Needs per-user sign-in (OIDC) and Kubernetes impersonation, in-cluster
and EKS Pod Identity credentials, and rewording of rules D6 and D7 for a server.


Wave 2: confirmation gate and delete pod, pod detail (overview, YAML read-only, events), logs
stream. Wave 3: Deployments, Nodes, Events, Problems, palette. After that: terminals, port
forwards, Helm, topology, assistant, settings.
