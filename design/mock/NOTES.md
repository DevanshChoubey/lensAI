# Mock notes

`index.html` is the design contract for `kubecortex-app` (rule F5). It is one self-contained file: open it
from disk in any browser. All data is fictional (`example.com`, `10.x` addresses, made-up names).
The only network requests are the Google Fonts stylesheet (Geist, Geist Mono) and the Phosphor
icon stylesheet from unpkg; without them the page falls back to system fonts and loses its icons.
The app embeds the fonts and uses the same icons through the `egui-phosphor` crate (MIT).

The panel in the bottom right ("Mock states") is not part of the app. It switches the mock between
the non-value results every screen must draw (rule A1): stale, snapshot and disconnected watches,
partial lists, empty lists, no metrics server, and RBAC-forbidden. It also switches the SRE agent
(running, paused, off; triage on, off, not set, hourly limit, command failed; one issue per verdict;
sent and picked up), and between desktop and EKS mode (see "SRE agent (2026-12-09)" below).

## Screens

| Screen | How to reach it | What it shows |
| --- | --- | --- |
| Home | House icon at the top of the rail | Across contexts: needs attention, live streams and forwards, pick up, getting started |
| Signed-out context | Open `edge-lab` | Auth-expired screen with a red freshness line; no data shown as current |
| Connections | Plus icon in the cluster rail, or the context card in the sidebar | Kubeconfig files, contexts with state, sign-in needed notice, context colour |
| Overview | `O`, or Cluster > Overview | Ready counts, needs attention, capacity, objects by kind, recent warnings |
| Nodes | Cluster > Nodes | Status, zone, version skew, CPU/memory, cordon, drain, node shell; row opens conditions, taints, allocation |
| Namespaces | Cluster > Namespaces | Pods and failing pods per namespace; a row click scopes to it |
| Events | `E` | Reason rail with counts (built from the listed events), All/Warnings switch (All by default), full messages |
| Problems | `X` | Everything failing or stuck, worst first, with the backend's reason |
| Timeline | Cluster > Timeline | One newest-first feed of Kubernetes events and the spec and status changes KubeCortex AI saw this session; filters namespace, kind, warnings only, 15 min / 1 hour / 6 hours; a change row opens its diff; an object opens its side pane. Wave 40 gaps, below |
| Compare | Tools > Compare; Compare in Pods once two rows are ticked; Compare with... on a Deployment, Service or ConfigMap pane | Two objects of the same kind side by side; managed and noisy fields behind a toggle. Wave 40 gaps, below |
| Permissions | Access > Permissions; View permissions on a ServiceAccount pane | Who has access (bindings, merged rules, broad-access flags) for a ServiceAccount, user or group, and My permissions for this context. Wave 40 gaps, below |
| Vulnerabilities | Insights > Vulnerabilities | Trivy Operator reports per image, only when installed. Wave 40 gaps, below |
| Cost | Insights > Cost; Settings > Context > Cost source | OpenCost allocation per namespace and workload, only when installed. Wave 40 gaps, below |
| Pods | `P` | List with filter, status segments, columns (drop whole by priority when narrow, W19 U1), bulk delete once a row is ticked (Pods only; on a protected context no ticks and one muted line, W19 U10); row opens the detail panel |
| Pod detail | Click a pod, or `↑`/`↓` on Pods | Overview, YAML, Events, Logs tabs; actions with keys; crash notice |
| Deployments | `D` | Ready, up to date, image; row opens rollout state, ReplicaSets, pods, scale dialog |
| Other kinds | Sidebar (StatefulSets ... Roles) | Real lists with fictional rows; each row opens a detail panel (Service endpoints, Ingress rules and TLS, Job pods, CronJob runs, and so on) |
| Secrets | Config > Secrets | 14 secrets with a filter on name, type and namespace (never key names or values). Row opens keys with sizes, values hidden; Reveal shows one key for 60 seconds after a confirmation (destructive style, rule A4; typed name on protected contexts), with a countdown, Hide, and "Hidden again" after it expires or on a context switch; forbidden state |
| Custom resources | Custom resources > By API group | Kinds grouped by API group, forbidden kinds marked; a kind opens its definition and instances |
| Edit YAML | `Y` on a pod, or Edit | Diff view, dry-run result, what changes, schema/version/owner checks. Mock states: dry run passed, not valid YAML (Edit view, the parse error line marked, Dry run and Apply disabled, nothing sent), dry run rejected by the server (admission webhook or a field type error from strict validation, Apply disabled), conflict (both versions side by side, reload keeping edits or discard), a Secret (not supported: nothing read, Dry run and Apply disabled, D7). A forward to a Service port the Service lacks ends as "Not supported" naming its ports, never retried |
| Logs | `L`, or Logs tab | Multi-pod stream, level and pod filters, volume histogram, dropped-lines marker |
| Terminals | Tools > Terminals, `Ctrl+J` | Dock at the bottom: local kubectl, pod exec, node shell, each bound to a context. Mock states: open, session ended (why and when, text kept until the tab closes), no shell in container (`#term=noshell`: "This container has no shell", the shells tried in order, the `kubectl debug` command to copy and Open logs; the app never starts a debug container itself, it would change the pod), leftover node-shell pod found on start (offered for deletion through the confirmation, never deleted silently) |
| Port forwards | `F` | Active and reconnecting forwards; New forward dialog |
| Helm releases | `H` | Filter on release, chart and namespace. Releases read from Helm storage Secrets (a snapshot, re-read every 30 s and with F5), with Values, Diff, History and Notes tabs; rollback and uninstall (destructive, bound to the revision shown; typed name on protected contexts); install and upgrade dialogs (drawn for the end state; Wave 6 builds them disabled, they need chart repositories and the network). Values stay hidden behind a confirmed 60 second reveal; Secret manifests in the diff show key names only. Mock states (Helm selector): ok with values hidden, values revealed, release pending-upgrade (ledger-sync: Roll back and Uninstall disabled with the reason), no helm binary (write buttons disabled with what to install; Toolbox row agrees), a revision that could not be read (History row and a list row marked, never dropped), dry run refused (confirm disabled), revision moved at confirm (nothing run), helm failed (release read again, Helm's message shown once). Also driven by the existing selectors: Secrets forbidden (cannot read releases), Partial (RBAC) (namespaces missing, named), Empty (says other storage drivers are not read) |
| Topology | `T` | Ingress, Services, workloads and external hosts in layers, with a side panel that says why each edge exists. Red edges lead to something not fully ready; edges to hosts outside the cluster are dotted and "not checked". Mock states (Topology selector): ok, no workloads in scope, every workload kind forbidden (page-level no access panel) (says what to do), partial (Ingresses forbidden: the dashed "not readable" box stands where they would be), capped (150 of 412 objects; hidden counts by kind; every not-ready object is always shown; the dashed "Hidden / + 262 more objects" box sits under the first Ingress), Ingress rules to a resource backend (the footer adds "2 Ingress rules send to a resource backend, which is not drawn."; shown only when the count is above zero), connecting (Ingresses and EndpointSlices have not answered: the card names the kinds still waited for and says nothing is drawn until all six have answered; this is not an empty cluster). A card is amber when at least half of its replicas or endpoints are ready but not all (fraud-score 1 of 2), red when fewer than half are (payments-gateway 1 of 3); an edge is red when its target is red and dotted when its target is outside the cluster or outside the scope |
| Toolbox | Tools > Toolbox | CLI tools on PATH, exec-auth plugins and their state |
| App log | Tools > App log | The app's own log, with no secrets or object contents |
| SRE agent | Under Go to in the sidebar (count of issues that need attention), Go to, `W`, or the Home "Issues" card | Status line (running or paused, watched contexts, last triage, coverage), compact triage line when triage cannot run, filters (context, verdict, open, cleared, dismissed), issue rows grouped by verdict, "Show N hidden as noise". A row opens the issue in the right pane; double click or Enter opens the page |
| Issue | A row on SRE agent, the Home card, or "Open issue" on a Problems or pod notice | Summary, Why it matters (labelled with the triage command, e.g. "Claude Code says"), Evidence (readings with freshness), What changed before, Explain more (kept answers), Send to AI, Dismiss, Snooze, Mute this kind here; a sent issue says it waits in the outbox, then who picked it up and when |
| Web sign-in | Mode: web, in-cluster, then the Web selector | Full-window gate like the lock: sign-in page (identity provider, who requests run as), signing in, sign-in failed, session expired (cancelled confirmations and stopped streams named). Not authorised is a page-level panel in the no-access style. Rail item "Priya" opens who you are and which identity requests run as |
| Web mode limits | Connections, Terminals dock, Port forwards, Services detail | Local terminal, port forwards, local kubeconfig contexts and node shell shown disabled with the reason, never hidden; pod exec stays available |
| Settings | `Ctrl+,` | Appearance, clusters, SRE agent (on or off, watched contexts, triage command, triage automatically, log lines, runs per hour, thresholds, mute rules), MCP server (with Connect your AI tool), pod logs, what it can read; Keychain selector: available, not available: no key can be saved and none is kept in memory, `docs/plans/decisions.md` W7 O3), AI tools (MCP server and CLI tools, see "AI tools (Wave 10)" below), agent access (real capability ids), workspaces, collections, audit, backup, security (lock; Lock selector: no system sign-in disables it with the reason), updates. A setting the app saves but does not apply is drawn disabled with the reason and a "Not applied yet" line, never enabled and inert: text size, row density and watch reconnect (Wave 7, `docs/interface-requests.md`). High contrast and a weekly update check are disabled with their reasons. Buttons, segments and the current nav item are weight 500 (Geist Medium); row names are 400 |
| Lock gate | `Ctrl+L`, idle timeout, or Settings > Security | Opaque, not dismissable (Esc and clicks do nothing); says why it locked, what keeps running (watches, forwards, terminals with their text hidden) and what it did (cancelled waiting confirmations, hid revealed values, stopped a running assistant question). Unlock with system sign-in. Mock states (Lock selector): after idle, Ctrl+L, sign-in cancelled, sign-in failed, no system sign-in (Settings > Security only). The lock hides the window; it is not a security boundary against someone with your account |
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
| `Ctrl+B` | Collapse the sidebar to icons, or expand it (W19 U21) |
| `Ctrl+,` | Settings |
| `Ctrl+Shift+L` | Theme |
| `Ctrl+L` | Lock |
| `Alt+1` ... `Alt+9` | Switch context |
| `N` | Namespace scope |
| `/` | Focus the list filter (any list screen with one); in the field, `Esc` clears it, a second `Esc` leaves it, `↓` or `Enter` moves to the rows |
| `O P D E H T F X` | Overview, Pods, Deployments, Events, Helm, Topology, Forwards, Problems |
| `W` | SRE agent (on the Logs screen `W` stays "wrap") |
| `↑` `↓`, `Enter` | Move through rows (the side pane follows), expand the pane to the full page |
| `L S Y`, `Del` | Logs, shell, YAML, delete (on a selected pod) |
| `Esc` | Close one thing per press: overlay, then the expanded page back to list and pane, then the pane; on an issue page, back to the SRE agent list |
| `Ctrl+W`, `Ctrl+F4` | Close the active tab (not in the terminal) |
| `Ctrl+Shift+T` | Reopen the last closed tab |
| `Ctrl+Tab`, `Ctrl+Shift+Tab`, `Ctrl+PgDn`, `Ctrl+PgUp` | Next and previous tab |
| `Ctrl+1` ... `Ctrl+8`, `Ctrl+9` | Tab N, last tab |
| `Ctrl+Shift+PgUp`, `Ctrl+Shift+PgDn` | Move the active tab |
| Middle click, right click on a tab | Close it, tab menu |
| `Ctrl+Shift+W` | Close the active dock tab (confirms a live or node-shell session) |
| `C` | Context switcher |
| `F5` | Refresh a snapshot, or reconnect now |
| `Ctrl+=`, `Ctrl+-`, `Ctrl+0` | Topology zoom in, out, fit (drag the background to pan) |

## Object side pane (every list that opens a detail)

Owner feedback after using the app on a real cluster: "when we click on a pod a right pane should open in
single click and double click should expand that pane; currently only double click works; the right pane
should be expandable." Applies to Pods, Deployments, Nodes, Secrets and the generic kind lists; the egui
build routes all of them through one container (`screens/side_pane.rs`), not a copy per screen.

**List -> side pane rule (owner, 2026-11-30):** every list opens details the way Pods do. A single click opens the right-hand
pane and the list stays visible; double click or the expand control shows the full details; Esc collapses, then closes. Deep
links: `#screen=<list>&gsel=<list>:<key>` for the pane, add `&pane=expanded` for full details. Applies to every Wave 11 list
and to Argo CD applications, Flux resources and Rollouts (Wave 10). The pane width clamp (up to 80%) belongs to the
resizable-panel change and is not touched here.
Deep links: `#screen=pods&sel=5` (open), `&pane=expanded`, `&paneW=560`, `#screen=nodes&gsel=nodes:1`, `&mockbar=0`
hides the state bar for screenshots.

| State | What is drawn |
| --- | --- |
| Closed | The list alone. Nothing selected. |
| Open | List (left, narrowed: `opt` and `narrow-hide` columns hidden, as in `.split`) and the pane (right, half the window since Wave 25; D14). The header row has the kind, an Expand button and Close. Header, actions and tabs are the detail's own (Pods: Overview, YAML, Events, Logs). |
| Expanded | The pane alone as the full detail page (Pods: the page double click opens today). The header row has Collapse and Close. |
| Narrow window (under 1240 px) | The pane takes the whole width and the list is behind it until Close or Esc. Expand and the resize handle are hidden (it is already the full width). |

- **Single click** on a row selects it and opens the pane. Clicking another row moves the pane to that object.
- **Double click** on a row, **Enter** on the selection, or the **Expand** button expands. **Collapse** returns to list
  and pane. A second click that lands on the pane (the list narrowed after the first click) within 400 ms and 6 px of the
  first still counts as the double click.
- **Esc** steps back one mode: expanded to list and pane, then pane to closed. **Close** (x) closes from either.
- **Arrows** move the selection and the pane follows, in every list. With nothing selected the first row is chosen.
- **Checkbox** (Pods): clicking it ticks the row and does not select or open anything.
- **Resize**: drag the pane's left edge. 320 to 720 px, at most 60% of the list area. Kept for the session across
  screens (`S.paneW`), not across restarts.
- Leaving the screen closes the pane (selection and pane are one thing).
- **Helm releases** use the same pane (`S.hsel` is the open release, `S.pane` the mode; before, the first release was
  always open at 480 px). Closed by default; `#screen=helm&hsel=payments-gateway` opens it, `&pane=expanded` expands it.
  Custom resources already used it (`S.gsel`, kind `crds`).
- **Pods checkbox column**: row boxes tick without opening the pane; the header box ticks every shown row. **Delete
  selected (N)** is off with nothing ticked and asks once per pod, each through the normal confirmation naming that one
  pod (A5: the confirmation is bound to its object); Cancel stops the rest, the unconfirmed pods stay ticked.
  **Columns** opens a popover of the optional columns (Memory, Node, Age) with a box each. Deep links `&chk=1,3`,
  `&colsOpen=1`, `&hideCols=mem,node`.
- Closing the pane clears the selection. The hint bar of every list says `Esc Close`.
- **Resizable panels, 80% limit** (owner request 2026-11-30): "panels ... always expandable ... stretchable to 80
  percent". The object side pane has a drag handle on the inner edge, at least 320 px and at most 80% of the
  content width, kept for the session (`S.paneW`). Deep link: `#screen=pods&sel=5&paneW=2000` (clamps to 80%).
  (The Assistant panel that shared this handle was removed on 2026-12-09.)
  No other panel is docked on the right (Settings and the dock are full width or bottom).

## Design decisions

- **Layout stays familiar, surfaces are quiet.** Cluster rail, kind sidebar, tabs, split detail
  panel and terminal dock, so every kind is one click away. The working surface is a raised white
  (dark: `#121519`) sheet with a 14px top-left radius, set into grey chrome (`#F5F6F8`, dark
  `#0C0E11`). Not derived from any Kubernetes desktop app's artwork (rule F5).
- **One accent, used sparingly.** Raspberry (`#B0236C`, dark `#F27AB9`) marks focus, the selected
  row, the current nav item and primary buttons. Status colours appear only as soft pills with a
  dot, never as large fills.
- **Type: Geist and Geist Mono.** Mono for hashes, images and YAML; tabular figures everywhere.
- **Icons: Phosphor regular.** Every nav item, rail button, row action and detail action has one.
  Row actions on Nodes and Deployments are icon buttons that appear on hover or selection, each
  with a title and an accessible name; each opens the confirmation (see below).
- **Overview uses ring gauges** for CPU and memory, and stat cards with an icon tinted by health.
  With no metrics server the rings are replaced by a "No usage figures" state, never 0%.
- **Signature: the freshness edge.** Every list and detail view shows its freshness in the header row (a dot,
  the state with its time, the count) and on the header's bottom edge: solid green when the watch is live,
  dashed amber when stale, dotted grey for a snapshot, dashed red when disconnected. This is rule A2 made
  visible; it is the one decorative element, so everything else stays quiet. Since Wave 18 the edge also carries the
  loading crest while a view has had no answer yet (see "Wave 18: loading"); the crest is the same element in motion, not a
  second decoration. (Until Wave 14 this was a
  full-width line under the header; see "Compact list header" below.)
- **The cluster rail is labelled.** Each item is a badge or icon with a short name under it. A
  cluster's badge sits in a health ring showing only what the app last saw: green live or healthy,
  red failing or disconnected, amber stale or signed out, grey when not opened. The current cluster
  sits on a raised card with a pill in its colour; protected clusters carry a lock.
- **Context is always on screen.** The rail tile, the sidebar header, every tab's mark, the scope
  chip and every confirmation carry the context's name and colour. Protected contexts add a
  lock and a tinted strip across the top.
- **Confirmations name the target.** Context, namespace, kind, name and effect, with the dry-run
  result before the real call (rules A4, A5). Switching context cancels a pending confirmation.
  Every change confirms, not only destructive ones (the product's promise: never change a cluster
  without the user's confirmation): Scale, Restart, Cordon and Uncordon open the same dialog with
  an info icon and a primary button; destructive actions keep the warning icon and the red button.
  Scale's form is the first step ("Next"), then the confirmation with the dry run.
- **Non-values look different from values.** Forbidden, no metrics, partial and empty each have
  their own wording and never render as zero or as an empty table.
- **Terminals are a dock, not a screen,** so a shell survives moving between screens.
- **AI proposes, people confirm.** The SRE agent's triage only labels an issue (Needs attention, Can
  wait, Noise) in the command's own words; the figures are KubeCortex AI's readings. Changes come from
  an AI tool through the MCP server and use the same confirmation as a human click (rule A10); on a
  production context they become pull request drafts (A11).
- **Web mode signs in through the cluster's identity provider and runs requests as you.** The server
  impersonates the signed-in user's name and groups; it holds no admin rights of its own. Approving is
  the normal confirmation (dry run, bound version, typed name on protected contexts) and one approval
  runs one change. The person who asked for a change cannot approve it (four eyes, owner decision
  with default on, `docs/plans/wave-9.md`). An approval whose object moved expires instead of running.
- **Lock hides, it does not guard.** It never claims to protect kubeconfig files or stop streams,
  and the typed-name rule on protected contexts is unchanged after unlocking.

- **The SRE twin and the Assistant panel were removed on 2026-12-09.** The SRE agent design
  (`docs/plans/2026-12-09-sre-agent-design.md`) replaces them; see "SRE agent (2026-12-09)". Wave sections
  below that mention the twin, incidents or the Assistant are kept as history; their deep links no longer open.

## egui notes

- Tokens at the top of the `<style>` block map one to one onto `kubecortex-app`'s theme module.
- Nothing needs blur or translucency. Shadows are one or two soft layers (egui `Shadow`); the
  protected strip's fade is a two-stop gradient mesh or a flat tint; ring gauges are painter arcs;
  the freshness line's dot is one animated circle (respect reduced motion).
- Loading skeletons (Wave 18): one screen-space gradient for every skeleton shape, its position one shared phase per
  frame; repaint at most about 30 fps while a skeleton is on screen and request no repaint when none is (10 fps for the
  reduced-motion pulse, none for static). See "Wave 18: loading".
- Hard widgets, each worth its own task: the YAML editor with diff and parse errors
  (`egui_code_editor` or a custom `TextEdit` layouter), the terminal (a VT parser such as `vte`
  plus a grid widget), the topology graph (a layered layout computed in `kubecortex-api`, drawn with the
  painter), and the 10,000-row virtualised table (`egui_extras::TableBuilder` with row
  virtualisation, rule D10).

## Web mode (Wave 9)

Selectors "Mode: web, in-cluster" (`mode=eks`), "Web: ..." (`web=in|page|busy|failed|expired|denied`)
and "Approvals: ..." (`apst=ok|self|taken|expired|declined|norole|nohelm|empty`; `self` also selects request
`a3`, `aprsel=a3`). Deep links, for example `#mode=eks&web=expired`, `#mode=eks&screen=approvals&apst=taken`,
`#mode=eks&screen=forwards`. Choosing a Web or Approvals state switches to web mode. The sign-in
states are derived in `render()`, so deep links work. Sign in on the page works (signing in, then signed
in after about a second); approve and decline (a reason is required) update the request and the queue
together. Not drawn: the identity provider's own page, a session renewing, per-namespace approver rules.

## Delivery (Wave 10)

