# Changelog

All notable changes to KubeCortex AI (lensAI before 2026-12-06) are recorded here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Entries are grouped by area, not by the internal
wave plans in `docs/plans/`.

## [Unreleased]

- **lensAI is now KubeCortex AI.** The app, window titles, About, Settings, installers and docs say
  KubeCortex AI. The technical name is `kubecortex`: the program is `kubecortex`, the MCP bridge is
  `kubecortex-mcp-bridge`, the crates are `kubecortex-*`, the app id and desktop file are `kubecortex`, the
  MCP socket is `<runtime dir>/kubecortex/mcp.sock`, and environment variables are `KUBECORTEX_*`.
- **Nothing is lost on the first launch after the update.** When `<config>/kubecortex`,
  `<config>/app.kubecortex.desktop`, `<cache>/kubecortex` or `~/.kubecortex` does not exist and the
  lensAI one (`lensai`, `app.lensai.desktop`, `~/.lensai`) does, everything in it is copied across: `settings.toml` with its
  protected contexts and AI CLI tools, `settings.json`, pasted kubeconfigs, assistant skills, the Argo CD
  cache, the kubectl, helm and krew the toolbox installed, and anything else there. The old
  directory is left in place. A copy that fails reads the old settings in place, so no production flag
  is dropped. The assistant's API key is read from the old `lensai` keychain item and copied to the new
  one. `LENSAI_*` environment variables are still read when the `KUBECORTEX_*` one is unset, terminal
  tabs export both `KUBECORTEX_CONTEXT` and `LENSAI_CONTEXT`, contexts added through the OIDC form
  under lensAI keep their managed sign-in, and node-shell pods left by lensAI are still found.
- **MCP client configs need one change.** A config that starts `lensai-mcp-bridge` with
  `--socket <runtime dir>/lensai/mcp.sock` stops working. Copy the client config again from Settings >
  AI tools > MCP server, or change `lensai-mcp-bridge` to `kubecortex-mcp-bridge` and `/lensai/mcp.sock`
  to `/kubecortex/mcp.sock`.
- **Kept under the old name on purpose:** the extension manifest field `lensaiApiVersion`, the
  `.lensai-extension` package format, the `org.lensai.*` extension IDs and the signed catalog, the
  `lensai.*` keys in `settings.json`, and the field manager `lensai` on objects the app applies, so
  existing extensions, signatures, settings and server-side-apply ownership keep working.

- **MCP server settings:** Settings > AI tools > MCP server starts and stops the server (off until you start it,
  on a local socket only), lists the clients with each token shown once and then masked, rotates a token, picks
  which contexts clients see, lists the tools offered and the activity log, and copies a client config.
- **Add an MCP client and revoke its token:** **Add a client** under Access tokens asks for a name (letters,
  digits, dots, dashes and underscores, up to 40; a name already in use is refused) and shows the new token once,
  with the client config filled in, so any MCP client on this machine can get its own token. **Revoke** asks first,
  then the token stops working at once and is deleted; a connected client is disconnected and told "token
  revoked", and its waiting proposal is cancelled and its confirmation closed, so nothing runs. Both are recorded
  in MCP Activity, never with the token.
- **"An AI client is connected":** while a client is connected the status bar says so with the number of waiting
  proposals, and a strip across the top names the client with **Stop server**. Stopping closes an open proposal's
  confirmation and says what was cancelled.
- **MCP proposals in the normal confirmation:** a client's delete, scale, restart, cordon, uncordon or drain
  proposal opens the same confirmation as your own click, marked "Proposed by <client> through MCP", with
  lensAI's own dry run and the client's words. **Later** keeps it waiting and **Decline** tells the client.
- **Ask in your AI CLI:** from a pod, a deployment, a Problems row or Go to, start your own command-line AI tool
  in a terminal tab with a kubeconfig holding only that context (mode 0600, deleted when the tab closes), an
  editable starter prompt and, if you want, a token for the MCP server for that tab. **Run again** reuses the
  same kubeconfig. A tool that is not on PATH gets a tab that says so; nothing is written. Not offered on a
  production context.
- **CLI tools settings:** Settings > AI tools > CLI tools keeps your tool commands in `settings.toml` and
  **Detect installed** checks PATH only. lensAI never downloads, installs or runs a tool to check it.
- **Logs: "Stream ended" never shows before the stream's last lines.** A line and the end arriving together
  could make one frame say the stream had ended without that line, which came a frame later. The view now
  takes the lines and the stream's state in one read.

## 0.1.5 — 2026-12-05

- **A skeleton while an object's details are read:** the pane shows its sections as shimmering rows
  until they arrive, instead of the sentence "Reading labels, settings and the rest." After 2 s a line says
  how long the read has taken.
