# Mock notes

`index.html` is the design contract for `lens-app` (rule F5). It is one self-contained file: open it
from disk in any browser. All data is fictional (`example.com`, `10.x` addresses, made-up names).
The only network request is the Google Fonts stylesheet; without it the page falls back to system
fonts. The app embeds the font files instead.

The panel in the bottom right ("Mock states") is not part of the app. It switches the mock between
the non-value results every screen must draw (rule A1): stale, snapshot and disconnected watches,
partial lists, empty lists, no metrics server, and RBAC-forbidden.

## Screens

| Screen | How to reach it | What it shows |
| --- | --- | --- |
| Home | `⌂` at the top of the rail | Across contexts: needs attention, live streams and forwards, pick up, getting started |
| Signed-out context | Open `edge-lab` | Auth-expired screen with a red freshness line; no data shown as current |
| Connections | `＋` in the cluster rail | Kubeconfig files, contexts with state, sign-in needed notice, context colour |
| Overview | `O`, or Cluster > Overview | Ready counts, needs attention, capacity, objects by kind, recent warnings |
| Nodes | Cluster > Nodes | Status, zone, version skew, CPU/memory, cordon, drain, node shell; row opens conditions, taints, allocation |
| Namespaces | Cluster > Namespaces | Pods and failing pods per namespace; a row click scopes to it |
| Events | `E` | Reason rail with counts, warnings filter, full messages |
| Problems | `X` | Everything failing or stuck, worst first, with the backend's reason |
| Pods | `P` | List with filter, status segments, columns, bulk delete; row opens the detail panel |
| Pod detail | Click a pod, or `↑`/`↓` on Pods | Overview, YAML, Events, Logs tabs; actions with keys; crash notice |
| Deployments | `D` | Ready, up to date, image; row opens rollout state, ReplicaSets, pods, scale dialog |
| Other kinds | Sidebar (StatefulSets ... Roles) | Real lists with fictional rows; each row opens a detail panel (Service endpoints, Ingress rules and TLS, Job pods, CronJob runs, and so on) |
| Secrets | Config > Secrets | Row opens keys with sizes, values hidden; reveal is confirmed; forbidden state |
| Custom resources | Custom resources > By API group | Kinds grouped by API group, forbidden kinds marked; a kind opens its definition and instances |
| Edit YAML | `Y` on a pod, or Edit | Diff view, dry-run result, what changes, schema/version/owner checks |
| Logs | `L`, or Logs tab | Multi-pod stream, level and pod filters, volume histogram, dropped-lines marker |
| Terminals | Tools > Terminals, `Ctrl+J` | Dock at the bottom: local kubectl, pod exec, node shell, each bound to a context |
| Port forwards | `F` | Active and reconnecting forwards; New forward dialog |
| Helm releases | `H` | Releases, revision diff, history; install, upgrade (dialogs), rollback, uninstall |
| Topology | `T` | Ingress, services, deployments and an external host, with the failure path |
| Toolbox | Tools > Toolbox | CLI tools on PATH, exec-auth plugins and their state |
| App log | Tools > App log | The app's own log, with no secrets or object contents |
| Assistant | `Ctrl+I`, `✦` in the rail | Runs rail, contract, cited answer, proposal that goes through the normal confirmation |
| Settings | `Ctrl+,` | Appearance, clusters, MCP server and clients, agent access (real capability ids), workspaces, collections, audit, backup, security, updates |
| Lock gate | `Ctrl+L`, or Settings > Security | Locked overlay; streams keep running |
| Confirmation | Any red button | Context (with colour), namespace, kind, name, effect, dry-run result; typed name on protected contexts |
| Command palette | `Ctrl+K` | Screens, pods, deployments, contexts; `>` for commands |
| Namespace scope | `N`, or the scope chip | Multi-select; forbidden namespaces marked |
| Keyboard map | `?` | Every shortcut |

## Keyboard map

| Keys | Action |
| --- | --- |
| `Ctrl+K` | Go to (palette) |
| `?` | Keyboard map |
| `Ctrl+J` | Show or hide the terminal dock |
| `Ctrl+I` | Assistant |
| `Ctrl+,` | Settings |
| `Ctrl+Shift+L` | Theme |
| `Ctrl+L` | Lock |
| `Alt+1` ... `Alt+9` | Switch context |
| `N` | Namespace scope |
| `O P D E H T F X` | Overview, Pods, Deployments, Events, Helm, Topology, Forwards, Problems |
| `↑` `↓`, `Enter` | Move through rows, open |
| `L S Y`, `Del` | Logs, shell, YAML, delete (on a selected pod) |
| `Esc` | Close one thing per press: overlay, then assistant, then detail panel |

## Design decisions

- **Identity: nautical chart.** Cool chart-paper chrome (`#E9EFEE`), navy ink (`#13232E`),
  chart magenta as the one accent (`#A3166F`), with starboard green, port red, amber and depth
  blue as status colours. Chosen to look like nothing else in this space; not derived from any
  Kubernetes desktop app (rule F5).
- **Type: Atkinson Hyperlegible Next and Mono.** Built for telling similar characters apart, which
  matters for pod hashes like `7d9f8c6b5-2xkqp`. Tabular figures everywhere.
- **Signature: the freshness line.** Every list and detail view has a line under its header: solid
  green with a moving dot when the watch is live, dashed amber with the drop time when stale,
  dotted grey for a snapshot, dashed red when disconnected. This is rule A2 made visible; it is
  the one decorative element, so everything else stays quiet.
- **Context is always on screen.** The rail tile, the sidebar header, every tab's mark, the scope
  chip and every confirmation carry the context's name and colour. Protected contexts add a
  hatched strip across the top.
- **Confirmations name the target.** Context, namespace, kind, name and effect, with the dry-run
  result before the real call (rules A4, A5). Switching context cancels a pending confirmation.
- **Non-values look different from values.** Forbidden, no metrics, partial and empty each have
  their own wording and never render as zero or as an empty table.
- **Terminals are a dock, not a screen,** so a shell survives moving between screens.
- **Assistant proposes only.** Its proposals use the same confirmation dialog as a human click
  (rule A10), and its answers cite the objects they came from.

## egui notes

- Tokens at the top of the `<style>` block map one to one onto `lens-app`'s theme module.
- Nothing needs blur, translucency or CSS-only effects. The hatched protected strip is a repeated
  line pattern; the freshness line's dot is one animated circle (respect reduced motion).
- Hard widgets, each worth its own task: the YAML editor with diff and schema errors
  (`egui_code_editor` or a custom `TextEdit` layouter), the terminal (a VT parser such as `vte`
  plus a grid widget), the topology graph (a layered layout computed in `lens-api`, drawn with the
  painter), and the 10,000-row virtualised table (`egui_extras::TableBuilder` with row
  virtualisation, rule D10).

## Limitations of the mock

- Buttons other than navigation, confirmations, dialogs and toggles do nothing.
- Counts in the sidebar are fixed numbers; in the app every count comes from `lens-api` (rule C5).
- Not drawn: the exec-plugin sign-in flow itself, the column picker, and a detail body for
  ServiceAccounts/RoleBindings beyond facts. The keyboard `L S Y Del` shortcuts work on Pods only.
- The Agent access rows were taken from `lens_api::capabilities()` at srelens rev e46211d0 on
  2026-11-29. srelens marks `k8s.helmRollback` as a write (gated by its own consent step), while
  rule A4 calls rollback destructive; the mock's confirmation follows A4.