Sidebar group "Delivery" (neutral name, P12): Delivery home, Argo CD applications, Flux resources, Rollouts. It reads the
Application, Kustomization, HelmRelease and Rollout kinds the cluster served when the context opened; sync, reconcile
and promote are the only writes, each through the normal confirmation (server dry run, then the request is written and
the tool's own controller decides the effect; every dialog says so). Selectors: "Delivery: ..." (`dv=all|notinst|forbid|mixed`:
all three found, Flux not installed with the CRD that was looked for, Rollouts list forbidden, both at once; Flux and
Rollouts screens draw the same not-installed or no-access panel, never an empty list) and "Argo sync: ..."
(`argosync=ok|refused`; refused disables Sync with the server's message). Not drawn: tree view of resources, refresh,
rollback, suspend and resume, abort. Rollouts became a list in Wave 11 (side pane rule); only checkout-web has full details.

| State | Deep link |
| --- | --- |
| Delivery home, three tools | `#screen=delivery` (`&dv=mixed` for one missing and one forbidden, `&dv=notinst`, `&dv=forbid`) |
| Argo CD list: every health (Healthy, Progressing, Degraded, Suspended, Missing, Unknown), every sync (Synced, OutOfSync, Unknown), and `Hibernating` shown as "Unsupported: Hibernating" with a notice | `#screen=argo-apps` |
| Same list with 3 rows ticked (bulk bar) | `#screen=argo-apps&asel=payments-gateway,cart-worker,fraud-score` |
| Application in the side pane (list stays visible) | `#screen=argo-apps&gsel=argo-apps:payments-gateway` |
| Application expanded: full details with Resources and History tabs | `#screen=argo-apps&gsel=argo-apps:payments-gateway&pane=expanded` |
| Application details, Resources tab, old page link (still works) | `#screen=argo-app&app=payments-gateway` |
| Application details, History tab | `#screen=argo-app&app=payments-gateway&asub=history` |
| Application details, health and sync Unknown with the condition | `#screen=argo-app&app=edge-proxy` |
| Sync confirmation (dry run passed, managed-object warning, controller note) | `#confirm=argo-sync&app=payments-gateway` |
| Sync confirmation, dry run refused | `#confirm=argo-sync&app=payments-gateway&argosync=refused` |
| Sync confirmation, bulk of 3 (per-application table) | `#confirm=argo-sync-bulk` |
| Flux list with a failing Kustomization in the side pane (`fsel` maps to the pane) | `#screen=flux&fsel=payments` or `#screen=flux&gsel=flux:payments` |
| Flux list with a suspended HelmRelease (Reconcile disabled with the reason) | `#screen=flux&fsel=ledger-sync` |
| Reconcile confirmation | `#confirm=flux-reconcile&fsel=payments` |
| Flux not installed / Rollouts forbidden (screen level) | `#screen=flux&dv=notinst`, `#screen=rollout&dv=forbid` |
| Rollouts list (3 rollouts: canary paused with failing analysis, canary complete, blue-green waiting) | `#screen=rollout` |
| Rollout in the side pane | `#screen=rollout&gsel=rollout:search-api` |
| Rollout details expanded: paused at step 2 of 5, analysis failing (the former page) | `#screen=rollout&gsel=rollout:checkout-web&pane=expanded` |
| Promote confirmation (red: the analysis is failing) | `#confirm=rollout-promote` |
| "Managed by" chip and notice on Deployment details (Argo CD for payments-gateway and cart-worker, Flux for checkout-api) | `#screen=deployments&gsel=deployments:2` |

Add `&theme=dark` and `&mockmin=1` for screenshots. A health or sync value outside the known set is shown as reported,
as "Unsupported: <value>", with no colour or meaning (A3); a tool that cannot be listed is never counted as healthy (A1).
Data is fictional (git.example.com repositories, staging-eu, payments, checkout).

## Scaling and Secret sync (Wave 11)

Sidebar group "Scaling" (neutral name, P12): Scaling home, KEDA scalers, Vertical recommendations, Karpenter. "Secret sync"
sits under Config next to Secrets. Reads HPA v2, KEDA, VPA, Karpenter and External Secrets kinds found when the context
opened. Writes (pin replicas, pause and resume, protect from disruption, force refresh, create from template) go through the
normal confirmation: server dry run, then KubeCortex AI writes the request and the controller decides the effect; every dialog
says so. Every chain link names the field it came from; a link that cannot be established is drawn as "Not established"
with the reason, never matched by name. Selectors: "Scaling: ..." (`scl=all|nokeda|nokarp|novpa|forbid`), "Scaling chain:
..." (`chain=ok|broken`), "KEDA: ..." (`kedast=active|paused`), "Secret sync: ..." (`eso=ok|v1beta1|notinst`); the existing
"No metrics server" selector (`metrics=none`) drives the metrics-server-absent HPA state.

| State | Deep link |
| --- | --- |
| Scaling home: four tools found, attention list, workloads with scaler, current, desired, min, max | `#screen=scaling` |
| KEDA not installed / Karpenter not installed / VPA CRD absent / HPA list forbidden | `#screen=scaling&scl=nokeda`, `&scl=nokarp`, `&scl=novpa`, `&scl=forbid` |
| Workload row in the side pane (tiles, scalers, chain) | `#screen=scaling&gsel=scaling:orders-worker` |
| Scaling chain: ScaledObject, HPA, Deployment, pending pods (scheduler reason), NodeClaim, NodePool | `#screen=scaling&gsel=scaling:orders-worker&pane=expanded` |
| Chain with links not established (reasons, ghost nodes) | `#screen=scaling&gsel=scaling:orders-worker&pane=expanded&chain=broken` |
| Chain when Karpenter is not installed | `#screen=scaling&gsel=scaling:orders-worker&pane=expanded&scl=nokarp` |
| VPA workload chain: pod pending, no NodeClaim (NodePool at its limit) | `#screen=scaling&gsel=scaling:fraud-score&pane=expanded` |
| Replica history: observed while open, two unknown gaps | `#screen=scaling&gsel=scaling:orders-worker&pane=expanded&csub=history` |
| HPA in the side pane | `#screen=hpa&gsel=hpa:0` |
| HPA details: Resource, ContainerResource, Pods, Object, External; behaviour; conditions with ScalingLimited True | `#screen=hpa&gsel=hpa:0&pane=expanded` |
| HPA with no metrics server (unknown values, ScalingActive False as reported) | `#screen=hpa&gsel=hpa:0&pane=expanded&metrics=none` |
| HPA owned by a ScaledObject (External metrics) | `#screen=hpa&gsel=hpa:3&pane=expanded` |
| VPA list and pane / expanded: lower, target, upper per container, update mode, a container with mode Off | `#screen=vpas&gsel=vpas:fraud-score` (`&pane=expanded`) |
| KEDA list (ScaledObjects, trigger authentications) and ScaledObject pane | `#screen=keda&gsel=keda:so.orders-worker` |
| ScaledObject expanded: rabbitmq, cron and prometheus triggers with health, conditions | `#screen=keda&gsel=keda:so.orders-worker&pane=expanded` |
| ScaledObject paused | `#screen=keda&gsel=keda:so.orders-worker&pane=expanded&kedast=paused` |
| TriggerAuthentication (Secret names and keys only) | `#screen=keda&gsel=keda:ta.orders-queue-auth` |
| Karpenter: NodePools limits vs usage (general at its limit), pending pods with reasons, NodeClaims with conditions | `#screen=karpenter&gsel=karpenter:np.general` |
| NodeClaim launching / NotReady | `#screen=karpenter&gsel=karpenter:nc.burst-q9w4z`, `&gsel=karpenter:nc.general-v7n3t` |
| Pending pod with Karpenter's reason | `#screen=karpenter&gsel=karpenter:pod.fraud-score-1` |
| Node protected from disruption / not protected | `#screen=nodes&gsel=nodes:1`, `#screen=nodes&gsel=nodes:0` |
| Secret sync list: store not ready, failing ExternalSecret, stale refresh, stores | `#screen=esync` |
| ExternalSecret pane / trace (store, ExternalSecret, Secret key names, pods) | `#screen=esync&gsel=esync:es.payments-gateway-db` (`&pane=expanded`) |
| Stale ExternalSecret, keys Unsupported (dataFrom) | `#screen=esync&gsel=esync:es.orders-queue&pane=expanded` |
| SecretStore not ready | `#screen=esync&gsel=esync:st.vault-payments` |
| External Secrets not installed / served only as v1beta1 | `#screen=esync&eso=notinst`, `#screen=esync&eso=v1beta1` |
| Create from template (YAML editor) | `#screen=esync-new` |
| "Synced by" chip and notice on Secret details | `#screen=secrets&gsel=secrets:0` |
| Pin replicas confirmation: names the HPA (owned by the ScaledObject) and the Flux chip that will override it | `#confirm=pin-replicas` |
| Pause / resume confirmation (managed-by warning) | `#confirm=keda-pause`, `#confirm=keda-resume&kedast=paused` |
| Protect from disruption / allow disruption confirmation | `#confirm=karp-protect`, `#confirm=karp-unprotect` |
| Force refresh / create ExternalSecret confirmation | `#confirm=esync-refresh`, `#confirm=esync-create` |

Add `&theme=dark` and `&mockmin=1` for screenshots. Not drawn: ScaledJob details, ClusterSecretStore, ClusterExternalSecret,
PushSecret, editing HPA min and max in place, Karpenter NodeClass details, Prometheus history. Open question: the pod to
NodeClaim link uses Karpenter's `Nominated` event (an event, not a field, and events expire); the chain marks it so, and
the engine must decide whether that is acceptable evidence. Fixture notes: orders-worker, search-indexer, the KEDA HPA row
and payments-gateway's HPA are new mock objects; the Scale form now names that HPA instead of "none found".
Data is fictional (example.com hosts, vault.example.com, staging-eu).


## UX recheck (2026-11-30)

The owner's real-cluster test asked where the tab close was. Full list, severities and app tasks:
`docs/plans/ux-recheck.md`. Counts: 3 blockers, 14 majors, 16 minors, plus 2 fixed on another branch. Each id
below links to its drawn state (open in a fresh tab; add `&theme=dark&mockmin=1` for screenshots).

| Id | Sev | Mock |
| --- | --- | --- |
| UXR-T1 close on every tab, last tab closable | blocker | `#screen=pods&tabs=many`, `#tabs=none` |
| UXR-T2 tab overflow: chevrons, fade, tab list | blocker | `#screen=pods&tabs=many`, `#screen=pods&tabs=many&tabmenu=list` |
| UXR-T3 tab shortcuts | major | `#keys=1` |
| UXR-T4 tab menu | major | `#screen=pods&tabmenu=ctx` |
| UXR-T5 preview tab (italic, replaced on navigation) | major | `#screen=pods&tabs=many` |
| UXR-T6 pinned tab | minor | `#screen=pods&tabs=many` |
| UXR-T7 reorder | minor | drag a tab; keys in `#keys=1` |
| UXR-T8 middle ellipsis and tooltip | minor | `#screen=pods&tabs=many` |
| UXR-T9 tab set per context | minor | not drawn |
| UXR-K1 close on every dock tab, menu, confirm | major | `#screen=pods&dock=1&dockmenu=1`, `#screen=pods&dock=1&dockclose=2`, `#screen=pods&dock=1&dockclose=1` |
| UXR-K2 dock resize and maximise | major | `#screen=pods&dock=1&dockH=420`, `#screen=pods&dock=1&dockmax=1` |
| UXR-K3 no-shell card instead of a raw error | major | `#screen=pods&term=noshell` |
| UXR-K4 ended session: Reconnect, Close tab | minor | `#screen=pods&term=ended` |
| UXR-K5 empty dock bar | minor | `#screen=pods&dock=1&dockclosed=0,1,2` |
| UXR-C1 long cloud context names | blocker | `#screen=pods&ctxset=long&ctxcur=0`, `#screen=pods&ctxset=long&ctxcur=7`, `#screen=pods&ctxset=long&ctxsw=1` |
| UXR-C2 distinct rail labels and initials | major | `#screen=pods&ctxset=long` |
| UXR-C3 context switcher (key `C`) | major | `#screen=pods&ctxsw=1` |
| UXR-C4 rail scrolls, bottom group stays | minor | `#screen=pods&ctxset=long` |
| UXR-F1 labelled Refresh / Reconnect | major | `#screen=pods&fresh=snapshot`, `&fresh=stale`, `&fresh=down` |
| UXR-F2 name the subject of freshness | minor | not drawn |
| UXR-F3 status bar freshness is a button | minor | `#screen=pods&fresh=stale` |
| UXR-P1 Topology details only on selection, with Close | major | `#screen=topology&tsel=none`, `#screen=topology` |
| UXR-P2 one-line limit banner | minor | not drawn |
| UXR-O1 Topology pan, zoom, fit | major | `#screen=topology&tzoom=150` |
| UXR-O2 readiness pill, middle ellipsis, tooltip | major | `#screen=topology&names=long` |
| UXR-L1 middle ellipsis for object names | major | `#screen=problems&names=long` |
| UXR-L2 column sort (resize not drawn: drag a header edge, double click to fit) | major | `#screen=pods&sort=-rs`, `#screen=pods&sort=name` |
| UXR-L3 log wrap | minor | already in the mock (`W`) |
| UXR-L4, L5, G2, G3 | minor | not drawn |
| UXR-G1 letter keys ignore modifiers (mock bug) | minor | any screen, Ctrl+T does nothing |

Notes:
- The browser keeps `Ctrl+W`, `Ctrl+Shift+T` and `Ctrl+Tab` for itself, so the mock may not receive them. The
  tab menu (right click) offers the same commands as clicks. The app gets them.
- The side-pane grip and the 80% panel width are drawn on another branch; this section does not touch them.
- Sorting is stable (rule A7): equal keys keep the list order.

## Compact list header and list filter (Wave 14, 2026-11-30)

Owner, on the Rollouts list: "can we fix these at the top ... lot of wastage in space also need to give the option
to user to search pods/namespaces". Before: a group breadcrumb line, the title with the scope chips, then a full-width
freshness line carrying a short label, then the toolbar with an inert search field: about 200 px from the tab strip
to the table header on Pods, 130 px on Rollouts. After: one header row; the table header moves up 57 px on Pods and
55 px on Rollouts at 1440x900 (`design/mock-shots-w14/`).

- **One row** (`header()`): breadcrumb (only when it is navigation, see below), title, context chip, namespace chip,
  the list filter, then on the right the freshness state and the screen's own actions (Columns, Promote, Apply).
- **Breadcrumb.** A plain group label (Workloads, Cluster, Config, Tools ...) is dropped: the sidebar group and the
  tab already say it. A breadcrumb with links (Delivery, `Deployments / payments / payments-gateway`) is navigation
  and is folded into the row in front of the title. Other text in that slot stays in the row.
- **Freshness, short form in the row:** `● Live · 15 pods`; `● Stale since 14:02:10 (4 min) · 15 pods` with
  Reconnect now; `○ Snapshot 14:05:22 (4 min ago, no watch) · 4 nodes` with Refresh F5; `● Disconnected at 14:06:02 ·
  15 pods` with Reconnect. Stale and disconnected keep their full sentence on a slim second line ("The watch
  dropped; reconnecting, attempt 3 ... Rows show the last state seen, not the cluster now."), so a dropped watch
  never reads as live and never loses its drop time. The header's bottom edge carries the state's line style. The
  freshness element is `role="status"` with an accessible name that states the whole short form.
- **Filter field** (`#lf`, accessible name "Filter <kind>"): on Pods, Deployments, Nodes, Namespaces, Rollouts and
  every generic kind list (StatefulSets to Roles). It matches the name, and the namespace when the list spans
  namespaces (scope is all or more than one namespace; placeholder "Filter by name or namespace", else "Filter by
  name"); case is ignored; display only (rule C5), so the count in the freshness state stays the watch's count. While
  it has text, the field shows "5 of 15" and a clear button. `/` focuses it; `Esc` clears, a second `Esc` leaves
  it (and only a further `Esc` closes a pane); `↓` or `Enter` moves to the first row. Select all on Pods ticks only
  the pods shown. Events, Custom resources and Logs keep their own filter fields.
- **Scope of a filter:** per screen and per context (keyed by both), so it never follows you to another tab or to
  another context; coming back to the same context and screen finds it again.
- **No rows match:** only when the list has rows and the filter hides all of them: "No rollouts match
  “zz-nothing”. The list has 3 rollouts; the filter hides all of them. This is the filter, not an empty cluster."
  with Clear filter (Esc). It never stands in for the empty, forbidden, partial or not-installed states.
- **Namespace picker filter** (a second reading of "search namespaces"): the Namespace scope dialog (`N`) opens with
  a "Filter namespaces" field focused; rows that do not match hide, ticked namespaces stay ticked and Apply uses
  every tick; "No namespaces match" when none does. Shot: `after-ns-picker-filter.png`.
- **Pods toolbar** keeps its own row for the status segments, Columns and Delete selected; on other lists Columns
  moved into the header row, so they have no toolbar row.
- Deep links (add `&theme=dark&mockmin=1` for screenshots): `#screen=pods`, `#screen=rollout`,
  `#screen=pods&q=checkout` (filtered), `#screen=rollout&q=zz-nothing` (no rows match), `#screen=statefulsets&q=ledger`
  (name or namespace), `#screen=pods&fresh=stale`, `&fresh=down`, `#screen=nodes&fresh=snapshot`.
- For the egui build: the title row lives in the app's content slot while the screens start at the freshness line,
  so this design moves the freshness state and the filter into the content slot's row (one shared header, not a
  per-screen copy). The Argo CD, Flux, Secrets and Helm lists got the filter field in Wave 15 (next section). Topology's "Connecting" line and the
  Twin header keep the old full-width line.

## List filter on Argo CD, Flux, Secrets and Helm (Wave 15, 2026-12-01)

The four lists that had the compact header but no filter field get the same field (`#lf`), the same "N of M" and
clear button, the same keys (`/`, `Esc` twice, `↓`/`Enter`), the same per context and screen memory, and the same
"No <kind> match" state. In the mock these four lists are not narrowed by the namespace scope, so the field matches
the namespace column always, and "No ... match" never says "in <namespace>" (`noMatch(noun, total, false)`). Argo CD
and Flux list every namespace by design. For Helm and Secrets this is a mock limitation (their empty and forbidden
states already speak of the chosen namespaces): in the app they follow the namespace scope, and there the Wave 14 rule
holds, the namespace is matched only while the list spans more than one namespace. The placeholder
names what is matched. Case is ignored; display only (rule C5): the count in the state stays the full count.

| Screen | Filter matches | Placeholder | Decisions |
| --- | --- | --- | --- |
| Argo CD applications | name, project, destination namespace | Filter by name, project or namespace | Every Application lives in `argocd`, so its own namespace would match all rows; the destination namespace is what people search for. Ticks on rows the filter hides stay ticked (as in the namespace picker) and the toolbar says so: "2 selected, 1 hidden by the filter"; "Sync 2 applications" still means both, and the confirmation lists each name. The unknown-value notice stays above the list whatever the filter hides. |
| Flux resources | name, kind, namespace | Filter by name, kind or namespace | Kind is matched so "helmrelease" or "kustomization" narrows by kind. The "1 failing, 1 suspended" notice keeps counting the whole list. Not installed and forbidden (`toolGateScreen`) have no field. |
| Secrets | name, type, namespace | Filter by name, type or namespace | Never key names, never values: only what the row shows is matched ("password" matches nothing, as the shot shows); a line under the list says so. Type lets "service-account" or "basic-auth" find Secrets by type when the name does not say it. The forbidden state has no field. The mock list grows from 3 to 14 fictional rows so it agrees with the "14" in the sidebar and the header (the header now reads the row count); each added row's pane lists key names that agree with its Keys count (`SECRET_META`). Rows keep their index key, so a filtered row opens its own Secret. Helm storage Secrets (`helm.sh/release.v1`) are left out of the mock list: whether they get a Reveal is a separate question. |
| Helm releases | release name, chart, namespace | Filter by release, chart or namespace | Field only on the list: the forbidden and empty states have none. The unreadable release (`helm=unreadable`) matches on its name and namespace only (its chart is unknown) and counts in "N of M"; its notice stays above the list. As on Pods, an open release stays open in the pane when the filter hides its row. |

Deep links (add `&theme=dark&mockmin=1`): `#screen=argo-apps&q=pay&asel=payments-gateway,cart-worker`,
`#screen=argo-apps&q=zz-nothing`, `#screen=flux&q=helmrelease`, `#screen=flux&q=zz-nothing`, `#screen=secrets&q=tls&gsel=secrets:3`,
`#screen=secrets&q=service-account`, `#screen=secrets&q=password`, `#screen=helm&q=pay`, `#screen=helm&q=zz-nothing`,
`#screen=helm&helm=unreadable&q=batch`.

Shots in `design/mock-shots-w15/`, 1440x900, dark, taken with headless Chrome from `file://` (the app's built-in
browser pane refused `file://` paths):

- Before: `before-argo-apps.png`, `before-flux.png`, `before-secrets.png`, `before-helm.png`.
- After, no text: `after-argo-apps.png`, `after-flux.png`, `after-secrets.png`, `after-helm.png`.
- After, filtered: `after-argo-apps-filter.png` (with a ticked row hidden), `after-flux-filter.png`,
  `after-secrets-filter.png` (a filtered row open in the pane), `after-secrets-type.png`, `after-helm-filter.png`, `after-helm-unreadable-filter.png`.
- After, no rows match: `after-argo-apps-nomatch.png`, `after-flux-nomatch.png`, `after-secrets-nomatch.png` (a key
  name, which is never matched), `after-helm-nomatch.png`.

For the egui build: the field comes through the shared header, as in Wave 14; each of these screens supplies its
own match fields. The Wave 11 screens (Scaling, KEDA, Karpenter, Secret sync) got the field in Wave 17, and VPA
after it (owner approval 2026-12-01, next section).

## Wave 17: bulk sync on protected contexts, list keys on Namespaces (2026-12-01)

**No bulk sync on a protected context** (owner decision 2026-12-01). Until now "Sync N applications" on a protected
context opened the bulk confirmation, which sent nothing and told the user to sync each application on its own. Now the
Argo CD applications list on a protected context has no bulk sync at all: no tick column, no "N selected" toolbar,
no "Sync N applications" and no Clear (the ticks fed only the bulk sync, so they would be dead controls). One muted
line takes the toolbar's place: "Sync several at once: not offered on production. Sync each application on its own;
each asks for its name typed." Each row's Sync and the pane's Sync stay, and go the protected route (A11: an Argo CD
sync applies only what Git holds, confirmed with the name typed). `#confirm=argo-sync-bulk` does not open on a
protected context. Unprotected contexts are unchanged.

**List keys on Namespaces.** `↑`/`↓` move a row selection over the rows as shown (sorted and filtered), stopping at
the first and the last; with nothing selected `↓` picks the first. Namespaces has no pane, so `Enter` does what a click
on the row does: scope to the selected namespace. The arrows never change the scope. Hint bar: `↑↓ Rows`,
`Enter Scope to it`, `/ Filter`. Rollouts already had the list keys in the app (the generic lists' bar: `↑↓ Rows`,
`Enter Open`, `Esc Close`, `/ Search`); the mock's Rollouts bar now shows them too instead of the overview's. Its
`/ Search` copies the app's shared generic-list word, beside a field named "Filter rollouts": left open.

Open difference, filter field: in the mock, `↓` or `Enter` in any list's filter field leaves it and selects the first
row (the field's keydown handler), so it reaches Namespaces too. In the app the Wave 14 lists (Pods, Deployments,
Nodes, Namespaces, Rollouts, the generic lists) keep the field's `↓`/`Enter` to the field, as built; only the Wave 15
lists (Argo CD, Flux, Secrets, Helm) move to the rows. Wave 17 keeps Namespaces and Rollouts with the other Wave 14
lists.

Deep links (add `&theme=dark&mockmin=1`): `#screen=argo-apps&ctx=prod-payments`,
`#screen=argo-apps&ctx=prod-payments&confirm=argo-sync-bulk` (stays closed),
`#screen=argo-apps&asel=payments-gateway,cart-worker` (unprotected, unchanged), `#screen=namespaces&nssel=payments`,
`#screen=rollout&gsel=rollout:checkout-web`.

Shots in `design/mock-shots-w17/`, 1440x900, dark, taken with local headless Chrome from the `file://` path (command
as in the Wave 16 section):

- `b01-argo-bulk-protected-hidden.png`: prod-payments, no tick column, no bulk toolbar, the one-line reason.
- `b02-argo-bulk-unprotected-shown.png`: staging-eu, two ticked, "Sync 2 applications" and Clear as before.
- `b03-argo-bulk-protected-deeplink-closed.png`: the bulk confirmation deep link on prod-payments opens nothing.
- `k01-namespaces-row-keys.png`: Namespaces with payments selected and the new hint bar.
- `k02-rollouts-row-keys.png`: Rollouts with a row selected and the list keys in the hint bar.

## UX review, Wave 12 (2026-11-30)

Full list with states, reasons and app status: `docs/plans/ux-review-w12.md`. What changed in the mock:

- Dialogs never run past the window: header and footer stay, the body scrolls (`#confirm=argo-sync-bulk` at 1024x700).
- Pods on a protected context: "Delete selected" disabled with the A11 reason; hint bar without `Del` and `S`
  (`#screen=pods&ctx=prod-payments&chk=1,3`). Other lists have no "Delete selected" (no checkbox column).
- Events: All by default; the Reasons panel is built from the listed events (`#screen=events`).
- Helm pane header names the context; Helm and PR draft diffs wrap (`#screen=helm&hsel=payments-gateway`).
- Under 1240 px: more `narrow-hide` columns (Nodes, Forwards), usage bars hidden with figures kept,
  Settings rows stacked, freshness label wraps. Beside the side pane the CPU bar is hidden too.
- Detail fact values wrap instead of being cut; Git hosts nav icon.

## AI tools (Wave 10)

Two features under Settings > AI tools. Rules: A4, A10 (the MCP server only reads and proposes; a
proposal goes through the same confirmation as a human's click), D6 (the MCP server listens on
loopback or a Unix socket only, off by default, started by the user), D7 (tokens are shown once,
then masked; the activity log holds no tokens or values). All names are fictional placeholders
(`editor`, `my-ai-cli`, `other-ai-cli`); no brand names or logos. No new keyboard keys.

- **MCP server**: off by default. While a client is connected, the title strip and status bar say
  "An AI client is connected" with one-click Stop. A client proposal opens the normal confirmation
  dialog with the line "Proposed by editor through MCP"; Esc or Later keeps it waiting (badge),
  Decline tells the client. Stopping the server cancels a waiting proposal.
- **CLI handoff** ("Ask in your AI CLI") from the pod, deployment and Problems panes and
  the palette. The CLI runs with the user's own Kubernetes rights, outside KubeCortex AI's confirmation;
  the dialog says so, and a protected context needs the typed name. KubeCortex AI writes a kubeconfig
  scoped to one context (mode 0600, deleted when the tab closes), never downloads a tool, and only
  checks PATH in "Detect installed".

Deep links (add `&theme=dark&mockmin=1` for screenshots). Every state is also in the "Mock states"
panel: the MCP, MCP tab, MCP proposal, MCP address, MCP tools, CLI tools, CLI detect, CLI form,
Handoff, Handoff step and AI tab selectors (the entry-point states use the existing screen and
selection; web mode uses the existing mode selector).

| State | What it shows | Deep link |
| --- | --- | --- |
| mcp-01-off | Settings > AI tools > MCP server, off by default: Start button, nothing listening, no contexts exposed | `#screen=settings&setPane=mcp` |
| mcp-02-contexts-none | Exposed contexts while off: every context opt-in, none ticked, production (protected) marked | `#screen=settings&setPane=mcp&mcptab=contexts` |
| mcp-03-started-token-once | Just started: local address 127.0.0.1:47615, new client token shown once with Copy, client config JSON | `#screen=settings&setPane=mcp&mcp=new` |
| mcp-04-socket | Same, Unix socket transport (`/run/user/1000/kubecortex/mcp.sock`) | `#screen=settings&setPane=mcp&mcp=new&mcptr=sock` |
| mcp-05-connected-server | Running with client "editor" connected; token masked (Copy disabled, Rotate offered) | `#screen=settings&setPane=mcp&mcp=running` |
| mcp-06-contexts | Exposed contexts: kind-dev and staging-eu ticked, prod-payments marked protected and not exposed | `#screen=settings&setPane=mcp&mcp=running&mcptab=contexts` |
| mcp-07-tools-read | Tool list, read tools, with the backend capability each uses | `#screen=settings&setPane=mcp&mcp=running&mcptab=tools` |
| mcp-07b-tools-propose | Tool list, propose tools; shells, port forwards and secret reveals listed as not offered | `#screen=settings&setPane=mcp&mcp=running&mcptab=tools&mcptools=propose` |
| mcp-08-clients | Connected clients with Disconnect | `#screen=settings&setPane=mcp&mcp=running&mcptab=clients` |
| mcp-09-activity | Activity log: time, client, tool, target, result (no tokens or values, D7) | `#screen=settings&setPane=mcp&mcp=running&mcptab=activity` |
| mcp-10-indicator-pods | Title strip and status bar "An AI client is connected", one-click Stop server | `#screen=pods&mcp=running` |
| mcp-11-indicator-prod-badge | Indicator on a protected context with a waiting proposal badge | `#screen=pods&ctx=prod-payments&mcpprop=queued` |
| mcp-12-proposal-waiting | Proposal from the client in the normal confirmation dialog, origin line "Proposed by editor through MCP", Later and Decline | `#screen=pods&mcpprop=waiting` |
| mcp-13-proposal-badge | Proposal left waiting (Esc/Later): badge on the indicator | `#screen=pods&mcpprop=queued` |
| mcp-14-proposal-confirmed | Proposal confirmed by the human; activity log row | `#screen=settings&setPane=mcp&mcptab=activity&mcpprop=confirmed` |
| mcp-15-proposal-declined | Proposal declined; the client is told; activity log row | `#screen=settings&setPane=mcp&mcptab=activity&mcpprop=declined` |
| mcp-16-refused | Client asked for a context that is not exposed: refused, logged | `#screen=settings&setPane=mcp&mcp=refused&mcptab=activity` |
| mcp-17-stopped-while-connected | Server stopped while a client was connected: client disconnected and told, its waiting proposal cancelled, nothing ran | `#screen=settings&setPane=mcp&mcp=stopped` |
| mcp-18-port-in-use | Start failed: port 47615 in use, choose another port or the socket | `#screen=settings&setPane=mcp&mcp=port` |
| mcp-19-token-rotated | Token rotated: new token shown once, old one rejected, client must update its config | `#screen=settings&setPane=mcp&mcp=rotated` |
| mcp-20-web-mode | Web (EKS) mode: MCP server not offered, with the reason | `#screen=settings&setPane=mcp&mode=eks` |
| cli-01-settings | Settings > AI tools > CLI tools: the user's commands (generic placeholders), add, edit, remove, Detect installed | `#screen=settings&setPane=cli` |
| cli-02-detect | Detect installed result: PATH checked only, nothing downloaded; found and not found rows | `#screen=settings&setPane=cli&clidetect=1` |
| cli-03-edit | Editing a tool: name, command, placeholders `{prompt}` `{mcp_config}` `{context}`, not run through a shell | `#screen=settings&setPane=cli&cliedit=0` |
| cli-04-none | No tools configured: empty state with Add a CLI tool | `#screen=settings&setPane=cli&cli=none` |
| cli-05-add | Add form on the empty list | `#screen=settings&setPane=cli&cli=none&cliedit=new` |
| cli-06-entry-pod-pane | Entry point: "Ask in AI CLI" in the pod side pane | `#screen=pods&sel=5` |
| cli-07-entry-deployment-pane | Entry point: deployment side pane | `#screen=deployments&gsel=deployments:2` |
| cli-08-entry-problems | Entry point: AI CLI button on each Problems row | `#screen=problems` |
| cli-10-handoff-pod | Handoff dialog: tool, context, scoped kubeconfig (0600 temp file, deleted when the tab closes), starter prompt, MCP option (server off), own-rights warning | `#screen=pods&sel=5&handoff=pod` |
| cli-11-handoff-pod-mcp | Same with the MCP server running and "Also connect the KubeCortex AI MCP server" ticked | `#screen=pods&sel=5&handoff=pod&mcp=running&hmcp=1` |
| cli-12-handoff-workload | Handoff from a deployment | `#screen=deployments&gsel=deployments:2&handoff=workload&hsrc=payments-gateway` |
| cli-13-handoff-problem | Handoff from a Problems row | `#screen=problems&handoff=problem&hsrc=Deployment/ledger-sync-api` |
| cli-15-handoff-prod-confirm | Removed. A protected context gets no typed-name step; the handoff is disabled instead (A11) | none |
| cli-16-handoff-palette | Handoff from the palette ("Ask in your AI CLI") | `#screen=overview&handoff=palette` |
| cli-17-handoff-no-tool | Handoff with no tool configured: empty state with Add a CLI tool | `#screen=pods&sel=5&handoff=pod&cli=none` |
| cli-18-tab-running | Result: dock tab "AI: my-ai-cli (staging-eu)" running | `#screen=pods&aitab=running&dockH=380` |
| cli-19-tab-not-found | Command not found on PATH: nothing started, no kubeconfig written | `#screen=pods&aitab=notfound&dockH=380` |
| cli-20-tab-exited | Tool exited (code 0): the kubeconfig stays until the tab closes | `#screen=pods&aitab=exited&dockH=380` |
| cli-21-tab-close-confirm | Closing a running AI tab: ends the tool and deletes the kubeconfig | `#screen=pods&aitab=running&confirm=dockclose-ai` |

Open questions for the owner:

- Copy is disabled once a token is masked (only a hash is kept); is Rotate the only recovery?
- Esc/Later on an MCP proposal keeps it waiting rather than declining it.
- "Also connect the KubeCortex AI MCP server" never starts the server; it is disabled while the server is off.
- Pod shell, node shell, port forward and Secret/Helm value reveals are not offered over MCP.
- MCP clients while the app is locked are not drawn.
- "Production" is the existing protected flag.
- The CLI handoff sits outside A10 (it is the user's own tool, like the local terminal); the CLI may
  reach its own cloud service (D6 covers KubeCortex AI itself).
- The scoped kubeconfig carries a token if the user's kubeconfig stores one.

## Production is PR-only (A11)

Owner decision, 2026-11-30 (rule A11 in `docs/engineering-rules.md`). A protected context (`protected:
true`, the existing production flag) gets no direct write from KubeCortex AI. Every write to it (scale, a
proposal from the MCP client) becomes a pull request draft against the Git source that
owns the object. Since 2026-12-12 there is no pull-request flow: the change is only prepared for Git (below). Rules: A4 (a write is confirmed), A10 (the MCP server only proposes), A11. Fictional
names only: `git.example.com`, `platform/cluster-config`, `platform/payments-deploy`, `payments-gateway-prod`.

### No pull-request flow (2026-12-12)

The owner chose no pull-request flow: KubeCortex AI opens no pull request, creates no branch, makes no commit
and shows no file diff. A production change ends in the prepared-for-Git notice the app draws (its
`Stage::Drafted`, `crates/kubecortex-app/src/confirm/ops_w40_view.rs`), and the mock now draws exactly that. The
old pull request dialog was removed from the mock: its file diff, the "Several files match" picker, the
Branch, Pull request title and Pull request body fields, Copy patch, Create branch and commit (and its git
commands), Open pull request and Push and open pull request, the "Connect a Git host" hints and the Link a
repository button inside it, with the `openProdPr`, `openProdPr40`, `prodBody` code, the `PR_JOB` data and the
`prodpick` key. Settings > Clusters > Linked repositories stays (the app has it); the Link a repository
form's hint no longer mentions a commit. Settings > Git hosts was removed too (below).

### No Git hosts pane (2026-12-12)

With no pull-request flow nothing would use a Git host token, so Settings > Git hosts is gone from the mock
and the app: its `SET_PANES.githosts` entry and nav item (with its `git-pull-request` icon), `githostsPane()`,
the `S.ghost` state with its `ghostconnect` and `ghostremove` acts, and the `githosts` value of the `prodpr`
mock key. A stale `#setPane=githosts` link opens Appearance. Linked repositories (Settings > Clusters) stay:
they name the Git source a change would go to and need no token. The production notice is unchanged:
"Production changes go through a pull request", prepared for Git, "Nothing is applied to ...", and the
delivery tool applies the change after a merge. An app whose settings still hold the old pane's `[git_hosts]`
table removes its token from the system keychain at start, then drops the table.

What each production write draws now:

- **Suspend, Resume and Set image** (`openProdDraft`, shared, as in the app): title "Production changes go
  through a pull request", subtitle "<context> is protected. KubeCortex AI does not apply this change; it
  prepares it for Git.", the target (context, namespace, kind, name), an info notice with "Title: ..." and
  one "Change: ..." line per field, an info notice with where it goes ("Goes to Git through Argo CD
  Application ... (found by <label>=<value>).", or "Goes to <repo url>, file <path>, against <branch>.", or
  "Several places could take this change; KubeCortex AI does not choose one:" with one line per candidate),
  and the muted line "Nothing is applied to <context/namespace/name>. ...". With no Git source it is one bad
  notice with the engine's reason. The only button is Close. Set image shows its form first, as the app does.
- **Scale**: the app drafts nothing for Scale. The Scale confirmation is refused by the engine before any dry
  run ("Scale deployment?", "This cannot be confirmed.", the A11 refusal in a bad notice, "Nothing was
  changed."), with Cancel and the Scale button off.
- **A proposal from an MCP client** on a production context never reaches a dialog: it is kept as a draft
  and Settings > MCP > Activity shows "Kept as a pull request draft (production); never run here".
- Restart, roll back, delete, cordon, uncordon, drain, evict, pod and node shell, the AI CLI handoff and
  "Apply directly" are not offered, as before. **Turn off production** (Settings > Clusters) is unchanged.

Deep links (add `&theme=dark&mockmin=1` for screenshots). Also in the "Mock states" panel as
"Production", plus the Linked repositories section of Settings.

| State | What it shows | Deep link |
| --- | --- | --- |
| prod-01-draft-argo | Set image of payments-gateway on prod-payments: prepared for Git, Argo CD Application source | `#screen=deployments&ctx=prod-payments&gsel=deployments:2&prodpr=draft` |
| prod-02-draft-linked | The same, found by the linked repository cluster-config | `#screen=deployments&ctx=prod-payments&gsel=deployments:2&prodpr=draft-linked` |
| prod-03-draft-pick | Several places could take it: the candidates listed, none chosen | `#screen=deployments&ctx=prod-payments&gsel=deployments:2&prodpr=draft-pick` |
| prod-04-no-source | No Git source: one bad notice with the reason, Close | `#screen=deployments&ctx=prod-payments&gsel=deployments:2&prodpr=nosource` |
| prod-05-scale | Scale on prod-payments, refused before the dry run | `#screen=deployments&ctx=prod-payments&gsel=deployments:2&prodpr=scale` |
| prod-06-mcp-proposal | An MCP proposal on prod-payments kept as a draft, in Settings > MCP > Activity | `#prodpr=mcp` |
| prod-08-pod-actions | Pod side pane on prod: Shell disabled, Evict and Delete hidden, reasons shown, handoff disabled | `#screen=pods&ctx=prod-payments&sel=5` |
| prod-09-node-actions | Node pane on prod: Cordon and Drain disabled with reasons, Node shell not offered | `#screen=nodes&ctx=prod-payments&gsel=nodes:2` |
| prod-10-turn-off-flag | Settings > Clusters: turn off production, typed name, Audit note, owner's-call warning | `#screen=settings&setPane=clusters&prodpr=protoff` |
| prod-11-linked-repos | Settings > Clusters: Linked repositories table (order, context, repository, path rules) and Link a repository form | `#screen=settings&setPane=clusters&prodpr=linked` |

The `prodpr` values are `draft`, `draft-linked`, `draft-pick`, `nosource`, `scale`, `mcp`, `protoff` and
`linked`. The source variants also apply to `#confirm=cj-suspend|cj-resume|set-image` on prod-payments.
Old values (`scale-linked`, `scale-pick`, `prodpick`) are ignored. Every deep link above was checked headlessly.

Open questions for the owner:

- Helm values files and Kustomize patches when the field is not literally in a manifest (for example a
  value set through a chart default or a generator): does KubeCortex AI refuse, or show the value's source?
- Should non-production contexts also default to a pull request? The mock keeps them direct (A11 is
  about protected contexts only).
- Verification: may KubeCortex AI render with the user's own `helm` and `kustomize` binaries before it
  drafts a PR? Those binaries run code from the user's chart or patch, so the draft would need a
  confirmation first.
- Delete on prod is blocked with a toast in the palette, not turned into a PR. Should a delete ever be a
  PR draft?
- Roll back on prod is shown disabled. Is a Git revert a PR draft the owner wants?
- karp-protect and karp-unprotect are blocked on prod; the owner should confirm that is intended.
- The protected flag in the mock is not changed by Turn off production; the owner decides whether the
  flag change itself needs a second approval.
- Git host: none. The 2026-11-30 choice of GitHub and the 2026-12-09 Git hosts pane were dropped on 2026-12-12
  with the pull-request flow; production changes end prepared for Git.

## Wave 16: Prometheus (phase 1)

Approved design (owner decisions 2026-12-01): in-cluster Prometheus, reached through the API server's service
proxy; the user confirms or picks the source per context; the pod detail gets 1 h of CPU, memory and restarts,
drawn in egui by us (no `egui_plot`). metrics-server stays the source of "now" figures; Prometheus gives history.
Every figure names its source and sample time, and the two are never mixed in one figure. Data is fictional
(`staging-eu`, `monitoring/kube-prom-prometheus`, `10.42.3.17`). Screenshots: `design/mock-shots-w16/`, 1440x900,
dark, taken with local headless Chrome from the `file://` path:
`google-chrome --headless=new --disable-gpu --hide-scrollbars --user-data-dir=<tmp> --window-size=1440,900 --virtual-time-budget=4000 --screenshot=<out>.png "file://<repo>/design/mock/index.html#<hash>"`.

**Where it lives.** Settings has a new pane, **Context** (after Clusters), for settings that belong to one
context. Its first row picks the context; the second is **Metrics source**: Auto, In-cluster Service, External URL
(disabled, "a later step"; the Offline switch will block it) and Off, with a status card under it. The pod
detail has a new **Metrics** tab between Overview and YAML: "Now" (metrics-server) on top, then "History"
(Prometheus) with the range picker and three charts.

**Mock states.** Selectors "Metrics source: ..." (`promsrc`), "Transport: ..." (`promvia=proxy|pf`), "Pod
metrics: ..." (`podmet`) and "Range: ..." (`metrange=15m|1h|6h|24h|7d`) in the Mock states panel. Add
`&theme=dark&mockmin=1` for screenshots.

### Settings > Context > Metrics source (one state per `MetricsSourceStatus`)

| State | What it shows | Deep link | Shot |
| --- | --- | --- | --- |
| NotChecked | Not looked yet. Detection runs the first time a metrics screen is opened on the context, not when the context opens. Check now | `#screen=settings&setPane=context&promsrc=notchecked` | `s01-source-not-checked.png` |
| Detected, one candidate | The Service, what it matched (label first, then name), the Services not offered (Alertmanager, operator, exporters). Use this source / Choose another Service | `…&promsrc=detected` | `s02-source-one-found-confirm.png` |
| Detected, several | Three candidates as radio rows, none chosen; "Use selected" off until one is picked. KubeCortex AI never picks | `…&promsrc=several` | `s03-source-several-pick.png` |
| Reachable, API server proxy | Flavour and version (from `/api/v1/status/buildinfo`), Service, transport "via the API server proxy", which exporters are scraped (the metric probed for each) | `…&promsrc=reachable` | `s04-source-reachable-proxy.png` |
| Reachable, port-forward | Transport "via port-forward (the control plane can't reach the pod network)", when and why it was chosen, the timeout that caused it, the pod forwarded to; "Try the API server proxy again" | `…&promsrc=reachable&promvia=pf` | `s05-source-reachable-portforward.png` |
| Control plane can't reach the pod (new) | The proxy error as reported (`error trying to reach service: dial tcp 10.42.3.17:9090: i/o timeout`), the plain explanation (Calico or custom networking on EKS, a security group blocking 9090), that `pods/portforward` is allowed; **Use port-forward instead** | `…&promsrc=netunreach` | `s06-source-control-plane-cant-reach-pod.png` |
| ProxyForbidden | "a permission, not a network problem": 403 on `get services/proxy`, confirmed by SelfSubjectAccessReview, and the Role rule an admin can add (Copy the rule; no `resourceNames`, because the proxy's resource name carries the port and is easy to get wrong) | `…&promsrc=forbidden` | `s07-source-proxy-forbidden.png` |
| BackendAuthRefused | The request reached the Service, but kube-rbac-proxy in front of Prometheus answered 401: the API server proxy does not pass your credentials on. Pick the plain port | `…&promsrc=authrefused` | `s08-source-auth-proxy-refused.png` |
| Wrong Service or port | Something answered `buildinfo` with 404 and an HTML page: not Prometheus. Change Service or port | `…&promsrc=wrongport` | `s09-source-wrong-service-or-port.png` |
| Unreachable (no endpoints) | 503 "no endpoints available", the Prometheus pod is Pending; not a network or permission problem | `…&promsrc=unreachable` | `s10-source-no-endpoints.png` |
| ExportersMissing | Reachable, but kube-state-metrics and node-exporter are not scraped, each with the metric that has no series, and what that disables (pod restarts, workload charts and the node pod count need kube-state-metrics; node CPU, memory and filesystem need node-exporter) | `…&promsrc=exporters` | `../mock-shots-w17/s01-settings-exporters-missing.png` (Wave 17 copy; the Wave 16 `s11-source-exporters-missing.png` has the old copy) |
| Off | No Prometheus is looked for or queried on this context; metrics-server figures are not affected | `…&promsrc=off` | `s12-source-off.png` |
| Looked, none found | Detection ran and no Service matched (what it looked for, that unlisted namespaces were not seen); Check again / Choose a Service. The pod tab's "metrics-server only" and "no source" states link here | `…&promsrc=nonefound` | `s13-source-none-found.png` |
| Configured (phase 1) | "Set by you, not checked yet": the Service and transport the user chose, when; checked the first time a metrics screen opens, or now. Check now / Change | `…&promsrc=configured` | `s14-source-configured.png` |
| ProxyForbidden, port-forward allowed (phase 1) | As ProxyForbidden, plus "Port-forward: does not use the service proxy; you have `pods/portforward` (SelfSubjectAccessReview)" and **Use port-forward instead** (owner answer 1) | `…&promsrc=forbiddenpf` | `s15-source-forbidden-portforward-allowed.png` |
| Reachable, port-forward, pod replaced (phase 1) | The forwarded pod restarted; KubeCortex AI reconnected on its own to a ready pod behind the same Service and says so ("Reconnected ... The transport did not change"; owner answer 2) | `…&promsrc=reachable&promvia=pfre` | `s16-source-portforward-reconnected.png` |
| Couldn't look (phase 1, approved 2026-12-01) | Listing Services failed (the API server's message); "This is not \"none found\": KubeCortex AI could not look". Check again | `…&promsrc=couldntlook` | `../mock-shots-w17/a01-settings-couldnt-look.png` |
| Control plane can't reach the pod, port-forward not allowed (phase 1, approved 2026-12-01) | As above, but the SelfSubjectAccessReview denies `pods/portforward`: the Port-forward row says so and there is no Use port-forward button | `…&promsrc=netunreachnopf` | `../mock-shots-w17/a02-settings-cant-reach-no-portforward.png` |
| Service not found (phase 1, approved 2026-12-01) | The set Service does not exist (the API server's 404 message). Choose a Service / Check again | `…&promsrc=nosvc` | `../mock-shots-w17/a03-settings-service-not-found.png` |
| Unreachable, other (phase 1, approved 2026-12-01) | Any other failure, with the message as reported. Check again | `…&promsrc=otherfail` | `../mock-shots-w17/a04-settings-other-failure.png` |
| No answer through the proxy in 10 s (approved by the owner, 2026-12-01) | KubeCortex AI's 10 s query limit ran out before the API server said why. On EKS with Calico the proxy's own `dial tcp … i/o timeout` comes after about 30 s, so a control plane that can't reach the pod first looks like this; a slow Prometheus looks the same, so the card names both causes and claims neither. Waited 10 s; the `pods/portforward` review is asked as for a forbidden proxy. **Use port-forward instead** / Check again | `…&promsrc=proxytimeout` | `s21-source-proxy-timeout-light.png`, `-dark.png` |
| No answer in 10 s, port-forward not allowed (approved by the owner, 2026-12-01) | As above; the Port-forward row says the account may not use `pods/portforward`, and there is no Use port-forward button | `…&promsrc=proxytimeoutnopf` | `s22-source-proxy-timeout-nopf.png` |

### Pod detail > Metrics

Deep link base: `#screen=pods&sel=2&pane=expanded&detailTab=metrics` (pod `checkout-api-7d9f8c6b5-k7c2n`, two
containers, one restart at 13:37; the restart is placed at the same clock time in every range). Window 13:04 to 14:04, Prometheus sampled 14:04; metrics-server sampled 14:06:30.

| State | What it shows | Deep link | Shot |
| --- | --- | --- | --- |
| Values | Now: 205m, 322 MiB "from metrics-server, sampled 14:06:30". History: source line (Service and transport), range picker, CPU / Memory / Restarts as line charts, one line per container, "pod, latest" total, a hover read-out (time and each container's value), "from Prometheus, sampled 14:04 · step 15 s, 240 points" | `…&podmet=values` | `p01-pod-values.png` |
| Loading | Axes and times, no values and no y labels; "Nothing is drawn until Prometheus answers. An empty chart here is not zero." | `…&podmet=loading` | `p02-pod-loading.png` |
| First detection | "Looking for Prometheus in staging-eu" (first metrics screen on the context) | `…&podmet=detecting` | `p03-pod-first-detection.png` |
| Confirm source | One found; Use it, or open it in settings. No chart until confirmed | `…&podmet=confirm` | `p04-pod-confirm-source.png` |
| Pick a source | Several found; KubeCortex AI does not choose; link to settings | `…&podmet=pick` | `p05-pod-pick-source.png` |
| Gaps | Two missing runs (13:21 to 13:27, 13:48 to 13:50) drawn as hatched breaks tagged "gap", a notice naming them; never joined or filled. Hover over a gap says "no sample" | `…&podmet=gaps` | `p06-pod-gaps.png` |
| Partial, no data before T | Pod `payments-gateway-5f7c9b8d6-q8r1t` at 7 d: "Partial: no data before 26 Nov 14:24 (the source has nothing older)", the left part hatched | `#screen=pods&sel=7&pane=expanded&detailTab=metrics&podmet=partial&metrange=7d` | `p07-pod-partial-no-data-before.png` |
| Partial, series capped | Ten containers (two plus eight ephemeral debug containers): the 8 with the highest peak in the range drawn, the other two named (each chart cuts its own series, ties by name; owner answer 3); the header shows "no pod total: 2 series not drawn" instead of a sum of what is drawn | `…&podmet=capped` | `p08-pod-partial-series-capped.png` |
| Unsupported | Restarts panel: "kube-state-metrics not scraped: `kube_pod_container_status_restarts_total` has no series", "This is not zero restarts", the pod status's own count labelled as such; CPU and memory still drawn | `…&podmet=unsupported` | `p09-pod-restarts-unsupported.png` |
| metrics-server only | Now figures; "No history for this pod": metrics-server keeps the latest sample only; link to the setting | `…&podmet=msonly` | `p10-pod-metrics-server-only.png` |
| No source found, no metrics server | Now unknown (no metrics server) and no Prometheus found: what detection looked for and when; link to the setting | `…&podmet=nosource&metrics=none` | `p11-pod-no-source-no-metrics-server.png` |
| Off | "Metrics source is off for staging-eu"; link to the setting | `…&podmet=off` | `p12-pod-source-off.png` |
| Proxy forbidden | Short reason (403 on `services/proxy`) and a link to the rule in settings | `…&podmet=forbidden` | `p13-pod-proxy-forbidden.png` |
| Control plane can't reach the pod | Short reason with the reported timeout, **Use port-forward instead**, and "Details in settings" | `…&podmet=netunreach` | `p14-pod-control-plane-cant-reach-pod.png` |
| Values via port-forward | After the click: the same charts, source line "via port-forward (the control plane can't reach the pod network)" | `…&podmet=values&promvia=pf` | `p15-pod-values-via-portforward.png` |
| Auth proxy refused / wrong port / no endpoints | Each with its own short reason and a link to the setting | `…&podmet=authrefused`, `wrongport`, `unreachable` | `p16-…`, `p17-…`, `p18-…` |
| Range 6 h on a 3 h old pod | "Partial: no data before 10:54 (the pod started then)", step 90 s, 240 points (the step ladder, owner answer 4) | `…&podmet=values&metrange=6h` | `p19-pod-range-6h-pod-started.png` |
| No metrics server | Now: unknown (`metrics.k8s.io` is not served); history still from Prometheus and not used as a "now" figure | `…&podmet=values&metrics=none` | `p20-pod-no-metrics-server-now.png` |
| Side pane (not expanded) | The same tab in the 380 px pane: charts stack in one column | `#screen=pods&sel=2&detailTab=metrics&podmet=values` | `p21-pod-side-pane-open.png` |
| Proxy forbidden, port-forward allowed (phase 1) | Short reason, "you may use `pods/portforward`", **Use port-forward instead**, link to the rule | `…&podmet=forbiddenpf` | `p22-pod-forbidden-portforward-allowed.png` |
| Values via port-forward, pod replaced (phase 1) | Source line "via port-forward to `prometheus-kube-prom-prometheus-1` (reconnected on its own at 14:05:10 ...)" | `…&podmet=values&promvia=pfre` | `p23-pod-values-portforward-reconnected.png` |
| Couldn't look, can't reach without port-forward, Service not found, other failure (phase 1, approved 2026-12-01) | Each with its short reason and a link to the setting | `…&podmet=couldntlook`, `netunreachnopf`, `nosvc`, `otherfail` | `../mock-shots-w17/a05-pod-couldnt-look.png`, `a06-pod-cant-reach-no-portforward.png`, `a07-pod-service-not-found.png`, `a08-pod-other-failure.png` |
| History request lost (phase 1, approved 2026-12-01) | "History was not read": the request stopped before Prometheus answered; nothing is drawn; Read again | `…&podmet=lost` | `../mock-shots-w17/a09-pod-history-request-lost.png` |
| One chart not read (phase 1, approved 2026-12-01) | The memory query failed: "Not read" with the message and "This is not zero"; the other charts are drawn | `…&podmet=charterr` | `../mock-shots-w17/a10-pod-one-chart-not-read.png` |
| No answer through the proxy in 10 s (approved by the owner, 2026-12-01) | "Can't read history: no answer through the API server proxy": no answer within 10 s; the control plane may not reach the pod (Calico or custom networking on EKS), or Prometheus is slow. **Use port-forward instead** / Details in settings. Without `pods/portforward`, the same text says so and has no button (`podmet=proxytimeoutnopf`, `p31-pod-proxy-timeout-nopf.png`) | `…&podmet=proxytimeout` | `p30-pod-proxy-timeout.png` |

### Decisions

- **Port-forward fallback: decided by the owner (2026-12-01).** When the API server proxy cannot reach the
  Prometheus pod (a dial timeout or refusal from the proxy), KubeCortex AI asks with one click, "Use port-forward
  instead", in Settings and on the pod tab. It never switches by itself. After the click the context remembers
  the choice, and the reachable state shows "via port-forward (the control plane can't reach the pod network)"
  with when and why it was chosen, and offers "Try the API server proxy again". The automatic-switch variant
  was dropped and is not drawn.
- The failure states are kept apart, each with its plain cause: no permission (`services/proxy` 403), auth
  proxy refused (401 behind the proxy), wrong Service or port (not Prometheus), no endpoints (503, pod not
  ready), control plane can't reach the pod (timeout), exporters missing (which metric has no series).
- Settings gets a **Context** pane (there was no per-context pane). Metrics source is its first setting.
- **External URL** was drawn as a disabled choice until 2026-12-09; it is now built (see "SRE agent
  (2026-12-09)", External URL).
- A single detected candidate is **not** used until the user confirms it (pod tab shows "Use it?").
- The pod charts live in a new **Metrics** tab, not in Overview, so Overview stays short. Three charts sit side
  by side when expanded and stack in the side pane.
- Charts: one line per container; the header total is the sum of the drawn series' latest samples, and is not
  shown when series were dropped (a partial sum would be a wrong number). Values are integers (millicores,
  MiB, counts), rounded up. Restarts are drawn as steps. The range picker is live in the mock; phase 1 may ship
  1 h only, phase 2 makes all five ranges live. Step is `max(15 s, ceil(range/250))` rounded up to the ladder 15 s, 30 s, 1 m, 90 s, 2 m, 5 m, 6 m, 10 m,
  15 m, 30 m, 40 m, 1 h (owner decision 15): 15 m and 1 h 15 s, 6 h 90 s, 24 h 6 m, 7 d 1 h (an earlier note said 40 m
  for 7 d; that was an arithmetic slip: 40 m gives 253 points, over the 250 limit).
- A missing run before the first sample is hatched and labelled "no data before T" (with why: pod start or the
  source has nothing older); a missing run inside is hatched and tagged "gap". Neither is joined or filled.
- Hover: a dashed cursor line, a dot per series and a box with the sample time and each container's value. The
  values state shows one fixed hover for the screenshot; moving the pointer moves it.
- With no metrics-server, the pod tab says "now" is unknown. Showing a Prometheus value as "now" (allowed by the
  design, labelled "from Prometheus, sampled T") is still not drawn in the phase 2 mock (owner question, Wave 17).

### Owner answers (2026-12-01), folded into the mock for phase 1

1. On `ProxyForbidden`, "Use port-forward instead" is also offered when a SelfSubjectAccessReview allows
   `pods/portforward` (`forbiddenpf`, s15 and p22). Without that, only the rule is shown (s07, p13).
2. When the port-forwarded pod restarts or moves, KubeCortex AI reconnects to a new ready pod behind the same Service on its
   own and says so in the status line (s16, p23). The transport itself never switches without a click.
3. More than 8 series: the 8 with the highest peak are drawn and the hidden ones named (p08).
4. Steps follow the ladder: 6 h 90 s, 24 h 6 m, 7 d 1 h (the 40 m in the earlier note was wrong).
5. "Now" stays on the Metrics tab, next to the history.
6. "Looked, none found" is its own status, `NoneFound` (s13).
7. `Configured` gets a card, "set by you, not checked yet" (s14).

### Added while building phase 1 (2026-12-01)

- Ten states were added while building phase 1, so every card and pod state the app can reach has a mock state:
  couldntlook, netunreachnopf, nosvc and otherfail in Settings > Context, and couldntlook, netunreachnopf, nosvc,
  otherfail, lost and charterr on the pod tab. **The owner approved all ten on 2026-12-01.** Their shots are in
  `design/mock-shots-w17/` (Wave 17 section).
- Looked, none found: "Choose a Service" is disabled with the reason "No Service was found to choose from.
  Typing a Service and port is a later step." (there is nothing to pick from, and a typed Service is later).
- The app draws 241 points for 1 h at 15 s (both ends of the window are sample times); the mock says 240.
- "In-cluster Service" is disabled unless a Service is already set, with the reason "Use a Service found by
  Auto: confirm it in the card below." (typing a Service is a later step).
- In the app, "Change" on a set Service goes back to Auto (KubeCortex AI looks again and asks you to confirm); the mock
  opens the candidate list instead.

## Wave 17: Prometheus (phase 2) and the list filter on the Wave 11 screens (2026-12-01)

Mock only. Data is fictional (`staging-eu`, `monitoring/kube-prom-prometheus`, `checkout-api`, `fraud-score`,
`node-exporter`, `ip-10-4-*`). Screenshots: `design/mock-shots-w17/`, 1440x900, dark, taken with the same headless
Chrome command as Wave 16, with `&theme=dark&mockmin=1` added to each deep link below. Every deep link opens
`design/mock/index.html#<hash>`.

### Phase 1 states approved by the owner (2026-12-01)

The ten states added while building phase 1 (Wave 16 section) were approved by the owner on 2026-12-01. Their
shots:

| State | What it shows | Deep link | Shot |
|---|---|---|---|
| Settings couldnt look | Settings > Context: couldn't look (phase 1, approved 2026-12-01) | `#screen=settings&setPane=context&promsrc=couldntlook` | `a01-settings-couldnt-look.png` |
| Settings cant reach no portforward | Settings > Context: control plane can't reach the pod, port-forward not allowed (phase 1, approved) | `#screen=settings&setPane=context&promsrc=netunreachnopf` | `a02-settings-cant-reach-no-portforward.png` |
| Settings service not found | Settings > Context: Service not found (phase 1, approved) | `#screen=settings&setPane=context&promsrc=nosvc` | `a03-settings-service-not-found.png` |
| Settings other failure | Settings > Context: unreachable, other (phase 1, approved) | `#screen=settings&setPane=context&promsrc=otherfail` | `a04-settings-other-failure.png` |
| Pod couldnt look | Pod tab: couldn't look (phase 1, approved) | `#screen=pods&sel=2&pane=expanded&detailTab=metrics&podmet=couldntlook` | `a05-pod-couldnt-look.png` |
| Pod cant reach no portforward | Pod tab: can't reach without port-forward (phase 1, approved) | `#screen=pods&sel=2&pane=expanded&detailTab=metrics&podmet=netunreachnopf` | `a06-pod-cant-reach-no-portforward.png` |
| Pod service not found | Pod tab: Service not found (phase 1, approved) | `#screen=pods&sel=2&pane=expanded&detailTab=metrics&podmet=nosvc` | `a07-pod-service-not-found.png` |
| Pod other failure | Pod tab: other failure (phase 1, approved) | `#screen=pods&sel=2&pane=expanded&detailTab=metrics&podmet=otherfail` | `a08-pod-other-failure.png` |
| Pod history request lost | Pod tab: history request lost (phase 1, approved) | `#screen=pods&sel=2&pane=expanded&detailTab=metrics&podmet=lost` | `a09-pod-history-request-lost.png` |
| Pod one chart not read | Pod tab: one chart not read (phase 1, approved) | `#screen=pods&sel=2&pane=expanded&detailTab=metrics&podmet=charterr` | `a10-pod-one-chart-not-read.png` |

### Where phase 2 lives

- Node, Deployment, StatefulSet, DaemonSet and PVC details get two tabs, **Overview** and **Metrics**, like the pod
  detail. Metrics has "Now" on top and "History" (Prometheus) under it, with the same range picker (15 m, 1 h,
  6 h, 24 h, 7 d, all live) and the same step ladder (7 d: step 1 h, 168 points).
- Mock selector "Object metrics: ..." (`objmet`): values, loading, gaps, partial, capped, unsupported,
  nonodelabel, cached, off, forbidden. Picking a state opens a node if no node, workload or PVC detail is open,
  expands the pane and opens the Metrics tab. partial sets 7 d, capped 24 h, cached 6 h. `&mscroll=<chart key>`
  scrolls a chart into view for a shot (for example `pods`, `net`, `fs`).
- **Node.** Now: CPU and memory from metrics-server, pods from the API watch. History: CPU used and memory
  available (node-exporter `node_cpu_seconds_total`, `node_memory_MemAvailable_bytes`), filesystem free per
  mountpoint (`node_filesystem_avail_bytes`, no total: mounts can share a device) and pod count (kube-state-metrics).
  node-exporter series are joined to the node by their `node` label only, never by `instance`; without that label
  the three node-exporter charts are Unsupported with the reason (n09).
- **Workloads.** Pods are resolved through owner references: the Deployment's ReplicaSets from the API, then
  `kube_pod_owner` in Prometheus, never by name match. Each chart draws one line per pod (CPU, memory working set,
  restarts), the 8 with the highest peak, and names the hidden ones. The header value is "workload total", which is
  the workload's own query (intended shape: a sum over the owner join; the mock only labels it), with a tooltip, never a sum of the drawn
  lines. Pods with no series (Pending, or on a node that stopped reporting) are named under the source line. Now
  is the sum over all current pods from metrics-server; if any pod has no sample, there is no total ("No workload
  total now") and each pod's value is listed instead (w11, w12). Pods of ReplicaSets that no longer exist are not
  counted (Deployments only).
- **PVC.** Now: requested size from the claim's spec (metrics-server has no volume figures). History: used and
  capacity from kubelet volume stats (the mock names the source, not the metric), capacity dashed, header
  "latest used X of Y". A Pending claim says "No volume yet": not zero use (v09). A PVC has two series, so capped is
  not one of its states; picking it shows "Not a state of this screen". The same notice shows for nonodelabel on
  workloads and PVCs.
- **Pod tab additions.** Network (KiB/s, one rx and one tx line per interface, from cAdvisor; the mock does not name the metric)
  and Filesystem I/O (KiB/s, read and write, pod query). Their headers give the latest of each line ("latest rx 419
  tx 275"), never a sum. New pod states: `podmet=cached` and `podmet=fsunsup` (filesystem I/O Unsupported). The
  Wave 16 pod shots (`design/mock-shots-w16/p*.png`) predate these two charts and were not retaken; p04 to p07 show the new charts under the old gaps, partial,
  capped and restarts Unsupported states. The Wave 16 `s11-source-exporters-missing.png` has the old card copy;
  `s01-settings-exporters-missing.png` replaces it.
- **Source labels.** Every chart names its source: "from Prometheus (cAdvisor | node-exporter | kube-state-metrics |
  kubelet), sampled T · step S, N points". Cached adds "read N s ago, cached (kept for one step)"; it is drawn only
  at 6 h and above, where a step is longer than the age. Off and forbidden point to Settings > Context.
- **StatefulSets and DaemonSets** use the same states as Deployments: swap `screen` and `gsel` in any workload
  link (for example `#screen=statefulsets&gsel=statefulsets:0&pane=expanded&detailTab=metrics&objmet=gaps`).
  capped synthesizes old pods only for a Deployment (a rollout leaves a previous ReplicaSet); on a StatefulSet or
  DaemonSet it draws the values state, since their few pods never pass 8.
- **24 h axis.** Ticks show the day only on the first tick and where the day changes, so labels no longer
  collide (this also fixes the Wave 16 pod charts at 24 h).
- **GiB rounding.** Figures in GiB show tenths. Used is rounded up; free, available and capacity are rounded down,
  so a figure never shows more room than there is.
- The Exporters missing card now says which phase 2 charts each exporter disables.

### Node states

| State | What it shows | Deep link | Shot |
|---|---|---|---|
| Node values | Node: now (metrics-server, API) and history (CPU used, memory available, filesystem free, pods), hover read-out | `#screen=nodes&gsel=nodes:1&pane=expanded&detailTab=metrics&objmet=values` | `n01-node-values.png` |
| Node pods chart | Node: the pod count chart (kube-state-metrics), second row | `#screen=nodes&gsel=nodes:1&pane=expanded&detailTab=metrics&objmet=values&mscroll=pods` | `n02-node-pods-chart.png` |
| Node loading | Node: loading, nothing drawn until Prometheus answers | `#screen=nodes&gsel=nodes:1&pane=expanded&detailTab=metrics&objmet=loading` | `n03-node-loading.png` |
| Node gaps | Node: two gaps, hatched and named, never joined | `#screen=nodes&gsel=nodes:1&pane=expanded&detailTab=metrics&objmet=gaps` | `n04-node-gaps.png` |
| Node partial no data before | Node: 7 d, no data before 26 Nov 14:10 (the source has nothing older); step 1 h, 168 points | `#screen=nodes&gsel=nodes:1&pane=expanded&detailTab=metrics&objmet=partial&metrange=7d` | `n05-node-partial-no-data-before.png` |
| Node joined 2d ago | Node ip-10-4-1-90 (2 d old, NotReady) at 7 d: no data before the node joined; now has no metrics-server sample | `#screen=nodes&gsel=nodes:3&pane=expanded&detailTab=metrics&objmet=values&metrange=7d` | `n06-node-joined-2d-ago.png` |
| Node capped mountpoints | Node: 11 mountpoints, 8 with the highest peaks drawn, 3 named; no total | `#screen=nodes&gsel=nodes:1&pane=expanded&detailTab=metrics&objmet=capped&metrange=24h` | `n07-node-capped-mountpoints.png` |
| Node exporter missing | Node: Unsupported, node-exporter not scraped (each metric named); pod count still drawn | `#screen=nodes&gsel=nodes:1&pane=expanded&detailTab=metrics&objmet=unsupported` | `n08-node-exporter-missing.png` |
| Node no node label | Node: Unsupported, no node label on node-exporter series (never inferred from instance) | `#screen=nodes&gsel=nodes:1&pane=expanded&detailTab=metrics&objmet=nonodelabel` | `n09-node-no-node-label.png` |
| Node cached | Node: cached result, read 40 s ago, kept one step (90 s at 6 h) | `#screen=nodes&gsel=nodes:1&pane=expanded&detailTab=metrics&objmet=cached&metrange=6h` | `n10-node-cached.png` |
| Node source off | Node: source off, link to Settings > Context | `#screen=nodes&gsel=nodes:1&pane=expanded&detailTab=metrics&objmet=off` | `n11-node-source-off.png` |
| Node proxy forbidden | Node: services/proxy forbidden, link to the rule in Settings > Context | `#screen=nodes&gsel=nodes:1&pane=expanded&detailTab=metrics&objmet=forbidden` | `n12-node-proxy-forbidden.png` |
| Node range 7d | Node: 7 d live, step 1 h, 168 points | `#screen=nodes&gsel=nodes:1&pane=expanded&detailTab=metrics&objmet=values&metrange=7d` | `n13-node-range-7d.png` |

### Workload states

| State | What it shows | Deep link | Shot |
|---|---|---|---|
| Deployment values | Deployment checkout-api: now (sum over all 3 pods, metrics-server), history per pod resolved through owner references, workload total from its own query | `#screen=deployments&gsel=deployments:0&pane=expanded&detailTab=metrics&objmet=values` | `w01-deployment-values.png` |
| Deployment loading | Deployment: loading | `#screen=deployments&gsel=deployments:0&pane=expanded&detailTab=metrics&objmet=loading` | `w02-deployment-loading.png` |
| Deployment gaps | Deployment: gaps | `#screen=deployments&gsel=deployments:0&pane=expanded&detailTab=metrics&objmet=gaps` | `w03-deployment-gaps.png` |
| Deployment partial no data before | Deployment: 7 d, no data before 26 Nov 14:10 (the source has nothing older) | `#screen=deployments&gsel=deployments:0&pane=expanded&detailTab=metrics&objmet=partial&metrange=7d` | `w04-deployment-partial-no-data-before.png` |
| Deployment capped | Deployment: 11 pods over 24 h (two ReplicaSets), 8 drawn per chart, 3 named; workload total still shown (its own query) | `#screen=deployments&gsel=deployments:0&pane=expanded&detailTab=metrics&objmet=capped&metrange=24h` | `w05-deployment-capped.png` |
| Deployment ksm missing | Deployment: Unsupported, kube_pod_owner has no series (pods are never matched by name) | `#screen=deployments&gsel=deployments:0&pane=expanded&detailTab=metrics&objmet=unsupported` | `w06-deployment-ksm-missing.png` |
| Deployment cached | Deployment: cached result with its age | `#screen=deployments&gsel=deployments:0&pane=expanded&detailTab=metrics&objmet=cached&metrange=6h` | `w07-deployment-cached.png` |
| Deployment source off | Deployment: source off | `#screen=deployments&gsel=deployments:0&pane=expanded&detailTab=metrics&objmet=off` | `w08-deployment-source-off.png` |
| Deployment proxy forbidden | Deployment: proxy forbidden | `#screen=deployments&gsel=deployments:0&pane=expanded&detailTab=metrics&objmet=forbidden` | `w09-deployment-proxy-forbidden.png` |
| Deployment crashloop | Deployment payments-gateway: two crash-looping pods started 52 min ago, restarts climbing; pods from two ReplicaSets | `#screen=deployments&gsel=deployments:2&pane=expanded&detailTab=metrics&objmet=values` | `w10-deployment-crashloop.png` |
| Statefulset pending pod | StatefulSet fraud-score: fraud-score-1 Pending has no series and no sample, so no workload total now | `#screen=statefulsets&gsel=statefulsets:0&pane=expanded&detailTab=metrics&objmet=values` | `w11-statefulset-pending-pod.png` |
| Daemonset pod on notready node | DaemonSet node-exporter: 4 pods, one on the NotReady node has no series (named) | `#screen=daemonsets&gsel=daemonsets:0&pane=expanded&detailTab=metrics&objmet=values` | `w12-daemonset-pod-on-notready-node.png` |

### PVC states

| State | What it shows | Deep link | Shot |
|---|---|---|---|
| Pvc values | PVC data-fraud-score-0: requested size (API) and used against capacity (kubelet volume stats) | `#screen=pvc&gsel=pvc:0&pane=expanded&detailTab=metrics&objmet=values` | `v01-pvc-values.png` |
| Pvc loading | PVC: loading | `#screen=pvc&gsel=pvc:0&pane=expanded&detailTab=metrics&objmet=loading` | `v02-pvc-loading.png` |
| Pvc gaps | PVC: gaps | `#screen=pvc&gsel=pvc:0&pane=expanded&detailTab=metrics&objmet=gaps` | `v03-pvc-gaps.png` |
| Pvc partial no data before | PVC: 7 d, no data before 26 Nov 14:10 | `#screen=pvc&gsel=pvc:0&pane=expanded&detailTab=metrics&objmet=partial&metrange=7d` | `v04-pvc-partial-no-data-before.png` |
| Pvc volume stats missing | PVC: Unsupported, kubelet volume stats not scraped | `#screen=pvc&gsel=pvc:0&pane=expanded&detailTab=metrics&objmet=unsupported` | `v05-pvc-volume-stats-missing.png` |
| Pvc cached | PVC: cached result with its age | `#screen=pvc&gsel=pvc:0&pane=expanded&detailTab=metrics&objmet=cached&metrange=6h` | `v06-pvc-cached.png` |
| Pvc source off | PVC: source off | `#screen=pvc&gsel=pvc:0&pane=expanded&detailTab=metrics&objmet=off` | `v07-pvc-source-off.png` |
| Pvc proxy forbidden | PVC: proxy forbidden | `#screen=pvc&gsel=pvc:0&pane=expanded&detailTab=metrics&objmet=forbidden` | `v08-pvc-proxy-forbidden.png` |
| Pvc pending no volume | PVC data-fraud-score-1 Pending: no volume yet, not zero use | `#screen=pvc&gsel=pvc:1&pane=expanded&detailTab=metrics&objmet=values` | `v09-pvc-pending-no-volume.png` |

### Pod tab states (phase 2 additions)

| State | What it shows | Deep link | Shot |
|---|---|---|---|
| Pod network filesystem | Pod tab: network rx/tx by interface and filesystem read/write (pod query), latest of each, no sum | `#screen=pods&sel=2&pane=expanded&detailTab=metrics&podmet=values&mscroll=net` | `p01-pod-network-filesystem.png` |
| Pod filesystem unsupported | Pod tab: filesystem I/O Unsupported (cAdvisor has no series for it), other charts drawn | `#screen=pods&sel=2&pane=expanded&detailTab=metrics&podmet=fsunsup&mscroll=fs` | `p02-pod-filesystem-unsupported.png` |
| Pod cached | Pod tab: cached result with its age | `#screen=pods&sel=2&pane=expanded&detailTab=metrics&podmet=cached&metrange=6h` | `p03-pod-cached.png` |
| Pod gaps, network | The gap hatches run through the network and filesystem charts too | `#screen=pods&sel=2&pane=expanded&detailTab=metrics&podmet=gaps&mscroll=net` | `p04-pod-gaps-network.png` |
| Pod partial, network | Pod at 7 d: the network and filesystem charts carry the same "no data before" note and hatch | `#screen=pods&sel=7&pane=expanded&detailTab=metrics&podmet=partial&metrange=7d&mscroll=net` | `p05-pod-partial-network.png` |
| Pod capped, network | Ten containers: CPU, memory and restarts are capped; network and filesystem are pod queries with two series, so never capped | `#screen=pods&sel=2&pane=expanded&detailTab=metrics&podmet=capped&mscroll=net` | `p06-pod-capped-network.png` |
| Pod restarts Unsupported, network | kube-state-metrics missing: only restarts is Unsupported; network and filesystem (cAdvisor) are drawn | `#screen=pods&sel=2&pane=expanded&detailTab=metrics&podmet=unsupported&mscroll=net` | `p07-pod-restarts-unsupported-network.png` |

### Added while building phase 2, approved by the owner (2026-12-01)

The app reaches these states and the mock had none of them, so they were added to the mock
(`objmet=` values `lost`, `unread`, `nowunread`, `nopods`, `claimlost`). Shots in
`design/mock-shots-w17/`. Each is a notice or a muted line; none draws a made-up figure.

| State | What it shows | Deep link | Shot |
|---|---|---|---|
| History request lost | The history request stopped before Prometheus answered: "History was not read", nothing drawn, Read again | `#screen=nodes&gsel=nodes:1&pane=expanded&detailTab=metrics&objmet=lost` | `o01-node-history-lost.png` |
| Workload history not read | The API read the tab needs first (the workload's owners and pods) failed: "now" and history both say not read, with the error as written; nothing drawn | `#screen=deployments&gsel=deployments:0&pane=expanded&detailTab=metrics&objmet=unread` | `o02-deployment-history-not-read.png` |
| Node now not read | metrics-server answered with an error: "CPU and memory now: not read (...)" | `#screen=nodes&gsel=nodes:1&pane=expanded&detailTab=metrics&objmet=nowunread` | `o03-node-now-not-read.png` |
| Claim not read | The claim could not be read: "Requested: not read (...)" and "History was not read" (without the claim its volume is not known); nothing drawn. `objmet=unread` on a claim is the same state with another message | `#screen=pvc&gsel=pvc:0&pane=expanded&detailTab=metrics&objmet=nowunread` | `o04-pvc-requested-not-read.png` |
| Workload with no pods | "CPU and memory now: the workload has no pods now." (not zero); the owner note says "→ 0 pods"; earlier pods' history is still drawn | `#screen=deployments&gsel=deployments:0&pane=expanded&detailTab=metrics&objmet=nopods` | `o05-deployment-no-pods.png` |
| Claim Lost | "No volume": the claim is Lost, its volume is gone, not zero use (Pending keeps "No volume yet") | `#screen=pvc&gsel=pvc:0&pane=expanded&detailTab=metrics&objmet=claimlost` | `o06-pvc-lost.png` |

### Phase 2 as built: where the app differs from the mock (waiting for owner review)

- 7 d draws 169 points, not 168: both ends of the window are sampled (phase 1's 1 h is 241).
- Fixture dates are 15 Jan 2027 at 08:00 UTC, not 26 Nov at 14:06.
- "No data before" names the first sample inside retention (10 Jan 15:00 at hourly steps), not the
  retention edge (14:10). A workload or claim younger than the window names its creation time; an
  older one whose data starts late says "the source has nothing older" (w04, w10).
- checkout-api has 2 pods, not 3; the owner note counts the pods the API resolves now (2), not the
  mock's 11.
- Restarts can tie at 0. On equal peaks the series whose last sample is latest (a pod still running) is drawn first, then the name decides (w05; owner decision 2026-12-01).
- A pod with no series in the window but series earlier (w12, node-exporter-m2zt8) is drawn up to
  its last sample, not listed under "No series"; its phase reads Running from the API.
- A node with no metrics-server sample says "no sample" without "NotReady since".
- A workload with no total now names the first pod without a sample only.
- An Unsupported chart shows the time the probe ran.
- The cached line shows on every range, not only 6 h.
- Rounding (decision 25 extended): KiB/s rounds up; MiB available rounds down.
- Proxy forbidden offers port-forward (as phase 1 does) besides the rule in settings; the mock says
  "A cluster admin can grant it".
- The kube-state-metrics exporter row in settings is added (s01).

### List filter on Scaling, KEDA, Karpenter and Secret sync

Same field and rules as Wave 14/15: case-insensitive substring, counted "N of M", Esc clears, no match is a
plain empty state with Clear filter. On screens with more than one table, each table filters on its own and a
table with no match says "No <rows> match “q”." in one row; the full no-match state shows only when every table is
empty. Needs attention, tool panels, limit notices and gate states (tool not installed) are not filtered; a gate
state has no field. Values that are hidden from the row (a forbidden or gated scaler, Secret key names, Secret
values) are never matched.

| Screen | Placeholder | Matches |
|---|---|---|
| Scaling | Filter by workload, namespace or scaler | Workload name, kind, namespace, and the scaler kind and name shown on the row (HPA, VPA, ScaledObject); a scaler hidden by a gate or a 403 is not matched |
| KEDA | Filter by name, namespace, target or trigger | ScaledObjects: name, namespace, target, trigger types. Trigger authentications: name, namespace (or "cluster-scoped"), kind, Secret names; never key names |
| Karpenter | Filter by name, namespace, NodePool or node | NodePools: name. Pending pods: pod, namespace, NodeClaim. NodeClaims: name, NodePool, node name |
| Secret sync | Filter by name, namespace, store or Secret | ExternalSecrets: name, namespace, store, target Secret. Stores: name, namespace, kind, provider |

The Secret sync fixture grew from 5 ExternalSecrets plus a "17 more" row to 22 rows (17 fictional ExternalSecrets in
`checkout` on `vault-checkout`), so the count "N of 22" is real. The VPA screen got the same field after the owner
approved it on 2026-12-01 ("same pattern"); see "List filter on VPA" below.

| State | What it shows | Deep link | Shot |
|---|---|---|---|
| Scaling filter scaler | Scaling: filter matches a scaler shown on the row (ScaledObject, HPA name) | `#screen=scaling&q=keda` | `f01-scaling-filter-scaler.png` |
| Scaling filter kind | Scaling: filter matches the workload kind | `#screen=scaling&q=statefulset` | `f02-scaling-filter-kind.png` |
| Scaling no match | Scaling: no workloads match; tool panels and Needs attention keep the whole list | `#screen=scaling&q=zz-nothing` | `f03-scaling-no-match.png` |
| Scaling hpa forbidden not matched | Scaling with HPAs forbidden: an HPA name the row cannot show is not matched | `#screen=scaling&scl=forbid&q=keda-hpa` | `f04-scaling-hpa-forbidden-not-matched.png` |
| Keda filter | KEDA: ScaledObject and trigger authentication both match | `#screen=keda&q=orders` | `f05-keda-filter.png` |
| Keda secret name | KEDA: a Secret name matches a trigger authentication; the ScaledObjects table says none match | `#screen=keda&q=prometheus-basic` | `f06-keda-secret-name.png` |
| Keda key not matched | KEDA: a Secret key name is never matched | `#screen=keda&q=password` | `f07-keda-key-not-matched.png` |
| Keda not installed no field | KEDA not installed: no filter field | `#screen=keda&scl=nokeda` | `f08-keda-not-installed-no-field.png` |
| Karpenter filter | Karpenter: NodePool, pending pods (by NodeClaim) and NodeClaim match | `#screen=karpenter&q=burst` | `f09-karpenter-filter.png` |
| Karpenter one table empty | Karpenter: NodePool and NodeClaims match, the pending pods table says none match | `#screen=karpenter&q=general` | `f10-karpenter-one-table-empty.png` |
| Karpenter no match | Karpenter: no rows match; the limit notice stays | `#screen=karpenter&q=zz-nothing` | `f11-karpenter-no-match.png` |
| Esync filter store | Secret sync: filter by store; Needs attention stays whole | `#screen=esync&q=vault-payments` | `f12-esync-filter-store.png` |
| Esync stores empty | Secret sync: one ExternalSecret, the stores table says none match | `#screen=esync&q=webhook` | `f13-esync-stores-empty.png` |
| Esync no match | Secret sync: no rows match | `#screen=esync&q=zz-nothing` | `f14-esync-no-match.png` |
| Esync not installed no field | External Secrets not installed: no filter field | `#screen=esync&eso=notinst` | `f15-esync-not-installed-no-field.png` |

### List filter on VPA (approved in principle 2026-12-01, shots need owner look)

The owner approved a filter on Vertical recommendations on 2026-12-01 with "same pattern". The fields below are the
proposal that follows the KEDA ScaledObjects row (name, namespace, target); they and the shots still need the owner's
look. The update mode and the recommendation are not matched: they are states, not names, and "off" or "initial"
would match by accident inside names. The VPA list reads the cluster-wide scaling snapshot, so it always spans
namespaces and the namespace is always matched (Wave 14 rule). Not installed (the gate state) has no field.

| Screen | Placeholder | Matches |
|---|---|---|
| Vertical recommendations | Filter by name, namespace or target | VPA name, namespace, target kind and name (`spec.targetRef`); never the update mode or the recommendation |

| State | What it shows | Deep link | Shot |
|---|---|---|---|
| Vpa filter name | VPA: filter by name (approved in principle, shot needs owner look) | `#screen=vpas&q=ledger` | `f16-vpa-filter-name.png` |
| Vpa filter target kind | VPA: filter by the target's kind (approved in principle, shot needs owner look) | `#screen=vpas&q=statefulset` | `f17-vpa-filter-target-kind.png` |
| Vpa mode not matched | VPA: the update mode is not matched (approved in principle, shot needs owner look) | `#screen=vpas&q=initial` | `f18-vpa-mode-not-matched.png` |
| Vpa no match | VPA: no rows match (approved in principle, shot needs owner look) | `#screen=vpas&q=zz-nothing` | `f19-vpa-no-match.png` |
| Vpa not installed no field | VPA CRD absent: no filter field (approved in principle, shot needs owner look) | `#screen=vpas&scl=novpa` | `f20-vpa-not-installed-no-field.png` |

## Wave 18: loading (skeleton shimmer, 2026-12-01)

The owner asked for a skeleton shimmer for loading across the whole app. This section is the design. It waits for the
owner's approval before any code (mock first). Shots are in `design/mock-shots-w18/`.

### Inventory: every loading state before Wave 18

States the mock already drew:

| Where | What it showed | Wave 18 |
| --- | --- | --- |
| Pod detail > Metrics, "Pod metrics: loading" | Axis frame with time ticks, no y labels, the text "Reading from Prometheus…", head "reading", the line "Nothing is drawn until Prometheus answers. An empty chart here is not zero." | Skeleton chart: axis frame and time ticks stay, a faint shimmer area in the plot, no line; the head gets a pill; the top line becomes the label |
| Node, workload and PVC > Metrics, "loading" (W17) | Same as the pod charts | Same skeleton chart |
| Pod metrics, "first detection" | Notice "Looking for Prometheus in staging-eu" | Kept: it asks a different question (is there a source at all?); a skeleton would promise charts that may never come |
| Topology, "connecting" | Freshness "Connecting for 3s" and an empty-state card naming the kinds still waited for | Skeleton layer frame, no edges, the label names the kinds still waited for and keeps the "nothing is drawn until all six answer" reason |
| Assistant, "reading" | Done reads with ticks, the read in progress with a spinning circle-notch | Done reads stay as they are; the read in progress becomes the label with its time; three text bars stand for the answer |
| Web sign-in, "signing in" | Spinner icon, "Waiting for id.example.com" | Kept: waiting on a person, not a read with a shape |
| Lock, sign-in in progress | Spinner | Kept, same reason |
| Twin incident, "investigating" | Progress text (tool calls used, time) | Kept: progress of work, not a read |
| Port forward "reconnecting", freshness "stale, reconnecting" | Data with a marker | Kept: data stays, rule below |
| Terminal "Connecting…", AI CLI "Reading pods and events…" | Terminal text | Kept: terminal output has no layout to stand in for |

States only the app draws (the mock showed the end state). The "old" loading style in the mock now draws them, so the
two styles can be compared:

| Where (app source) | What the app shows today | Wave 18 |
| --- | --- | --- |
| Every list's first read (`screens/states.rs` `connecting`): Pods, Nodes, Deployments, Events, Helm, all kinds | Info card "Connecting to staging-eu. Nothing is shown until the API server answers. The pods list is not empty; it is not here yet." Freshness "Connecting for 42s", after 15 s "No answer from the API server yet" | Skeleton table with the list's own columns |
| Pod detail (`pod_detail/notice.rs`), kind detail (`kinds/detail.rs`) | "Reading the pod from staging-eu" card | Skeleton pane: identity known, the rest bars |
| Overview capacity (`overview/capacity.rs`) | "Reading node metrics. Nothing is shown until they answer; this is not 0%." | Skeleton rings (track only, no arc) |
| Logs (`logs/mod.rs`) | Card "Connecting to the log. No line has arrived yet." | Skeleton histogram band and log lines |
| YAML (`yaml/view.rs`) | "  Reading the object..." | Skeleton code lines; Dry run and Apply off until read |
| Helm tabs (`helm/tabs.rs`) | "Reading values from Helm storage..." | Skeleton code lines or history rows |
| Connections (`app/content.rs`) | "Reading kubeconfig contexts..." | Kept as text: local and near instant, a skeleton would only flash |
| Confirmations, node shell (`confirm/*`) | "Reading the object and asking the server for a dry run.", "Reading the node…" | Kept as text for now: owner decision 6 |
| Sidebar counts | Blank until read | Small shimmer pill, never 0 |

### The component family

- **Bars only.** A bar (`.sk`), a pill (status shape, no status colour), a short number bar, a square (stat icon), a
  ring (track only), a button shape, text lines and code lines (indented, so they read as YAML without saying anything),
  log lines (time, pod, level, message bars), a histogram band, a chart plot area. Labels that are the screen's own
  words stay as text: column headers, card labels ("Nodes ready"), panel titles, tab names, fact names ("Restarts").
  Names, numbers, statuses and lines never appear.
- **Shapes follow the real content.** A table skeleton takes the real table's header cells, and each column gets the
  shape of what it holds: the name a long bar, the namespace a medium one, status a pill, numbers short bars aligned
  right, CPU a thin bar and a number. Widths vary from row to row, so the bars read as text. Rows fade out towards
  the bottom, so the number of bars is never read as a count.
- **The pane knows its target.** A pane opened by a click names what was clicked (kind, namespace, context, name),
  because that is the request, not a read. Everything read about it is a bar.
- **The crest ("the tide").** A soft diagonal crest (105°) sweeps left to right: a faint raspberry lead, a white crest
  (dark: a pale crest on `#1D2128` bars), then nothing. Period 1.4 s: about 0.7 s crossing the window, about 0.7 s
  off screen. **Phase locked:** every skeleton paints the same screen-space gradient, and its position is one value per
  frame, so the crest is one continuous line through the sidebar pills, the table, cards and charts. The header's
  freshness edge carries the same crest while the view is connecting, which ties loading to the app's one signature.
- **The label.** Each skeleton region carries "Reading pods from staging-eu… 4 s". Its line is reserved from the first
  frame but hidden for the first 2 s, so nothing jumps when it appears. Past 15 s (the app's `SLOW_CONNECT`) it turns
  amber and adds "No answer from the API server yet", the wording the freshness line already uses.
- **Chrome stays honest.** During a first read the header says "Connecting for N s" with no count, the status bar
  says the same, the context's rail ring goes grey (not opened) instead of showing health, and sidebar counts are
  pills.

### Rules

1. **Skeletons only where nothing has been read.** A view that has data and is read again keeps its rows with the
   freshness marker ("Reading again · 15 pods as read at 14:05:22", dotted edge); nothing is cleared for a refresh.
   Mock state "Loading: refreshing (data kept)".
2. **No fake values (A1).** Bars only, no status colours, no ring arc, no chart line, no histogram bars. Rows fade.
3. **A stuck load is never silent.** The label after 2 s, amber after 15 s. After the timeouts the normal error state
   replaces the skeleton: one-shot reads (a pane, YAML, Helm values) end at the request timeout, 8 s by default
   (`kubecortex-kube` `DEFAULT_TIMEOUT_SECS`, Settings > Clusters, 1 to 120 s), with "Cannot reach staging-eu" / "Nothing is
   shown for the pod, because none of it would be current." and Read again; watches keep connecting with the slow
   note, and a dropped connection becomes "Disconnected" with the app's existing failure card ("Cannot reach
   staging-eu" / "No pods are shown, because none of them would be current.") and Reconnect. No new failure wording is added.
4. **Error, forbidden, empty and not-installed states are unchanged.** They are answers, not loading.
5. **Reduce motion.** Settings > Appearance > Reduce motion: Follow system, Reduce, Full motion. Reduced, the crest
   stops and placeholders fade slowly (opacity 0.54 to 0.94 over 2.8 s); `rmstyle=static` shows the no-motion option
   (owner decision 3). The setting also stops the live dot (freshness) and spinners. "Follow system" uses the
   platform's setting where egui and winit report it. They do not report it everywhere: on Linux it is usually not
   available, so the app may not know, and the hint says to pick here. This needs a check per platform before the
   build claims it.
6. **Repaints.** egui must repaint continuously while a skeleton is on screen. Cap it at about 30 fps
   (`request_repaint_after(33 ms)`), 10 fps for the reduced pulse, and request no repaint when no skeleton is on screen
   (and none when static). The mock's clock does the same: it stops asking for frames when no `.sk` is in the page, and
   the Mock states panel shows "Shimmer clock: 30 fps / idle".

### Mock states and deep links

- "Loading: …" (`load=`): none (default); `first` (under 2 s, label hidden); `label` (4 s); `slow` (17 s: lists show the
  amber note, panes have timed out); `timeout` (the error state); `partial` (Overview with nodes, pods, control plane and
  warnings read; deployments, needs attention, capacity and object counts still reading); `refresh` (data kept).
- "Loading style" (`loadstyle=skel|old`): old draws the app's current cards and text, for comparison.
- `motion=system|reduce|full`, `rmstyle=pulse|static`, `shimmerAt=0..1` (pins the crest, for screenshots).
- Where it applies: Overview; the lists Pods, Nodes, Deployments, StatefulSets, DaemonSets, Jobs, CronJobs, Services,
  Ingresses, Network policies, ConfigMaps, Secrets, Autoscalers, PersistentVolumeClaims, PersistentVolumes, Storage
  classes, Service accounts, Roles, Events, Problems, Namespaces and Helm (Port forwards, Custom resources and Secret
  sync are not drawn in the mock; they take the same table skeleton in the build); Logs (the toolbar keeps Since and
  Tail and drops the pod chips, which would name pods not yet read), Edit YAML, the object pane (pods, nodes, deployments, kinds, Helm), charts in
  the "loading" chart states, Topology "connecting", Assistant "reading", and the sidebar counts. A list with a pane
  open shows the list (a row was picked, so it was read) and a skeleton in the pane. Screens not listed (Argo CD,
  Flux, Scaling and the other Wave 10 to 11 screens, Twin) use the same parts in the build; the mock does not draw each.
- Examples: `#screen=pods&load=label`, `#screen=pods&sel=5&load=label`, `#screen=overview&load=partial`,
  `#screen=pods&sel=5&detailTab=metrics&podmet=loading&pane=expanded`, `#screen=pods&load=label&loadstyle=old`,
  `#screen=settings&setPane=appearance&motion=reduce`, `#screen=pods&load=label&shimmerAt=0.42`.
- Charts reading again (decisions 10 and 11): `podmet=` or `objmet=` `reread` (4 s), `rereadslow` (17 s) and
  `rereadlost`, for example `#screen=pods&sel=5&detailTab=metrics&pane=expanded&podmet=rereadslow`.

### Shots (`design/mock-shots-w18/`, 1440x900, crest pinned at 0.45)

01 pods first read (light, dark); 02 under 2 s, label hidden; 03 17 s, no answer yet; 04 timed out, error state;
05 refreshing, data kept; 06 old style; 07 pod pane reading (light, dark); 08 Overview first read (light, dark);
09 Overview partly read; 10 pod metrics charts loading (light, dark); 11 node metrics loading; 12 logs (light, dark);
13 Helm release pane (light, dark); 14 YAML; 15 Topology connecting; 16 Assistant reading; 17 Settings, Reduce motion
(light, dark); 18 Services list; 19 Overview old style; 20 pod pane at 17 s, timed out; 21 the Mock states panel; 22 pods first read
with Reduce motion (light, dark). 23 pod metrics reading again (light, dark); 24 the same at 17 s, no answer yet; 25 read again
lost, charts kept; 26 deployment metrics reading again.
Frame strip: `f1` to `f4` are the pods list at phases 0.30, 0.42, 0.54 and 0.66, and `f0` stacks them.

### Owner decisions (recommendation first)

1. **Crest colour.** A faint raspberry lead in front of a neutral crest (recommended: it ties loading to the accent
   and the freshness edge without colouring any value), or a neutral grey crest only.
2. **The freshness edge shimmers while connecting.** Recommended yes: it is the app's one signature. The other option
   is a plain grey edge.
3. **Reduced motion.** A slow opacity pulse at 10 fps (recommended: loading stays visible and is not motion), or fully
   static (`rmstyle=static`).
4. **Pane actions while the object is read.** Button-shaped bars (drawn), or real buttons drawn disabled with "Available
   once the pod has been read". Recommended: disabled real buttons in the build, because they keep the keys visible and
   the pane does not shift when the read lands. The mock shows bars so the two can be compared.
5. **Refresh in the pod pane.** `pod_detail/mod.rs` `refresh` replaces what was shown with "reading" on purpose (the old
   copy would be an older snapshot). The rule here says to keep data with a marker. Recommended: keep it, marked
   "Reading again", as every list does. A chart range change or a namespace scope change is a new question, not a
   refresh, so a skeleton there is right.
6. **Confirmation dry-run wait.** Keep the text ("Reading the object and asking the server for a dry run.",
   recommended, because the wait is short and the text says what is being checked), or give the dry-run box a
   skeleton too.
7. **Row count in table skeletons.** Ten rows fading out (recommended), or as many rows as fit the window.
8. **Refresh marker wording.** "Reading again · 15 pods as read at 14:05:22" on the dotted snapshot edge (recommended:
   it says what is happening and how old the rows are), or the existing stale or snapshot wording unchanged.
9. **States left without a skeleton.** First detection (Welcome), sign-in, lock, Twin investigating, the terminal,
   Connections and confirmations keep their current text or progress. Recommended: keep them, because each already
   says what it is waiting for and none of them is a grid of values being read.
10. **Charts reading again (same range), approved by the owner (2026-12-01): the marker.** Found while building the chart
    skeletons: on Read again or a step refresh with the same range, the drawn charts stay and nothing said a read was in
    flight, so a hung re-read was silent. Proposed: the charts stay exactly as drawn (source lines keep their own
    "sampled" time) and one marker sits under the History header: "Reading again · history as read at 14:04:10 · 4 s",
    with "Charts stay as last read until the new answer arrives." It counts from the request and from 15 s turns amber
    with ". No answer from the API server yet", as the first-read label does. The cached notice is not shown while
    reading. A range change is still a new question and gets the skeleton. Recommended: this marker, because it is the
    list rule applied to charts. The other option is to replace the charts with the skeleton on every re-read.
11. **A lost re-read, approved by the owner (2026-12-01): keep the charts.** Recommended: keep the charts and put "History was not read again. The request stopped before
    Prometheus answered. The charts below are as read at 14:04:10, not now." with Read again above them, since the
    charts are still true for their time. The other option is the current build behaviour: replace them with the
    "History was not read" card and draw nothing.

## Wave 19: UX review (2026-12-01)

The review is `docs/plans/ux-review-w19.md` (Top 10, By area, Quick wins). Every change is an override in the block
"Wave 19 (2026-12-01): UX review" near the end of `index.html`, keyed on the mock state `ux19` (on by default). With
`ux19=off` the mock draws as it was before, except the Overview pod count, which was a wrong number and is fixed for both.
Shots are in `design/mock-shots-w19/` as `NN-name-off.png` (before) and `NN-name-on.png` (after); 1440x900 unless the
name says 1024. A row needs an owner decision only where the last column says so.

| Id | Review item | What changed | Shots | Decision |
| --- | --- | --- | --- | --- |
| U1 | Top 1, Narrow widths | One column-priority model for Pods: when the table is wider than its box, whole columns drop in the order Age, Node, usage bar, Namespace, Memory, CPU, Restarts, Ready, Status, so a figure is never cut. A chip "N columns hidden" sits by Columns and opens it; the Columns menu says what was hidden for width. Re-runs on resize. Under 1240 px the Assistant drawer covers the window instead of squeezing the list | 03, 14, 23, 25 | No |
| U2 | Top 2, Quick win 1 | Overview Pods card derived from `PODS`: 10 / 15, "3 failing, 1 pending, 1 completed" (sums to 15); Objects by kind uses the same counts. A breakdown that does not sum is logged as an error. Not keyed on `ux19` | 01 | No |
| U3 | Top 3 | Each dock tab carries a context chip. When the active terminal is on another context than the screen: in the collapsed strip "Terminal on staging-eu, not prod-payments" with Switch; in the open dock a notice in that context's colour: "This terminal is on staging-eu. You are viewing prod-payments. Commands typed here run against staging-eu." with "Switch to a prod-payments terminal" (opens a new tab, the old one stays) | 05, 16 | No |
| U4 | Top 4, Dark mode, Quick wins 7 and 8 | Selected row: `--sheet-3` fill and a 3 px accent bar (no raspberry fill). Dark `--bad` moves from pink-red to `#EF8A6B`, so it no longer reads as the accent (Topology's red border too). Chart series use a categorical palette `--c19-0..7` with no red or pink, odd series dashed; Logs pod chips are neutral with a coloured dot. Conversation selection and dropdown selection use the same neutral fill and bar | 03, 11, 12, 27 to 30, 34 to 38 | Protected strip, see decision 3 |
| U5 | Top 5 | Stale or disconnected: status, ready, restarts, CPU and memory cells go to `--ink-3`, status pills become outlines, usage bars grey; CPU and Memory headers say "as of 14:02:10" (14:06:02 when disconnected) | 06, 38 | No |
| U6 | Top 6 | Conversations move into a header menu (`convmenu=1`). The contract is one line, "Reads only · proposes, you confirm · sends to api.example.com", with the full text in its info button; the full contract still shows in the empty and no-key states and on the first question (`asstfirst=1`) | 14, 15, 25, 33 | No |
| U7 | Top 7, Copy, Quick win 9 | Narrow pane: Logs, Shell, Forward, Edit, More. More holds "Ask in your AI CLI", then, set apart under "Changes the cluster, asks first", Evict… and Delete… in red (`podmore=1`). Expanded pane: everything visible, Evict and Delete on the right behind a divider. Evict has its own icon (eject). "1 restart". Protected: no More menu (nothing in it would act), the pane's note says why | 03, 04, 05, 10 | No |
| U8 | Top 8 | Overview: four short tiles (about 72 px) in one row, then Needs attention (two thirds) beside Capacity; under 880 px the tiles go 2x2 and the panels stack. The Wave 18 skeleton tiles follow the same layout | 01, 26 | No |
| U9 | Top 9, Quick win 6 | Sidebar counts: a neutral total and a red count of what is bad, from the same data: Nodes 4 ●1, Events 8 ●4, Pods 15 ●4 (3 failing, 1 pending; tooltip says so), Argo CD and Flux their degraded or failing counts, all derived from the mock data; Problems ●5 is the mock's fixed Problems count (no total is shown, as before). Words ("no access") stay as they were; skeleton pills are untouched. An empty pod list now shows 0, not 15 | all | No |
| U10 | Top 10, Quick wins 4 and 5 | Delete selected appears only once a row is ticked, as "N selected · Delete N pods… · Clear". Protected: no tick column, no bulk button, one muted line "No bulk delete on production: changes go through a pull request." (as Argo CD in Wave 17) | 02, 05, 31, 37 | Yes, decision 2 |
| U11 | Hierarchy | Home and Settings drop the cluster sidebar | 17, 19 | No |
| U12 | Hierarchy, Quick win 14 | The pane bar no longer repeats "Pod" | 03 | No |
| U13 | Hierarchy, Quick win 13 | Metrics tab: "Now" on one row; the sample line said once under History ("Every chart below: …"); a chart from another source keeps its own line | 11, 29 | No |
| U14 | Hierarchy, Copy | Error card holds Reconnect, Connection details and Copy error; the header Reconnect goes. Copy: "Pods are hidden because the last read can't be trusted as current." | 07 | Yes, decision 5 |
| U15 | Hierarchy, Quick win 12 | Logs: Follow/Paused, Previous instance and Export move into the toolbar; the header no longer wraps at 1440 | 12 | No |
| U16 | Density | Chart ticks are laid out at 11 screen px whatever the chart's scale; Memory ticks drop the unit (it is in the header). Gap labels that no longer fit their gap shorten to "no data", then hide. Topology names at 11.5 px and kinds at 10 px on screen, shortened from the middle when they do not fit; the full name stays in the tooltip and in Details | 11, 13 | No |
| U17 | Density, Quick win 11 | Topology opens at Fit (never above 100%, `tfit=1`), centred, with a swatch legend; the level reads "Fit · 76%" so the scale is said; zooming leaves Fit and starts at 100% | 13, 36 | No |
| U18 | Density | The status bar shows freshness only when the header does not | 02, 17 | Yes, decision 4 |
| U19 | Density | `rowh=28`: the Compact row setting at 28 px | 21 | Yes, decision 6 |
| U20 | Navigation | Narrow pane: "← Pods (15)" back link | 24 | No |
| U21 | Navigation | Sidebar collapses to icons with Ctrl+B or the Collapse button at its foot (`sbar=icons`); red counts ride on the icons. The Collapse button sits after the last group, so in a full sidebar it is below the fold at 900 px; Ctrl+B and its tooltip carry it | 20 | No |
| U22 | Navigation | Settings "Context" is "This context", with the app's own dropdown (`ctxdd=1`) instead of the native select | 17, 18 | No |
| U23 | States, Quick win 3 | Empty state agrees with the scope chip: "No pods in staging-eu … This is all namespaces, not a filter", or, scoped, names the namespaces in scope | 08, 32 | No |
| U24 | States, Quick win 4 | Hint bar lists only keys that act now: loading (Ctrl+K, ?), timed out (F5), empty (N), disconnected, no selection, a selection; protected drops S and Del | 02, 07, 08 | No |
| U25 | Wave 18 open questions | `crest=neutral` draws the neutral crest for comparison; raspberry stays the default | 22 | Yes, decision 1 |
| U26 | Copy, Quick win 10 | "Ask in your AI CLI" everywhere; "Add payments-gateway pods"; Metrics source helper follows the selected segment; External URL carries a "later" tag and a reason; Topology warning shortened to "Not fully ready: 1 of 3 ready. The reasons are in Events and Logs." | 10, 12, 13, 17 | No |
| U27 | Accessibility | Logs histogram gets a time axis and a legend (lines per 10 s, has an error line, tallest bar); chart series dashed in turn, with matching legend swatches (api solid, mesh-proxy dashed) | 12, 34, 35 | No |
| U28 | Accessibility | Tab and dock-tab × get 24 px hit areas (pane Expand and Close were 28 px already) | 02 | No |
| U29 | Narrow widths | The list filter collapses to an icon when the header row is under 860 px; `/` or a click opens it | 23, 24 | No |
| U30 | Narrow widths | Dock tab names shorten from the middle; the context is in the chip, so it stays visible | 16, 23 | No |
| U31 | Polish | `deleted=<pod index>`: the row stays, struck through, with "Delete sent 14:07:12 · waiting for the watch to confirm" | 09 | No |
| U32 | Polish | Pod fact rows get a "Copy as kubectl" button on hover (the exact `kubectl … -o jsonpath` command) | 10 | No |

Build-only, not drawn: focus trapped and restored in the pane, drawer and dialogs (review Accessibility); the Metrics
range remembered per context (Polish); Ctrl+J opening or focusing a terminal on the current context (Top 3); the
breakdown-sums-to-total check as an app test (Top 2); the column-priority model on every list, not only Pods (Top 1);
the bulk bar's per-pod confirmation flow (unchanged from today); the chart hover tooltip at 11 screen px (its box is laid
out in chart units, so the mock leaves it at today's size).

### Mock states and deep links

- `ux19=on|off` (Mock states: "Wave 19 UX review"), `rowh=37|28`, `crest=raspberry|neutral` (both also in the panel).
- `podmore=1`, `convmenu=1`, `asstfirst=1`, `ctxdd=1`, `sbar=icons`, `deleted=<pod index>`, `tfit=1|` (empty: at the
  zoom level), `chk19=6,7` (rows ticked by pod index) and `ns19=payments` (namespace scope), because `chk` and `ns` are
  lists the generic parser does not read.
- Examples: `#screen=pods&sel=payments-gateway-66b4d7c8f-lm5sd&podmore=1`, `#screen=pods&ctx=prod-payments&dock=1`,
  `#screen=pods&drawer=1&asst=ok&convmenu=1`, `#screen=settings&setPane=context&ctxdd=1`, `#screen=pods&deleted=6`,
  `#screen=pods&fresh=stale`, `#screen=pods&load=label&crest=neutral`, `#screen=pods&chk19=6,7`,
  `#screen=pods&data=empty&ns19=payments`, and any of these with `&ux19=off` for before.
- Every Wave 18 deep link still works with `ux19` on (`load=label`, `load=partial`, `sel=…&load=label`,
  `topo=connecting`, `asst=working` were checked, no console errors).

### Shots (`design/mock-shots-w19/`, each `-off` and `-on`)

01 Overview; 02 Pods; 03 pod pane; 04 More menu open; 05 protected Pods with pane; 06 stale; 07 timed out;
08 empty; 09 delete sent; 10 pod expanded; 11 pod Metrics; 12 Logs; 13 Topology; 14 Assistant; 15 Assistant
conversations; 16 dock on another context; 17 Settings > This context; 18 its dropdown; 19 Home; 20 icon sidebar;
21 compact rows; 22 neutral crest; 23 Pods at 1024; 24 pod pane at 1024; 25 Assistant at 1024; 26 Overview at 1024;
27 to 30 dark: Overview, pod pane, pod Metrics, Logs; 31 two rows ticked (bulk bar); 32 empty, scoped to payments;
33 Assistant first question (full contract); 34 and 35 checkout-api Metrics with the mesh-proxy series (light, dark);
36 to 38 dark: Topology, protected Pods with pane, stale; 39 the Mock states panel open (new selects at the end).
The `-off` shots match the pre-wave mock pixel for pixel except the Overview pod count and the Live dot's pulse
(checked against the base commit, which differs from itself in the same pixels).

### Owner decisions (recommendation first)

All eight approved by the owner as recommended, 2026-12-01, together with every row U1 to U32. For decision 5 the
build uses the recommended two lines (dropped watch, first read), not the single line the mock draws.

1. **Crest colour (U25).** The owner approved the raspberry lead in Wave 18 and it stays the default. The review
   recommends a neutral crest, because a raspberry shimmer next to the raspberry selection and pink-ish error colour
   adds to finding 4. Now that U4 takes raspberry off the selected row and off dark `--bad`, the collision is smaller.
   Recommended: keep raspberry. Alternative: neutral (`crest=neutral`, shot 22).
2. **Bulk delete on a protected context (U10).** UXW12-2/3 drew it "off with the reason"; the review and the Wave 17
   Argo CD precedent say no ticks and one muted line. Recommended: no ticks, one line (drawn), because a disabled
   control with nothing to do is a dead control. Alternative: keep the disabled button with its reason.
3. **Protected strip colour (U4).** Drawn neutral (sheet fill, lock, a bar in the context's own colour), because the
   accent-soft strip read as a selection or an error. Recommended: neutral. Alternative: keep the raspberry strip.
4. **Status bar freshness (U18).** Drawn hidden whenever the header already says it (lists, Overview), shown on
   screens without a header line (Settings, Home). Recommended: as drawn. Alternative: always show it, as today.
5. **Error card copy (U14).** The review's line says "the last read", which fits a watch that dropped but not a first
   read that never answered (the timeout state). Recommended: the review's line for a dropped watch, and "Pods are
   hidden because the API server has not answered yet." for a first read. Drawn: the review's line as written.
6. **Row height (U19).** Recommended: make 28 px the Compact setting and keep today's height as the default until the
   owner has looked at shot 21. Alternative: make 28 px the default.
7. **Filter collapse (U29).** W14 put the filter in the header. Recommended: collapse it to an icon only when the header
   row is narrow (drawn), so it stays where W14 put it. Alternative: leave it full width and let the header wrap.
8. **Topology text (U16).** At 11.5 screen px some names shorten from the middle at Fit. Recommended: as drawn, with
   the full name in the tooltip and Details. Alternative: keep the old 12 user-unit text, which is smaller than 9 px
   at Fit.

## Wave 20: one namespace control (2026-12-01)

Owner: "why do we have two different things for namespace, for search and selecting; have one only". The namespace
chip and the list filter become one field in the header row. Block "Wave 20 (2026-12-01): one namespace control" in
`index.html`, keyed on `nsone` (on by default; `nsone=off` draws the chip and the filter as before). Shots in
`design/mock-shots-w20/`. Approved by the owner, 2026-12-01, with ticking applying at once (the recommendation).

| Id | What | Shots |
| --- | --- | --- |
| N1 | One field: namespace tokens on the left (the scope: what KubeCortex AI watches), then the text (hides rows only, rule C5). No scope reads as an "All namespaces" token. Each token has its own × | 02, 04 |
| N2 | Typing filters rows as today (name, and namespace when the list spans several) and, when the text matches namespaces, lists them under the field with their pod counts, the first highlighted. A line at the top says what the text does: "Rows whose name or namespace contains “pay” are shown: 5 of 15 pods. This hides rows; it does not change what KubeCortex AI watches." | 05, 08 |
| N3 | Ticking a namespace scopes to it at once (no Apply); the text clears, because the scope now does that job. Enter scopes to the highlighted match. "All namespaces" in the list's footer clears the scope | 03, 06 |
| N4 | Keys: N opens the field with the list; / focuses the text; Backspace in an empty field removes the last token; Esc clears the text, then closes the list, then leaves the field | none |
| N5 | Screens without a list filter (Overview) get the same field without row filtering: "Add a namespace", N key hint | 07 |
| N6 | Narrow header (under 860 px): only the first token shows, the field keeps at least 200 px | 09 |
| N7 | The header no longer shows the context chip ("staging-eu") left of the field: the sidebar's context switcher, the tab strip's context colour, the status bar and (protected) the strip already name it. Owner request, 2026-12-01; approved by the owner, 2026-12-01 | 02, 10 |

Owner decision (recommendation first): ticking applies at once, as drawn, because the list is the control and an Apply
step was the reason for a separate dialog. Alternative: keep an Apply button in the list's footer.

The namespace dialog (`openNs`) stays for `nsone=off`. The Namespaces screen's "Enter: Scope to it" is unchanged and
adds the token.

## Wave 21: tabs from several clusters at once (2026-12-01)

Owner: "should we allow people to open different tabs from different clusters at the same time? When they click on
that it doesn't switch?" Recommendation drawn: one tab strip, grouped by cluster. Block "Wave 21 (2026-12-01)" in
`index.html`, keyed on `xtabs` (on by default; `xtabs=off` is today's one-cluster strip). Shots in
`design/mock-shots-w21/`. Approved by the owner, 2026-12-01, both decisions as recommended (grouped strip; pause after
10 minutes unviewed). The owner added: every object gets "Open in new tab" on right-click (Wave 22).

| Id | What | Shots |
| --- | --- | --- |
| X1 | Each tab belongs to the cluster it was opened on. Tabs sit in groups, each led by a label with the cluster's colour bar and name (a lock when protected); the active cluster's label is bold | 02, 03, 06 |
| X2 | Clicking a tab shows that cluster: the sidebar, the context switcher, the protected strip and the status bar follow the tab. Nothing closes | 03 |
| X3 | Clicking a cluster in the rail, or its group label, jumps to its last used tab; a cluster with no tabs opens its Overview in a new group. New tabs join their cluster's group; the same screen on two clusters is two tabs | 02, 03 |
| X4 | Right-click a group label: "Show prod-payments", "Close all prod-payments tabs" | 05 |
| X5 | A cluster not viewed for 10 minutes pauses its watches; its label says "paused" and its tabs go quiet; opening one of its tabs resumes them. Nothing on a paused tab reads as live | 04 |
| X6 | Inside a group the per-tab colour square is dropped (the group label carries it); tabs shrink to 78 px before the strip scrolls | 07 |

Owner decisions (recommendation first):
1. Grouped strip (drawn), or separate strips per cluster plus a split view to compare two clusters.
2. Pause after 10 minutes unviewed (drawn), or keep every open cluster's watches live (more API load and memory).

Engine: tabs are stored per context today (`shell/tab_set.rs`), and only the active context is watched. The build
moves the context into each tab and keeps watches for every cluster with open tabs, bounded by X5.

## Wave 22: one top bar, window buttons, look, new tabs, pointer (2026-12-01)

Owner: "move the overview/namespace into the top bar, let's not have two bars"; "fix the top minimize etc, redesign to
look more like Apple's latest design"; "when we hover over something we can click it should change into a hand"; "give
an option to open in a new tab for each of the things, like MongoDB Compass; right click overall". Block "Wave 22
(2026-12-01)" in `index.html`, keyed on `w22`, `w22look` and `wctl` (`cm=pod|ns|nav|tab|rail|link` opens a menu for
screenshots). Shots in `design/mock-shots-w22/`. Approved by the owner, 2026-12-01, all three decisions as recommended
(one bar; window buttons in the rail on Linux and macOS, at the right on Windows, with a setting; the rounded look).

| Id | What | Shots |
| --- | --- | --- |
| Y1 | One bar: tabs, then the namespace field and the freshness pill ("Live · 15 pods"; Overview shows "Live" alone), then search (icon and Ctrl K), terminal, Assistant. The title row is gone: the tab names the screen. About 45 px more for content | 01, 02 |
| Y2 | A screen with breadcrumb links or its own buttons keeps one slim row for them (Logs: "Deployments / checkout / checkout-api", Follow, Export); a stale or disconnected note stays as a banner under the bar, and Reconnect sits in the pill | 07, 12 |
| Y3 | The field grows when focused; under 1240 px it shrinks to its namespace token and the pill to "Live"; tabs scroll before anything is cut | 10, 13 |
| Y4 | The window's own title bar is gone. Window buttons at the top of the rail (three dots; macOS draws its own there), or at the right end of the bar (minimise, maximise, close). Empty space in the bar moves the window; double click maximises; the edges resize it | 02, 09 |
| Y5 | Look: the bar and sidebar sit on the window colour, content is one rounded sheet (16 px) below the bar, the selected tab is raised, toolbar buttons and the field are round, corners larger throughout. Light and dark | 01, 08, 11 (before) |
| Y6 | Right-click menus. Pod row or link: Open, Open in new tab, Open logs in new tab, Copy name, Copy as kubectl. Namespace: Scope to it, Open in new tab, Copy name. Sidebar item or link to a screen: Open, Open in new tab. Tab: Keep, Pin, Close, Close others, Close to the right, Close all of this cluster's tabs. Cluster in the rail: Show, Open Overview in new tab, Close all its tabs. Ctrl+click (Cmd+click) and middle click open in a new tab without the menu. Arrow keys and Esc work in the menu | 03 to 06 |
| Y7 | A hand pointer on everything that acts (buttons, links, tabs, rows, chips, menu items), the arrow on disabled controls and plain text, the text cursor in fields | all |

Owner decisions (recommendation first):
1. One bar (drawn), or keep the title row. Cost of one bar: at 1024 px with the sidebar open about two tabs show before the
   strip scrolls (Ctrl+B gives the room back).
2. Window buttons: at the top of the rail on Linux and macOS and at the right on Windows (drawn: rail), with a setting
   to move them; or always at the right.
3. The rounded look as drawn, or only the bar change without the new look.

Engine: `main.rs` builds the viewport with the system's decorations today. The build turns them off on Linux and
Windows (`with_decorations(false)`, the app draws the buttons, drag through `ViewportCommand::StartDrag`, edge resize
through `BeginResize`), and on macOS keeps the system's buttons in a full-size content view with a hidden title. egui
has no background blur, so "glass" is drawn as flat surfaces. Rounded window corners need a transparent window; where
the platform can't, the corners stay square. The pointer is one setting (`Visuals::interact_cursor`) plus checks that
disabled widgets keep the arrow.

## Wave 23: several namespaces at once (2026-12-05)

The namespace list takes several ticks (Wave 20 drew it; the app takes one namespace or all today). Block "Wave 23
(2026-12-05)" in `index.html`, keyed on `mns` (`denied`, `stale`, `loading`, `none`, `max`). Shots in
`design/mock-shots-w23/`. Approved by the owner, 2026-12-05, with the limit of ten as recommended.

| Id | What | Shots |
| --- | --- | --- |
| Z1 | The list has checkboxes; a tick applies at once. The bar shows the first namespace by name and the rest as "+2"; the tooltip and the list name them. The status bar says "3 namespaces" | 01, 02 |
| Z2 | Counts are summed over the namespaces in scope: "Live · 12 pods" | 01 |
| Z3 | One cannot be read: the rows of the others, "Partial · 7+ pods", and a note that names it with "Remove payments". In the list it says "no access", never "0 pods" | 03, 04, 09 |
| Z4 | One stopped updating: its rows stay, marked "as of 14:05"; "Part stale · 12 pods"; Reconnect | 05 |
| Z5 | One has not answered yet: "Connecting · 7+ pods so far" | 06 |
| Z6 | None can be read: a refusal that says so, never an empty list | 07 |
| Z7 | Ten at most; then the other boxes are off and the list points to All namespaces | 08 |
| Z8 | Right-click a namespace: "Add checkout to the scope", or "Remove" when several are in scope | none |

Owner decision (recommendation first): ten at most, because every namespace in scope is its own set of watches on the
API server. Alternative: no limit.

The partial states are drawn on Pods only; the other lists say the same in the same places.

Every checkbox is the square one of this list (the owner, 2026-12-05): 16 px, corner 4, a filled box with a tick, and a
dash when a select-all box covers rows of which only some are ticked. Radio buttons and segmented choices stay as they
are.

Engine: `NamespaceScope` gains a case for several namespaces. The live lists start one watch per namespace and merge
them in a stable order; the result is partial when any is refused, and as old as its oldest part. Reads that take one
namespace (Helm, secrets sync, gateway, custom resources) are asked once per namespace.

The list under the field now lines up with the field's right end, as built in Wave 22 (it covered the screen's toolbar).

## Wave 24: actions, workload logs, usage columns, copy files, debug containers (2026-12-05)

The owner asked for these five on 2026-12-05 and **approved every row below, with the three decisions, on 2026-12-05**.
Block "Wave 24 (2026-12-05)" in `index.html`. One mock-only key, `w24`, opens each state (the list is `W24_STATES`; also in
the Mock states panel), for example `#w24=del-ns`. Shots in `design/mock-shots-w24/`.

| Id | What | States (`w24`) | Shots |
| --- | --- | --- | --- |
| A1 | Every kind's pane and right-click menu has Delete. StatefulSets also have Scale, Restart and Logs; DaemonSets Restart and Logs; Jobs Logs | none, `menu` | 01, 02 |
| A2 | The confirmation says what is lost and what stays. A namespace needs its name typed | `del-sts`, `del-ns`, `del-owned` | 03, 04 |
| A3 | Refused by RBAC; changed since it was shown; accepted but waiting for a finalizer | `del-denied`, `del-moved`, `del-wait` | 05 |
| A4 | Scale and restart. With the update strategy OnDelete a restart replaces no pod, and the confirmation says so | `scale-sts`, `restart-ds`, `restart-od` | 06 |
| A5 | Protected context (A11): no Delete, Scale or Restart; a note says why | `#screen=statefulsets&gsel=statefulsets:0&ctx=prod-payments` | 07 |
| L1 | Logs of a workload: every pod and container, in time order, each line with its pod | `log` | none |
| L2 | JSON lines as a message and fields; a click opens the whole object. A line that is not valid JSON is shown as it came | `log-json` | 08 |
| L3 | A pod that does not answer; more than 20 containers; no pods; no access. The pill is never "Live" over missing lines | `log-part`, `log-many`, `log-none`, `log-denied` | 09 |
| C1 | CPU and Memory in Pods, from metrics-server, as plain figures. The old bar had no stated scale, so it is gone | none | 10 |
| C2 | Drag a column's edge; double click puts it back | `col-drag` | 10 |
| C3 | Unknown is a dash with its reason, never zero: no metrics server, no access, not sampled yet | `col-none`, `col-denied`, `col-gap` | 11 |
| F1 | Copy from a pod: a read, so no confirmation. A file that exists here asks first | `cp-from`, `cp-run`, `cp-ask` | 12, 13 |
| F2 | Links, paths outside the chosen folder and special files are never written, and are listed | `cp-done` | 14 |
| F3 | Copy to a pod goes through the confirmation | `cp-to`, `cp-sure` | 15 |
| F4 | No tar in the container, connection dropped, no access | `cp-notar`, `cp-cut`, `cp-denied` | 16 |
| D1 | Debug container: image and whose processes it sees, then the confirmation. It cannot be removed from the pod, and the confirmation says so | `dbg`, `dbg-sure` | 17, 18 |
| D2 | Refused, starting, image not pulled, shell open | `dbg-denied`, `dbg-wait`, `dbg-pull`, `dbg-open` | 19, 20 |

Owner decisions (approved 2026-12-05):

1. Deleting a namespace needs its name typed on every context. Not chosen: only a normal confirmation.
2. Column widths are remembered between starts. Not chosen: until the app quits, as the panes do.
3. Nodes and custom resource definitions get no Delete: both take much more with them than one object. Not chosen: offer
   both, with the name typed.

## Feature gaps: ten capabilities on the cluster and object screens (2026-12-09)

Source: the feature survey of 2026-12-09 (public docs and release notes only; clean room, our own words and
layout). Everything sits in one block of `index.html` ("Feature gaps", just above Wave 28) that wraps existing
functions; no base line was edited. Nothing here touches the twin screens, the assistant or the Settings AI panes,
which the SRE agent work replaces. Mock states are `g*` keys in the mock bar ("Gaps ...") and deep links.

| # | Where | What it shows | Mock states (deep link keys) |
|---|---|---|---|
| 1 | History tab on Deployment, StatefulSet, DaemonSet, Service, Ingress, ConfigMap, volume claim and pod panes | One newest-first list of events and the spec and status changes KubeCortex AI recorded while watching, each with a diff and the field manager that wrote it (never a person). The first warning is marked and the changes in the 15 minutes before it are tinted, with a summary line. Sensitive env values say "changed, value not shown". Coverage is stated: nothing before recording started is claimed; events reach back about an hour. | `ghist` = recorded since 13:02, `fresh` (opened at 14:01, before unknown), `denied` (events forbidden), `empty`; filter `ghf` = all, warn, chg |
| 2 | References section on workload, pod and Ingress panes; Broken reference rows on Problems | Each ConfigMap, Secret (name only), ServiceAccount, Service and class the object points at: Found, Missing, or Unknown when the read is refused (never Missing). A missing one says what breaks. | `grefs` = one missing, `ok`, `denied` |
| 3 | Problems | New detectors: LoadBalancer with no address, disruption budget allowing 0, admission refusal (quota), stuck deleting (finalizer named), pod stuck after scheduling (volume attach), volume Lost, false condition on an operator object (cert-manager Certificate), aggregated API unavailable, kubelet version skew, broken reference. Each row names its detector. Checks that could not run are one line with details on click. | `gprob` = default, `partial`, `first`, `empty` |
| 4 | Problems | By cause (default) or one row each. Groups follow the SRE design's precedence (node, missing objects, pod, owner) and say why they are grouped. "What changed before" links to the History tab or the Helm release; when nothing was recorded it says so. New marks since the last look, and Mark as seen. Row actions are taken from the base Problems screen, so other branches' changes to them flow through. | `gpview` = group, flat; `gseen` |

Ungrouped problems get their own one-problem heading (owner fix 2026-12-09): in By cause every row sits under a heading bar that counts it, so a problem that groups with nothing (for example the aggregated API row) has a heading naming its object, "1 problem" and its own "What changed before" line, instead of sitting under the previous group's heading.
| 5 | Path tab on Service and Ingress panes | Hop by hop from rule, address or Gateway route to Service, port, ready endpoints and a NetworkPolicy prediction; the first broken hop is named, later hops are "Not checked". Live DNS, TCP, TLS and HTTP checks run only on a button: from this computer (Ingress) or through the API server proxy. No pod is created. | `gpath` = degraded, `nopods`, `unsup` (policy kind not read); `gpsrc` = checkout, ingress, route; `gprobe` = not run, `ran`, `proxy403`; `gvia` = pc, proxy |
| 6 | Traffic section on the workload Metrics tab | Requests per second, 5xx share, p50 and p95, CPU throttling, and a per-pod table marking the odd pod out. From the user's Prometheus (Wave 16 source and closed query list). | `gred` = values, `partial`, `nomesh` (Unsupported tiles, throttling still shown), `noprom` (Not set) |
| 7 | Upgrade check screen (Cluster) | For v1.35, v1.36 or v1.37: removed APIs still in use, kubelet skew against the skew policy (up to 3 minors older, never newer), disruption budgets that would hold up a drain, risky webhooks and aggregated APIs. Read only. Two-step targets say the control plane moves one minor at a time. | `gupg` = 1.35, 1.36, 1.37 (no removal table: Unsupported for that part); `gupgst` = partial |
| 8 | Secrets: Certificates view; Certificate section on TLS Secret panes | Subject, SANs, issuer, dates, public key type and chain, sorted by expiry. | `gsec` = certs; `gcert` = read, `bad` (not PEM: Unsupported), `denied` (Unknown) |
| 9 | Best practice screen (Cluster); Best practice section on workload panes | Reliability, resource, image and Pod Security (baseline, restricted) checks with the workloads failing each. Skip here per object and check, with Undo. | `gskip` = comma list of `check:workload` |
| 10 | Hooks tab on the Helm release page | The release's hooks (phase, weight, delete policy, result; in the mock both are post-upgrade hooks, since revision 3's objects are already applied); for the failed one its Job, last pod, events and a masked 6-line log snippet, and the likely cause marked "Found by KubeCortex AI". When the delete policy removed the Job, pod and log are gone and the cause says Not known. | `ghook` = failing (post-upgrade hook, release pending-upgrade), `failed` (release failed), `gone` |

Data changed for consistency: node ip-10-4-3-08 now runs kubelet v1.31.6 (feeds the skew detector and the upgrade
check), the dashboards Ingress points at the missing Service dash-web and Secret dash-tls, and Problems counts 18.

### Owner decisions needed

- **D7, certificates (feature 8). Needs the owner's OK before it is built.** Reading `tls.crt` means getting the
  Secret, and the API answers with `tls.key` in the same response. The certificate check reads only `tls.crt` and drops
  `tls.key` unparsed; it never shows, logs, keeps or sends it. (The existing Reveal on the Secret pane is unchanged.) The Certificates view reads every TLS Secret the user
  may get, without a reveal click; D7 today says Secret values stay hidden until an explicit reveal. Options: allow
  the public certificate as a stated exception to D7 (recommended), or read certificates only on a click per Secret.
- **Skip for best-practice checks (feature 9).** Drawn as a local skip kept in the app's settings per context:
  no cluster write, no confirmation, same on production. The alternative is an annotation on the object, which the
  whole team sees but is a cluster write (A4 confirmation, and a pull request on production under A11).
- **Upgrade check rows are sample data.** The removed-API rows (`resource.k8s.io/v1beta1`,
  `storagemigration.k8s.io/v1alpha1` shown as removed in v1.35) are made up for the mock and were not checked
  against any source. The UI line says only where the app gets the list (the Kubernetes deprecated API guide,
  bundled with the app version). The real table must be derived per release from that guide with provenance (A6). The skew rule (kubelet
  up to 3 minors older than the API server, never newer) and one-minor-at-a-time control plane upgrades are the
  upstream policy.
- **History retention.** Drawn as kept in memory for the session. Keeping it across restarts needs a store and a
  retention choice.
- **Live path checks from this computer** contact the Ingress host on a button press, which D6 already allows as an
  explicit user action; the Offline switch should block them.

### Shots

Rendered headless at 1600x1000 with the mock bar hidden, one or two per feature: `f1-history-*`, `f2-refs-*`,
`f3-problems-*`, `f4-problems-grouped`, `f5-path-*`, `f6-traffic-*`, `f7-upgrade-*`, `f8-cert*`, `f9-checks-*`,
`f10-helm-hook-*`. Not committed; the owner reviews them before this is approved.

## Wave 25: every pane shows the whole object (2026-12-05)

The owner opened a node and asked "why don't we show all the details like lens does, where is labels and other stuff??".
**Approved 2026-12-05** ("Approve, build"), rows D1 to D14 as drawn. Block "Wave 25 (2026-12-05)" in `index.html`.
One mock-only key, `w25`, opens each state, for example `#screen=nodes&gsel=nodes:0&w25=part`. Shots in `design/mock-shots-w25/`.
The contents come from the Kubernetes API types, not from another app.

| Id | What | States (`w25`) | Shots |
| --- | --- | --- | --- |
| D1 | The Overview tab has folding sections. What people need first is on top and open; long lists are folded, with their count | none, `all` | 01, 05, 06, 09, 11 |
| D2 | Node: requests against what the node can give to pods, labels, taints, conditions, pods, capacity, system, images | none | 01, 16, 17 |
| D11 | Pods are the Pods screen's table in every pane that lists them (node, Deployment, StatefulSet, DaemonSet, Job, Service endpoints): name first, columns that line up, failing first, the same hover, click and right-click menu. Wide: every column. Narrow: Name, Status, Restarts, Age | none | 01, 09, 11, 15, 16, 18, 19, 22, 23, 25, 27, 28 |
| D14 | Owner request 2026-12-05: the pane opens at half the window in every list (it was a fixed 380 px, 20% of a 1920 px window). The list keeps at least 440 px, or half the room beside the sidebar when that is less, so at 1280 px the pane is a little under half. A dragged width is kept. The list's name stays readable and whole columns go, the right-most first and a status last, with "N columns hidden". A name that does not fit is cut in the middle, so its last part always shows; the whole name is on hover, and copy and filter use it | none | 01, 05, 09, 11 |
| D12 | No metrics server: the CPU and Memory columns go, and one line says why | `#metrics=none` | 21, 26 |
| D13 | Conditions, ReplicaSets, images, ports and recent jobs are tables too. Labels, annotations, environment, mounts and volumes are two columns | none, `all` | 06, 18, 20, 24 |
| D3 | Pod: each container with requests, limits, ports, environment, mounts and probes; init containers, volumes, scheduling | none, `all` | 05, 06 |
| D4 | Deployment: pods, labels, pod template, conditions, ReplicaSets, rollout settings. Service: ports, endpoints, selector, network | none | 09, 11 |
| D5 | Every other kind: its own sections, then labels, annotations and the object's own facts | none | 14, 15, 22, 23, 24 |
| D6 | More than 8 labels: 6, then "Show all 34", which adds a filter | `many` | 03 |
| D7 | A long value is cut at three lines, with "Show all" and its size | `long` | 07 |
| D8 | What is not set is one line at the end, not a row of empty sections | `none` | 04, 08 |
| D9 | Partly refused: sums say "at least" and name what is missing; a refused list is never an empty one | `part`, `denied` | 02, 10, 12, 13 |
| D10 | Values from a Secret are shown as a reference. `last-applied-configuration` is never shown. On a Secret every annotation shows only its size | none | 06, 14 |

The first drawing put a status pill before each pod's name; the owner rejected it ("what is this pod view man ?"), so D11 replaces it.
"Show all 38" opens the rest in place. The Pods screen's filter cannot pick a node, and opening it would lose the node being looked at.
A ReplicaSet has no pane of its own in the app; its pods are listed in the Deployment's.

Decided with the approval:

1. Plain values in a container's environment are shown as written, as the YAML tab does. Values from Secrets never are, only
   the reference.
2. A section the user opens or closes stays that way on the next object, until the app quits.

## SRE agent (2026-12-09)

Replaces the SRE twin and the Assistant panel. Design: `docs/plans/2026-12-09-sre-agent-design.md`.

**Removed.** Twin screens (Home, Incident, Findings, Memory, Policies, Approvals, Activity log), the
Assistant panel and `Ctrl+I`, the sparkle button, Settings > Assistant (provider, endpoint, API key,
model) and the twin settings, and their mock-bar selectors (`twin`, `rules`, `invrun`, `propst`, `gitst`,
`apst`, `asst`, `kc`). "Ask why" buttons became "Open issue". The production `prodpr=twin` option is gone.

**Where it is.** "SRE agent" sits under Go to in the sidebar (rail item in the rail shell) with the count
of issues that need attention (owner rule, PR 56). Home starts with an "Issues" card holding the top 3.

**Issues list** (`#screen=sre`). One status line: Running or Paused, watched contexts, last triage and by
which command, coverage ("18 of 21 detectors run", with "Why not 21"). When triage cannot run, one compact
line says why (off, not set, hourly limit reached, command failed) with Details or Settings, never a
banner; affected issues show **Not triaged**. Filters: context, verdict, Open, Cleared, Dismissed. Rows per
design section 4: severity, title, context and namespace, findings, verdict chip, age, "new". Noise is
hidden behind "Show N hidden as noise". Single click opens the right pane, double click or Enter the page.

**Issue** (`#screen=sre&gsel=sre:r1`, `&pane=expanded` for the page). Summary; **Why it matters**, labelled
with the command ("Claude Code says"); **Evidence**: each detector reading with Live or Snapshot and its
time; **What changed before**; **Explain more** (ask a follow-up; answers are kept under the issue);
**What the AI tool gets** (the masked brief). Actions: Send to AI, Dismiss, Snooze (menu), Mute this kind
here. Sent: "Waiting in the outbox; picked up by <client> at <time>" once an MCP client reads it. On a
production context (issue r6 on prod-payments) the actions are the same, with a note that any change an
AI tool proposes becomes a pull request draft (A11) and whether the context is exposed over MCP.

**Settings > SRE agent** (`#screen=settings&setPane=sre`). On or off; watched contexts; triage command
presets (Claude Code, Codex, Gemini CLI, Local model via ollama, Custom command), listed only when found on
PATH, with Test and its result; Triage automatically (off until turned on; says what is sent and to whom);
Send log lines (cap, masked); triage runs per hour; detector thresholds; mute rules with Remove.

**MCP server > Connect your AI tool** (`#screen=settings&setPane=mcp&mcptab=connect&connect=claude-desktop`).
Tool picker (Claude Code, Claude Desktop, Codex, Cursor, VS Code, Gemini CLI, Other), a copy-ready snippet that
runs `kubecortex-mcp-bridge` with a per-client token placeholder, Create a token, the connected clients, and
the note that Claude Code sessions started with channels get sent issues pushed in. The design (section 6)
puts Connect under SRE agent settings; the mock puts it under MCP server, where tokens and clients already
live, and links to it from SRE agent settings. New MCP state `auto`: the server started with the agent.

**External URL** (Settings > This context > Metrics source; `#screen=settings&setPane=context&promext=set`).
URL; authentication None, Bearer token, Basic, or AWS SigV4 (region, then a named profile or access keys);
credentials kept in the keychain only; Test with results Reachable, Refused, Can't connect, Not Prometheus,
Offline switch on; the note that the Offline switch blocks it.

**Mock states** (selector, deep-link key): agent `running|paused|off`; triage `on|off|notset|limit|failed`;
issue selector (r1 Needs attention, r4 Can wait, r7 Noise, r9 Not triaged, r6 production; deep link
`gsel=sre:<id>&pane=expanded`); sent `|waiting|picked`; updates `updchk=weekly`; explain `|asking|none` (empty = one kept answer); `sretest` `|ok|fail`; `promext`, `extauth`
`none|bearer|basic|sigv4`, `sigv4src` `profile|keys`, `exttest` `|ok|refused|unreach|notprom|offline`;
`mcp=auto`. Examples: `#screen=sre&gsel=sre:r1&pane=expanded&sent=picked`, `#screen=sre&triage=failed`,
`#screen=sre&gsel=sre:r6&pane=expanded`, `#screen=settings&setPane=context&promext=set&extauth=sigv4&exttest=ok`.

**Not drawn.** The Explain-more answer streaming, the Custom-command edit dialog beyond its field, a
channel push arriving inside a Claude Code session (outside the app), and the agent's own log file.

### F7: no greyed-out "later" placeholders (2026-12-09)

Built: External URL (above); Git hosts (GitHub: token, Connect, connected state, Remove; Open pull request
in the production dialog works once connected); Updates (Off or Weekly, with what Weekly sends; a standing
choice turned on in Settings counts as an explicit action under rule F6); KEDA Pause on every ScaledObject
(was "Not drawn in the mock"; the dialog names the picked object);
CLI tools Detect with no tools explains itself instead of being greyed; "Choose a Service" became
"Use an External URL".

Removed: Helm Upgrade and Install chart and their forms (`docs/plans/wave-6.md` keeps install and upgrade
out of scope; no plan covers them yet); Appearance High contrast ("later wave"); Settings Watch reconnect
(said "Not available"); Secret values "Reveal all keys" (replaced by the rule in words: one key at a time);
Scaling chain on ScaledObjects other than orders-worker and Promote on Rollouts other than the main one
(both greyed as "Not drawn in the mock"; the mock has no chain or step data for them).

Kept, because they depend on state rather than waiting for a later build: production buttons off with the
A11 reason, web-mode "desktop only" buttons, Use selected before a source is picked, token Copy after the
token was hidden, Roll back on the current or a broken revision, Open pull request without a Git host,
bulk actions with nothing ticked, Diff on a new object, Edit YAML on a Secret, transport and port while the
MCP server runs, Promote on a complete Rollout, New forward in web mode, Add file and Paste kubeconfig in web mode.

## Wave 40 gaps: timeline and compare, permissions, vulnerabilities and cost, workload actions (2026-12-12)

The owner approved mocking four feature areas on 2026-12-12. They came from a survey of a competing tool's public
docs; the designs here are our own, in this app's existing components and wording (clean room, rule F5). Plan:
`docs/plans/2026-12-12-wave-40-gaps.md` (API reads, open questions). One block of `index.html` ("Wave 40 gaps", just above
the deep-link parser) wraps existing functions; no earlier line was edited. Mock-only state keys start with `w40`, are strings
and appear in the Mock states panel as "W40 ...". All data is fictional (CVE ids are `CVE-2099-...`, prices are made up).

**Sidebar placement (decided here, the owner may move them):** Timeline under Cluster, after Events (it is the cluster-wide
sibling of Events). Permissions under Access, after Roles and bindings. Compare under Tools, after Topology (it is started from a
selection or a pane, so it is a tool, not a kind). A new group **Insights** before Custom resources holds Vulnerabilities and Cost:
both read an optional tool, so the entries always exist and the screen says "Not installed" in one line.

**Reused, not duplicated:** the Roles and bindings and Service accounts lists (their rows are the bindings and subjects the
Permissions screen resolves; deploy-bot has the 3 bindings its "Bound roles" column says); the History tab's data (`gPG`, `gFS`
rows, diff markup, the session-only statement) feeds the Timeline; `EVENTS` feeds it too; the object side pane
(`PANE_DETAIL`, `wrap` rules, Esc, arrows, expand); the Edit YAML conflict view's code block styling for Compare; the Prometheus
ProxyForbidden card, rule snippet and transport wording for the Cost source; `gLine` for every compact partial or not-installed line;
the confirmation dialog, `MANAGED`/`mgChip` ownership chips, `HELM`, the Scale form-then-confirm pattern and the A11 pull request
dialog (`prodBody`) for the workload actions; `access_review.rs` (SelfSubjectAccessReview) is what My permissions points at for exact answers.

### Timeline (Cluster > Timeline)

Newest first. Events come from the API server (about the last hour); spec and status changes are what the app saw since 13:02
and are saved locally (decided 2026-12-12): a capped store per context, 7 days or 50 MiB, oldest dropped first, in the app's data folder; the screen says where and for how long. Events are not stored. Each row: time and kind chip, object (kind,
namespace), what, and who wrote it (component or field manager, never a person). A change row has a Diff toggle. Clicking a row opens
that object in the side pane (its rows in this timeline, Open in its list). 6 hours says it knows no more than 1 hour does.
Partial: events forbidden in two namespaces are named in one compact line, whose Details open a pane listing each namespace with its
rule to grant; their changes still show. Empty: says it is the cluster, not a filter.

| State | Hash |
| --- | --- |
| Feed (1 hour, payments-gateway Spec diff open) | `#screen=timeline` |
| Object pane (row); add `&pane=expanded` | `#screen=timeline&gsel=timeline:deployments.payments-gateway~pg-spec` |
| Filters | `&w40tns=checkout`, `&w40tk=Pod`, `&w40tw=1` (warnings only), `&w40tr=15m` or `6h`, `&w40tx=<row id>` (diff open: `pg-spec`, `pg-status`, `fs-spec`, `co-status`, `cm-spec`, `nd-status`) |
| Empty | `#screen=timeline&w40tl=empty` |
| Partial (events forbidden in ledger-sync and monitoring), details pane | `#screen=timeline&w40tl=partial&gsel=timeline:_read` |
| Saved changes could not be read (one compact line, events still shown) | `#screen=timeline&w40st=unreadable` |
| Saved changes from an older schema | `#screen=timeline&w40st=schema` |
| A Secret change: key names and sizes only (D7) | `#screen=timeline&w40tx=sc-spec` |
| Settings > Context > Saved history (retention, size, Clear history); the Clear history dialog | `#screen=settings&setPane=context` (+ `&w40st=unreadable`), `#w40form=clear-history` |

Stored diffs never hold Secret values or sensitive ConfigMap values (D7); Secret changes keep key names and value sizes. The per-object History tab
reads the same store (its text now says "Saved on this computer for 7 days"). The 50 MiB cap per context is our choice, not measured; open to change.

### Compare (Tools > Compare)

Two pickers (kind, name) for A and B. Different kinds are refused in words; two Secrets compare by key name only (decided 2026-12-12): each key is
Added, Removed, Changed or Same, with the value size in bytes, never a value (rule D7). Managed and noisy fields (`status`, `metadata.managedFields`,
`resourceVersion`, `uid`, `creationTimestamp`) are hidden and counted, behind Show managed and noisy fields. Lines can be All or
Differences only. Entry points: tick exactly two pods in Pods and press Compare (any other count explains itself by toast, the button is
not greyed); Compare with... on a Deployment, Service or ConfigMap pane (lists only the same kind, so the refusal comes from the
pickers on this screen). Kinds drawn: Deployment, Pod, Service, ConfigMap, Secret (key names and sizes).

| State | Hash |
| --- | --- |
| Two Deployments (default) | `#screen=compare` |
| Managed and noisy fields shown; differences only | `#screen=compare&w40noise=1`, `#screen=compare&w40only=1` |
| Two Pods | `#screen=compare&w40cmp=pods` |
| Two ConfigMaps (custom pick) | `#screen=compare&w40cmp=custom&w40a=configmaps:gateway-config&w40b=configmaps:checkout-flags` |
| Different kinds refused | `#screen=compare&w40cmp=kinds` |
| Two Secrets: key names and sizes only | `#screen=compare&w40cmp=secret` |
| Only A picked; nothing picked | `#screen=compare&w40cmp=one`, `#screen=compare&w40cmp=none` |
| Pods with two rows ticked | `#screen=pods&chk=2,3` |
| Compare with... picker | `#w40form=compare-pick` |

### Permissions (Access > Permissions)

Who has access: pick a subject; Broad access flags (wildcard verbs or resources, read of Secrets cluster-wide, pods/exec, escalate or
bind, impersonate, nodes/proxy; a flag reached through a wildcard says so); Bindings (RoleBinding and ClusterRoleBinding, with the
namespace; a row opens the binding and the rules of its role in the pane); Effective rules merged per resource and scope, with
the bindings each came from. Stated on screen: computed from RBAC objects only (a webhook or node authorizer can add more), and a
user's groups come from the identity provider, which the cluster does not ask, so they are not added. A flag describes what rules
allow; it never says the access is wrong. My permissions: SelfSubjectRulesReview for one namespace at a time (picker), identity line,
same flags and rules table; it can be incomplete and says so, and points at the exact per-action check the app already uses for
Secret reveal. Aggregated ClusterRoles (view, edit) show the labelled ClusterRoles they aggregate from in the pane.

| State | Hash |
| --- | --- |
| Who has access, deploy-bot (cluster-admin, all six flags) | `#screen=perms` |
| Other subjects | `&w40ps=sa-payments-gateway`, `sa-checkout-api`, `grp-payments-oncall`, `grp-checkout-devs`, `grp-security-audit`, `usr-dev` |
| Aggregated ClusterRole pane | `#screen=perms&w40ps=grp-payments-oncall&gsel=perms:role.view` |
| Binding pane | `#screen=perms&gsel=perms:bind.deploy-bot-ingress` |
| Forbidden to list bindings | `#screen=perms&w40perm=forbid` |
| My permissions (namespace picker) | `#screen=perms&w40pm=me`, `&w40pns=checkout` |
| My review reported incomplete | `#screen=perms&w40pm=me&w40perm=incomplete` |
| View permissions from a ServiceAccount | `#screen=sa&gsel=sa:2` |

### Vulnerabilities and Cost (Insights)

Both draw "Not installed" as one compact line with Details, never a banner, and "No report" and "No data yet" are never drawn as 0 or
$0.00. Both are snapshots (read once; F5 reads again).

Vulnerabilities (Trivy Operator `VulnerabilityReport`): per image of a running container, Critical and High counts, the workloads
running it, report age; the pane has report facts, Medium and Low counts (not listed) and the Critical and High CVE list with the fixed
version ("No fix available" when the report has none). Stale = older than 24 h, the operator's default re-scan interval.

| State | Hash |
| --- | --- |
| Reports; an image pane | `#screen=vulns`, `#screen=vulns&gsel=vulns:cart-worker` |
| Not installed | `#screen=vulns&w40v=notinst` |
| Stale (every report 3 days old) | `#screen=vulns&w40v=stale` |
| An image with no report | `#screen=vulns&w40v=noreport&gsel=vulns:metrics-relay` |

Cost (OpenCost `allocation/compute`, through the API server service proxy like Prometheus): window 24 h, 7 days or 30 days;
by namespace or by workload; cost split into CPU, memory and storage; CPU cores and memory GiB requested against used (window
averages). The pane draws the two comparisons as bars and says it changes no request. Money is integer cents (rule A8): OpenCost's float JSON is parsed once at the boundary into a typed amount, and a value that is
not finite is Unsupported (decided 2026-12-12). Settings > Context gets a **Cost source** row under Metrics source with the same card: reachable, not installed, no
permission (403 with the `services/proxy` rule to add, Copy the rule), no data yet.

| State | Hash |
| --- | --- |
| By namespace, 7 days; namespace pane | `#screen=cost`, `#screen=cost&gsel=cost:ns.payments` |
| By workload, 30 days; workload pane | `#screen=cost&w40cb=wl&w40cw=30d&gsel=cost:wl.fraud-score` |
| A value OpenCost sent is not finite: that row is Unsupported, not $0.00 | `#screen=cost&w40c=unsupported&w40cb=wl` |
| Not installed | `#screen=cost&w40c=notinst` |
| Proxy forbidden (403) | `#screen=cost&w40c=forbidden` |
| No data yet | `#screen=cost&w40c=nodata` |
| Cost source row | `#screen=settings&setPane=context` plus `&w40c=notinst`, `forbidden`, `nodata` |

### Workload actions

The existing confirmation (context, namespace, kind, name, effect, server dry run). Ownership warnings reuse the amber notice that
Scale, Pause and Sync already carry inside the dialog (the "no amber boxes" rule is for screens and partial reads, not this).

- **Trigger now** (CronJob pane, the old inert "Run now" is replaced): creates Job `<cronjob>-manual-<HHMM>` (the name is fixed before
  the dry run, so the name shown is the name created) from `spec.jobTemplate`; says a suspended CronJob stays suspended and that
  concurrencyPolicy applies to scheduled runs only. Ownership note is informational: the Job is created outside Git and owned by the CronJob.
- **Suspend / Resume**: `spec.suspend`; Resume says a run may start for the most recent missed time when no startingDeadlineSeconds is set.
  Owned by Flux, Argo CD or Helm: the warning says what each does with a live change.
- **Set image** (Deployment, StatefulSet, DaemonSet panes): form per container with the current image and an input for the new one,
  Next opens the confirmation with a current-to-new table and "The rollout it starts" (new ReplicaSet and revision, old one kept for
  Roll back, order of replacement per kind, a wrong tag shows as ImagePullBackOff). The dry run line says it does not check that the image exists.
- Dry run refused (Mock states "W40 Workload action dry run"): quota for Trigger now, RBAC for Suspend, an admission webhook for Set image.
  The button is disabled and the reason is in the dialog.
- **Protected contexts follow A11, so no direct write and no typed name is reached (decided 2026-12-12):** Trigger now is not offered (button disabled with the
  standard reason, like Restart: it creates an object Git does not hold); Suspend, Resume and Set image end in the prepared-for-Git
  notice (`openProdDraft`, see "No pull-request flow (2026-12-12)"; Set image after its form). Decided in the plan.

| State | Hash |
| --- | --- |
| CronJob pane with Trigger now and Suspend | `#screen=cronjobs&gsel=cronjobs:0` |
| Trigger now (Helm-owned CronJob, passes) | `#confirm=cj-trigger` |
| Trigger now, dry run refused | `#confirm=cj-trigger&w40dry=refused` |
| Suspend, owned by Helm; Resume, owned by Flux | `#confirm=cj-suspend`, `#confirm=cj-resume` |
| Suspend, dry run refused | `#confirm=cj-suspend&w40dry=refused` |
| Set image form | `#w40form=set-image` (add `&screen=deployments&gsel=deployments:2` for another Deployment) |
| Set image, owned by Flux (checkout-api); by Argo CD and Helm (payments-gateway); by Helm (edge-proxy); unowned (fraud-score) | `#confirm=set-image&screen=deployments&gsel=deployments:0`, `...gsel=deployments:2`, `...gsel=deployments:4`, `#confirm=set-image&screen=statefulsets&gsel=statefulsets:0` |
| Set image, dry run refused | `#confirm=set-image&w40dry=refused&screen=deployments&gsel=deployments:0` |
| Protected: Trigger now disabled | `#screen=cronjobs&gsel=cronjobs:0&ctx=prod-payments` |
| Protected: Suspend and Set image prepared for Git | `#confirm=cj-suspend&ctx=prod-payments`, `#confirm=set-image&ctx=prod-payments&screen=deployments&gsel=deployments:2` |

## Limitations of the mock

- Buttons other than navigation, confirmations, dialogs and toggles do nothing. The "Mock states"
  panel can be collapsed from its title.
- The SRE agent's issues are fixed fictional data on staging-eu, kind-dev and prod-payments. Pause and
  Resume, the filters, Send to AI, Dismiss, Snooze, Mute, Explain more and the mock-bar states work; the
  typed question goes nowhere and the answer is fixed text.
- Counts in the sidebar are fixed numbers (Wave 19 derives the red counts from the mock data); in the app every count comes from `kubecortex-api` (rule C5).
- Not drawn: the exec-plugin sign-in flow itself, and a detail body for
  ServiceAccounts/RoleBindings beyond facts. The column picker is drawn on Pods (Memory, Node, Age, and since Wave 19 the
  columns hidden for width). The keyboard `L S Y Del` shortcuts work on Pods only.
- The Helm screen's detail pane always shows one of four fixed releases; a rollback or uninstall
  changes what the list shows for the rest of the page's life, and any Helm selector change
  resets that. Topology nodes are fixed fictional data; clicking one shows its edges.
  Lock deep link: `#lock=1&lockst=failed`.
- The mock bar and toast stay above the lock overlay so every lock state can be reached.
- Not drawn: a passphrase lock (the mock assumes the system sign-in; if the owner picks a passphrase,
  its set-up and wrong-passphrase states are drawn first), and MCP clients waiting while locked.
- The Agent access rows were taken from `kubecortex_api::capabilities()` at upstream rev e46211d0 on
  2026-11-29. upstream marks `k8s.helmRollback` as a write (gated by its own consent step), while
  rule A4 calls rollback destructive; the mock's confirmation follows A4.
- Wave 40 gaps: the Compare YAML is generated from the mock's rows (Deployment, Pod, Service, ConfigMap), not real manifests; the
  timeline's diffs are the History tab's; CVE ids, packages, prices and request figures are made up; Trigger now, Suspend and
  Set image change the CronJob rows' Suspended column or only toast, not other screens.