- **Everything an object has, in every pane:** labels, annotations, requests and limits, containers with their
  environment, mounts and probes, volumes, scheduling, conditions, endpoints and the pods behind the object. A
  section you open or close stays that way on the next object until the app quits. Values from Secrets are never
  shown, only where they come from. When some pods cannot be read, the totals say so. Custom resource
  instances, Argo CD, Flux, Rollouts, KEDA, VPA, Karpenter and External Secrets objects show their labels,
  annotations, conditions and owner too, and a Helm release has a **Details** tab.
- **Who uses a Secret or ConfigMap:** its pane names the workloads and pods that read it.
- **Side pane at half the window:** clicking a row opens its pane at about half the window in every list (it
  was a fixed 380 points). A width you drag is kept. The list beside it keeps its names and status, and
  says how many columns are hidden.
- **Long names are cut in the middle** in lists, so names that differ only at the end read apart. The whole
  name shows on hover.
- **Fixed: a table's rows no longer change height** with the kind of cell in the last column shown.

- **Fixed: no port-forward offer when the proxy gives no answer.** When the API server proxy to
  Prometheus does not answer within lensAI's 10 s limit (the API server's own "i/o timeout" can take 30 s),
  the metrics source card and the pod Metrics tab now say "No answer" and offer **Use port-forward
  instead** when your account may use `pods/portforward`, instead of a bare "Unreachable".

- **Fixed: node charts said node-exporter was missing when it was not.** The check dropped its answer about
  node-exporter on every cluster. Node CPU, memory and filesystem charts now also work where the series carry no
  `node` label, as kube-prometheus-stack scrapes them: lensAI places them by the exporter's pod.
- **Light is the default theme.** A theme you chose is kept.
- **New app icon:** a ship's helm seen through a lens, on blue.

### Actions, workload logs, copying files and debug containers

- **Actions on every kind:** Delete on the kinds in the resource lists, except Nodes, Events and custom resource
  definitions, and on custom objects from their right-click menu. Scale and Restart on StatefulSets, and Restart
  on DaemonSets. Each runs a server-side dry run and asks first. Deleting a namespace always needs its name typed.
- **Workload logs:** the logs of every pod and container of a workload in one view, with pod and container
  filters. What could not be read is named. JSON lines read as a message and its fields; **J** shows them as
  they came.
- **Pods list:** CPU and Memory columns from the metrics server. A column is resized by the edge of its header,
  and the width is remembered.
- **Copy files:** to and from a pod, over exec. A local file is never replaced without asking, and a container
  with no `tar` says so.
- **Debug containers:** add a container with a shell to a running pod, after a confirmation.
- Delete, Scale, Restart, Copy files and Debug container are not offered on a production context, and the
  assistant gets no new way to change a cluster.

### Several namespaces at once

- **Several namespaces at once:** tick one to ten namespaces and every list shows them together, with the counts
  summed. The bar names the first and counts the others; right-click a namespace to add or remove it.
- **Honest about the parts:** when one namespace is refused, has dropped or has not answered, the list names it,
  marks its rows or gives a lower bound ("7+ pods"). It is never shown as empty.
- **One checkbox:** every checkbox is now the same square one, and the box that selects every pod shows a dash when only
  some are ticked.

### Tabs, top bar and window frame

- **Tabs from several clusters:** tabs stay with the context they were opened on and sit in one strip, grouped
  by context. Choosing a tab, a group label or a cluster in the rail shows that context and closes nothing.
- **Paused contexts:** a context out of view keeps watching for 10 minutes, then pauses. It says "paused" and
  never shows as live; opening one of its tabs reads it again. Closing its last tab ends its watches.
- **One top bar:** the tabs, the namespace field, the freshness pill, search, terminal and Assistant share one
  bar. The page title row and the context chip beside the namespace field are gone.
- **Window frame:** on Linux and Windows the app draws its own window buttons (left or right, in Settings), and
  the bar moves the window. macOS keeps the system's buttons.
- **Right-click menus:** on pods and other objects, namespaces, sidebar items, tabs and clusters. "Open in new
  tab" gives an object a tab of its own; Ctrl+click (Cmd+click) and middle click do the same.
- **Look:** a rounded content sheet, rounder controls, and the hand pointer over what can be clicked.

### Layout and controls review

- **Logs:** a toolbar, and neutral container chips with a coloured dot.
- **Topology:** opens at Fit with a legend and fixed-size text, and a shorter not-ready sentence.
- **Settings:** "This context" with the app's own dropdown, Metrics source help per segment, and External URL
  tagged "later". A "Compact rows (28 px)" setting, off by default.
- **Overview:** short tiles, with Needs attention beside Capacity.
- **Dock:** context chips on the tabs, a notice when the terminal is on another context, names shortened from
  the middle, and a 24 px close button.
