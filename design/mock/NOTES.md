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
| Connections | `＋` in the cluster rail | Kubeconfig files, contexts with state, sign-in needed notice, context colour |
| Overview | `O`, or Cluster > Overview | Ready counts, needs attention, capacity, objects by kind, recent warnings |
| Nodes | Cluster > Nodes | Status, zone, version skew, CPU/memory, cordon, drain, node shell |
| Namespaces | Cluster > Namespaces | Pods and failing pods per namespace; a row click scopes to it |
| Events | `E` | Reason rail with counts, warnings filter, full messages |
| Problems | `X` | Everything failing or stuck, worst first, with the backend's reason |
| Pods | `P` | List with filter, status segments, columns, bulk delete; row opens the detail panel |
| Pod detail | Click a pod, or `↑`/`↓` on Pods | Overview, YAML, Events, Logs tabs; actions with keys; crash notice |
| Deployments | `D` | Ready, up to date, image; scale, restart, delete |
| Other kinds | Sidebar (StatefulSets ... Roles) | Placeholder: same list layout as Pods |
| Secrets | Config > Secrets | Values hidden; reveal is confirmed; forbidden state |
| Custom resources | Custom resources > By API group | Kinds grouped by API group, forbidden kinds marked |
| Edit YAML | `Y` on a pod, or Edit | Diff view, dry-run result, what changes, schema/version/owner checks |
| Logs | `L`, or Logs tab | Multi-pod stream, level and pod filters, volume histogram, dropped-lines marker |
| Terminals | Tools > Terminals, `Ctrl+J` | Dock at the bottom: local kubectl, pod exec, node shell, each bound to a context |
| Port forwards | `F` | Active and reconnecting forwards, local addresses |
| Helm releases | `H` | Releases, revision diff, history, rollback and uninstall |
| Topology | `T` | Ingress, services, deployments and an external host, with the failure path |
| Toolbox | Tools > Toolbox | CLI tools on PATH, exec-auth plugins and their state |
| App log | Tools > App log | The app's own log, with no secrets or object contents |
| Assistant | `Ctrl+I`, `✦` in the rail | Contract, cited answer, proposal that goes through the normal confirmation |
| Settings | `Ctrl+,` | Appearance, clusters (protected contexts), MCP server, agent access, security, updates |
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

- Only Pods, Deployments, Nodes, Events, Helm, Secrets and custom resources have real tables;
  the other kinds show a placeholder with the same layout.
- Buttons other than navigation, confirmations and toggles do nothing.
- Counts in the sidebar are fixed numbers; in the app every count comes from `lens-api` (rule C5).
- The mock does not show sign-in flows for exec plugins, Helm install/upgrade forms, the column
  picker or the new-forward dialog in detail.