- **Assistant:** a conversations menu and a one-line contract.
- **Pod pane:** a More menu with Evict and Delete set apart, a back link, and Copy as kubectl. "Ask in your AI
  CLI" stays hidden until the handoff exists. A protected context has no More, Evict or Delete, and a note says
  why.
- **Metrics:** Now on one row, and the shared source line shown once.
- **Charts:** a categorical palette with no red or pink, dashed series, and 11 px ticks.
- **Namespace control:** one control in the list header. The engine's scope is one namespace or all of them, so
  the list picks one at a time.
- **Pods:** column priority, a neutral selection, stale rows, no bulk delete on protected contexts, error card
  actions, a scope-aware empty state, a delete-pending row, and the pod count in "Back to Pods (N)".
- **Sidebar:** a neutral total and a red count of what is bad (Nodes not ready, Pods not ready with the failing
  and pending split, Events warnings), shown only for a complete, live list. It folds to icons (Ctrl+B), and
  Home and Settings have no sidebar.
- **Protected contexts:** a strip across the top of the content says the context is protected. It is neutral
  (sheet fill, a lock, a bar in the context's colour), not the accent tint.
- **Status bar:** freshness only when the screen's header does not say it.
- **Hint bar:** lists only the keys that act now, including N Namespaces on the Pods list.
- **Tabs:** the close buttons have a 24 px hit area.
- **Colours:** in the dark theme the failing colour moves off pink to `#EF8A6B`, so it no longer reads as the
  accent.

## 0.1.4 — 2026-12-01

- **Prometheus history on pods.** The pod detail has a Metrics tab. "Now" comes from metrics-server, and the
  CPU, memory and restart history comes from the cluster's own Prometheus, reached through the API server
  proxy and found the first time a metrics screen opens. Charts show up to 8 series by peak and name the
  hidden ones. Gaps are drawn as gaps. Ranges are 15 m, 1 h, 6 h, 24 h and 7 d, at most 250 points.
- **Metrics source per context.** Settings → Context → Metrics source has Auto, a chosen Service, or Off,
  with one card per outcome: forbidden, can't reach the pod, auth proxy refused, wrong port, no endpoints,
  exporters missing, none found. When the control plane can't reach the pod, **Use port-forward instead**
  switches to a port-forward in one click. The choice is remembered per context, and the forward follows a
  new ready pod behind the same Service.
- **Named queries only.** The assistant and MCP can't send their own PromQL. The unused free-query
  capability is removed.
- **List filter on more screens.** Argo CD, Flux, Secrets, Helm, Scaling, KEDA, VPA, Karpenter and Secret
  sync have the shared filter. It matches only fields shown on the row. Karpenter gains a NodeClaims table,
  and Secret sync a Stores table.
- **Argo CD bulk sync.** Several applications can be synced at once, each with its own dry run bound to
  the resourceVersion shown. On a protected context bulk sync is not offered: sync each application on its
  own.
- **Keys on Namespaces.** ↓/↑ move the selection and Enter scopes to the selected namespace. Fixed: on
  Rollouts, a key pressed while the filter hid every row opened a row later. Fixed: Namespaces took list
  keys with no context open.
- **Code signing and privacy policies.** `CODE_SIGNING.md` and `PRIVACY.md` describe how releases are built
  and signed, and what lensAI sends over the network. Windows builds are not code-signed yet.
- **Smaller Linux downloads.** The Linux binaries in the `.deb` and `.tar.gz` (x86_64 and aarch64) are
  stripped of debug info. Panic backtraces still name functions; they no longer show file and line.

## 0.1.3 — 2026-11-30

- **List header.** List screens have one header row: a linked crumb where the group has a home
  screen, the title, the context and namespace chips, a filter field and the freshness state with
  the row count. A stale or disconnected list keeps its full sentence on a slim line below. Pods
  gains 58 px of table.
- **List filter.** Pods, Deployments, Nodes, Namespaces, Rollouts and the kind lists have a visible
  filter: it matches the name, and the namespace when the list spans several, and shows "N of M".
  `/` focuses it; Esc clears it, a second Esc leaves it. The text is kept per context and screen,
  and a filter that hides every row says so. Select all on Pods ticks only the rows shown. The
  namespace picker has its own filter.
- **Build attestations.** Each release file gets a GitHub-signed build provenance attestation;
  `gh attestation verify <file> --repo DevanshChoubey/lensAI` checks one.

## 0.1.2 — 2026-11-30

- **Installers.** Releases also carry a Windows setup `.exe` (Inno Setup, per-user), a `.dmg` with
  an ad hoc signed `lensAI.app` for Intel and Apple silicon, and a `.deb` for amd64 and arm64 with a
  desktop entry and icons. A release dry run now builds the branch it is started on.

## 0.1.1 — 2026-11-30

The first release with binaries built from this code for Windows, macOS (Intel and Apple Silicon) and
Linux (x86_64 and aarch64). They are not signed.

- **Local terminal guards.** The app's local terminal now runs through the cluster guards: one
  kubeconfig holding only its context, in a private directory removed when the shell ends, and
  `kubectl` and `helm` refusing the flags and `config` commands that would aim them at another
  cluster. A `kubectl` or `helm` function or alias from the rc files is removed. The terminal is
  refused on a protected context.
- **Windows terminal.** On Windows the local terminal is PowerShell with the same guards as
  functions in its start script; `cmd.exe` is refused rather than started unguarded. Arguments after
  `--` reach the tool unchecked, as on Linux and macOS.
- **Tabs.** Recently closed tabs and the empty tab bar's key hints.
- **Release workflow.** Tag pushes build and publish the five archives with `SHA256SUMS`.
- **Bumps.** jiff 1.0 (k8s-openapi still uses jiff 0.2 for its own types).
- **Docs.** `docs/USAGE.md`, a usage guide.

## 0.1.0 — 2026-11-30

First tagged release (`v0.1.0`). In short:

- The Kubernetes backend crates are in this repository, under MIT, and are developed here from rev `e46211d`.
- Time handling moved from chrono to jiff.
- CI runs on Linux (x86_64 and aarch64), Windows and macOS, and CI runs faster.
- Open source documents: contributing, security, support, governance, licensing and a usage guide.
- The srelens crate was removed.
- Production contexts are gated (rule A11), and the terminal guard bypass is fixed.
- Bumps: dirs 6 to 7 and similar 2 to 3.

The detail for this release follows.

### Added

- **Shell and objects.** Kubeconfig contexts opened on demand; Namespaces, Pods (detail, YAML, events,
  logs), Deployments, Nodes (cordon, drain), Events, Problems, Overview and a command palette. An
  object side pane opens on a single click and expands on a double click; it resizes up to 80%.
- **Other kinds.** Other workload and config kinds, custom resources, Secrets with a confirmed,
  60-second reveal, and Edit YAML that replaces an object bound to the resource version it was read at.
- **Desktop access.** Pod exec with an ordered list of shells and a typed no-shell state, a node
  shell, port forwards, a local terminal tab and a pod delete.
- **Helm.** Release history, diff, rollback and uninstall, read from Helm's storage and bound to the
  revision shown.
- **Topology.** A topology view with zoom and pan.
- **Assistant.** An assistant panel and settings, a provider transport, API keys in the OS keychain,
  and proposals that go through the same confirmation as a human's. The model is called only on a
  user action.
- **MCP and AI CLI handoff.** The MCP server and the AI CLI handoff, as engine code. They read and
  propose only.
- **Delivery and scaling engines.** Argo CD, Flux and Argo Rollouts; HPA, VPA, KEDA and Karpenter;
  External Secrets; Gateway API and admission. Engine only, with no screens yet.
- **SRE twin engine.** Types, a store and fixtures. There are no detectors for real clusters yet.
- **Demo mode.** `--demo` runs on fictional clusters, with no kubeconfig needed.
- **Live-cluster suite.** An end-to-end suite against a throwaway kind cluster (`e2e/`), run by a
  manual CI workflow.
- **Application icon.** The final icon, its window icon and its Linux desktop entry.
- **Community files.** Code of conduct, contributing guide, security policy, issue and pull request
  templates, and the licence and notice files.
- **Continuous integration.** The test matrix covers Linux (x86_64 and aarch64), Windows and macOS.
  The lint, cargo-deny, headless-crate and DCO checks run on every pull request.

### Changed

- Production contexts change only through a pull request (rule A11). A single gate in `lensai-api`
  covers the UI, the assistant and MCP; a write ends in a pull request draft or `Unsupported`.
- Turning off the production flag needs the context name typed, and is recorded in the audit log.
- The project is renamed from lens-oss to lensAI.
- Context names are shortened with a middle ellipsis, and show their display names in the status bar.
- Panels are resizable, and the tab bar and tab keys follow the UX recheck.
- Geist Medium is used for row names.

### Fixed

- Confirmations stay inside the window, and dialogs fit it.
- "Delete selected" is off on production contexts.
- The assistant reports a refused read as a partial read, and a stopped turn makes no further model call.
- Assistant proposal titles are written by the engine, and endpoint credentials are refused.
- Helm pending state, log restart notices and port-forward stop order are corrected.
- Tests and the `lensai-api` MCP session build on Windows and macOS.

### Security

- Secret values are hidden until a confirmed reveal, and hidden again after 60 seconds or on a
  context switch.
- Destructive actions name the context, namespace, kind, name and effect, and bind to the resource
  version confirmed.
- Tokens, keys and `Secret` values are kept out of logs and out of the assistant.
