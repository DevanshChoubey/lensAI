# Using KubeCortex AI

This guide covers what you need to use KubeCortex AI day to day: connecting your clusters, the main
screens, the keys, how confirmations work, what happens on a protected context, and the local
terminal and its limits. For building and contributing, see [CONTRIBUTING.md](../CONTRIBUTING.md).

The examples use made-up names: the contexts `orders-staging`, `payments-prod` and `kind-demo`, and
addresses in `10.0.0.0/8`.

## Start the app

KubeCortex AI reads your kubeconfig from the `KUBECONFIG` environment variable, or from `~/.kube/config`
when that is not set. To try it without any cluster, run it with `--demo`. Demo mode uses fictional
clusters.

Starting the app contacts no cluster. A context is connected when you open it.

## Connect kubeconfig contexts

1. Open **Connections**. Use the plus icon in the cluster rail, or the context card in the sidebar.
2. The screen lists the kubeconfig files it read and the contexts in them, each with its state.
3. Open a context. KubeCortex AI connects to that context's API server and reads the kinds you open.

Each context shows how fresh its data is:

- **live**: the watch is connected, so the data is current.
- **stale**: the watch dropped. The screen shows when it dropped.
- **snapshot**: one read, with the time it was taken.

A view whose watch has dropped does not keep showing as live. Press **F5** to read a snapshot again,
or to reconnect now.

When a read fails, the screen says why. "Forbidden by RBAC", "API group not served" and "connection
failed" are different messages. They are never shown as an empty list. A partial result names what
is missing.

Switch context with **C** (the context switcher), or with **Alt+1** to **Alt+9**. Switching context
cancels any confirmation that is still waiting.

## Main screens

The sidebar groups the screens. The main ones are:

| Group | Screens |
| :--- | :--- |
| Home | Across contexts: what needs attention, and live streams and forwards |
| Cluster | Overview, Nodes (cordon, drain, node shell), Namespaces, Events, Problems |
| Workloads | Pods, Deployments, StatefulSets, DaemonSets, Jobs, CronJobs |
| Network | Services, Ingresses, Network policies, Port forwards |
| Config | ConfigMaps, Secrets, Autoscalers, Secret sync |
| Scaling, Storage, Access, Delivery | Scaling and autoscaler views, volumes and storage classes, service accounts, Argo CD, Flux and Argo Rollouts |
| Helm | Releases, with values, diff, history and notes |
| Tools | Topology, Terminals, Toolbox and the app log |

The bar at the top holds the open tabs (grouped by the context they belong to), the namespace scope and
list filter, and the state of the data. The state is short: **Live**, **Stale since** a time, **Snapshot** at
a time, or an error. When the data is stale or the connection is down, the full sentence sits on a slim line
under the bar. Hover the state to read it in full.

Right-click a pod, another object, a namespace, a sidebar item, a tab or a cluster for its menu. **Ctrl+click**
(**Cmd+click** on macOS) or a middle click opens it in a new tab.

A context you have not looked at for 10 minutes is paused, and its tabs say so. Opening one reads it again.

**N** opens the namespaces. Tick one to ten of them, or choose **All namespaces**; a tick applies at once.
The bar names the first and counts the others ("+2"). **Enter** adds the first match while you type, and
**Backspace** in the empty field removes the last one. Right-click a namespace to add it to the scope or remove
it. Each context keeps its own namespaces.

With several namespaces in scope the lists show them together, and say so when they differ:

| State | What it means |
| --- | --- |
| **Partial** · 7+ pods | Your account cannot list one of them, or it could not be read. The note names it |
| **Connecting** · 7+ pods so far | One has not answered yet |
| **Part stale** · 12 pods | One stopped updating. Its rows say "as of" a time; the others are live |
| **No access** | The cluster refused all of them. This does not mean they are empty |

The list filter is on Pods, Deployments, Nodes, Namespaces, Rollouts and the other resource lists.
Press **/** to put the cursor in it. It matches the name, and the namespace when the list spans all
namespaces. While it has text it shows how many rows it lets through ("3 of 8") and a clear button.
Each context and screen keeps its own filter. When a filter hides every row, the list says so and
offers **Clear filter**; an empty list keeps its own message. On Pods, **Select all** ticks only the
rows the filter shows. The namespace picker has its own filter field.

Argo CD applications, Flux resources, Secrets and Helm releases have the same filter, and its
placeholder names what it matches. Argo CD matches the name, the project and the destination
namespace. Flux matches the name, the kind and the namespace. Secrets match the name, the type and
the namespace, and never key names or values; the line under the list says so. Helm matches the
release name, the chart and the namespace; a release whose chart could not be read matches on its
name and namespace only, and still counts in "N of M". On these four screens the namespace is
matched only when the list spans namespaces. An open side pane stays open when the filter hides its
row. In the field, **↓** or **Enter** moves to the rows shown and opens the first. A screen that
cannot list (forbidden, not installed, or empty) has no filter.

The Scaling, KEDA, Karpenter, Secret sync and VPA screens have the filter too. Scaling matches the
workload's name, kind and namespace and the scalers on its row (a scaler whose kind cannot be read
is not on the row, so it is not matched). KEDA matches a ScaledObject's name, namespace, target and
trigger types, and a trigger authentication's name, namespace (or "cluster-scoped"), kind and the
Secrets it reads, never key names or parameters. Karpenter matches NodePool names, a pending pod's
name and namespace, and a NodeClaim's name, NodePool and node; the limit notices stay. Secret sync
matches an ExternalSecret's name, store and target Secret, and a store's name, kind and provider,
never key names; its namespace only when the list spans namespaces. VPA matches the name, namespace
and target, not the update mode. Scaling, KEDA, Karpenter and VPA always read every namespace, so
they always match the namespace. On a screen with more than one table, each table filters on its
own and says "No ... match" in one line when it lets nothing through; "N of M" counts every table.

On Argo CD applications, tick rows to sync several at once. A ticked row the filter hides stays
ticked, and the toolbar counts it ("3 selected, 1 hidden by the filter"). **Sync N applications**
covers every ticked application, shown or hidden. Its confirmation lists each one with its own dry
run, and each sync is a separate request, so one refusal does not stop the others. If some went
through and others did not, the confirmation stays open and says how each one ended. **Clear** drops
the ticks. A protected context has no bulk sync: no tick boxes and no toolbar, since each sync there
needs its own name typed. Sync each application from its side pane.

The side pane shows the selected object. It opens at about half the window; drag its left edge to
resize it. A single click on a row opens it in the pane. A double click, or **Enter**, expands it to the full page. **Esc** closes one thing at a time: first an
overlay, then the expanded page, then the pane.

Under its facts the pane has everything the object holds, in sections: labels, requests, containers,
volumes, pods, conditions and more. Click a heading to fold or unfold it; it stays that way on the
next object until you quit. A click on a pod's name opens the pod, and any other linked object opens in
a tab of its own. Plain environment values are shown as written. A value that comes from a Secret is
not: the pane names the Secret and the key. The sections are read again every 30 seconds while the pane is open.

A Secret or ConfigMap has **Used by**: the workloads and pods of its namespace that use it. If some kinds could
not be read, it says "at least". On Custom resources, a click on an instance shows its labels, conditions and
the rest; **Close instance** goes back to the table. A Helm release has the same in its **Details** tab.

Secrets open with their keys and sizes, and no values. **Reveal** shows one key for 60 seconds, after
a confirmation. The value is hidden again when the time is up, or when you switch context.

### Logs of a workload

**Logs** on a Deployment, StatefulSet, DaemonSet or Job shows every pod and container together. Pick pods or a
container at the top. A note names what could not be read, and which pods are left out when there are too many.

A line that is JSON is shown as its message and fields. Click it to see every field. **J** shows lines as they
came.

### CPU, memory and column widths on Pods

The CPU and Memory columns are the metrics server's latest figures. A dash means there is no figure for that pod,
never zero. When the metrics server does not answer, a line under the list says why.

Drag the right edge of a column's header to resize it, and double-click the edge to reset it. The widths are
remembered.

### Copy files to and from a pod

Open a pod's **More** menu and choose **Copy files**. Copying uses `tar` inside the container; a container without
it says so, and you can pick another.

- From the pod: a file you already have is never replaced without asking. Links and unsafe paths are skipped and
  listed.
- To the pod: this changes the container, so KubeCortex AI asks you to confirm.

### Debug containers

**Debug container** in the same menu adds a container with a shell to the running pod, for images that have no
shell. The pod is not restarted. The container stays in the pod's list until the pod is deleted.

## Keys

Press **?** in the app to see the full list for your build. The main keys are:

| Keys | Action |
| :--- | :--- |
| **Ctrl+K** | Go to: screens, pods, deployments and contexts. Type `>` for commands |
| **?** | Keyboard map |
| **Ctrl+J** | Show or hide the terminal dock |
| **Ctrl+,** | Settings |
| **Ctrl+Shift+L** | Switch theme |
| **Ctrl+L** | Lock the app |
| **Alt+1** to **Alt+9** | Switch context |
| **C** | Context switcher |
| **P**, **D**, **E**, **X** | Pods, Deployments, Events, Problems |
| **H**, **T**, **F** | Helm, Topology, Port forwards |
| **F5** | Refresh a snapshot, or reconnect now |
| **↑** **↓**, **Enter** | Move through rows; open or expand. On Namespaces, **Enter** scopes to the selected namespace |
| **/** | Filter the list. In the filter, **Esc** clears it, and a second **Esc** leaves it. On Argo CD, Flux, Secrets, Helm and the scaling and Secret sync screens, **↓** or **Enter** moves to the rows |
| **L**, **S**, **Y**, **Del** | On a selected pod: logs, shell, YAML, delete |
| **Esc** | Close one thing per press |
| **Ctrl+=**, **Ctrl+-**, **Ctrl+0** | Topology: zoom in, zoom out, fit (drag the background to pan) |

In the YAML editor, **Ctrl+Enter** runs a dry run.

## Changes and confirmations

KubeCortex AI does not change a cluster without your confirmation.

- Every action that changes a cluster is either a read, a write or destructive. Destructive actions
  are delete, drain, scale to zero, rollback, uninstall, node shell and secret reveal.
- A confirmation names the context, namespace, kind, name and effect of the action. Where the API
  offers a server-side dry run, the confirmation uses it first.
- On a protected context, a destructive action also needs you to type the context name.
- Deleting a namespace always needs its name typed.
- A confirmed action is bound to the context, namespace and resource version you confirmed. If the
  object changed after you saw it, KubeCortex AI reports the change and does not retry silently.
- Edit YAML replaces the object only if it is still the version you read.
- Helm rollback and uninstall are bound to the revision shown. If the release moved, nothing runs.

The same confirmation applies to MCP clients. An MCP client never applies a change on its own.

### Field manager name

Every write KubeCortex AI makes is recorded in the object's `metadata.managedFields` under the field
manager `kubecortex`. Versions before this one used `lensai`. If you filter or audit `managedFields`
by manager name, match both: objects the app wrote earlier keep `lensai` entries until the next apply
takes those fields over.

When a manifest apply meets fields whose only other manager is `lensai`, the preview says "Fields last
set by an older version of KubeCortex AI; applying takes them over", and the apply then takes them over.
A conflict with any other manager (kubectl, Helm, a controller) is reported and not forced.

## Pod metrics

A pod's detail has a **Metrics** tab, between Overview and YAML.

- **Now** is CPU and memory from metrics-server, with the time it was sampled. If the cluster has no
  metrics server, the tab says "now" is unknown.
- **History** is CPU, memory and restarts from a Prometheus in the cluster. The ranges are 15 m, 1 h,
  6 h, 24 h and 7 d. The step grows with the range: 15 s up to 1 h, then 90 s, 6 m and 1 h. Each
  chart names its source, the sample time, the step and the number of points.
- History and "now" come from different sources and are never mixed in one figure.
- The charts draw one line per container. The header shows the pod total of the latest samples.
  Restarts are drawn as steps.
- A run with no samples is hatched and tagged, and the chart says why. A run before the pod started
  says "no data before" with the time. Missing samples are never joined, filled in or drawn as zero.
- Hover a chart to read the time and each container's value. A container with no sample at that
  time says "no sample".
- A chart draws at most 8 series: the 8 with the highest peak in the range. The others are named,
  and the header leaves out the pod total, because a total of only the drawn series would be wrong.
- A query that Prometheus cannot answer is shown as Unsupported, with the reason. For example, if
  kube-state-metrics is not scraped, Restarts says so and shows the count from the pod's status
  instead. It never shows zero.

### Choosing the source

Nothing is looked for when you open a context. The first time you open a Metrics tab on a context,
KubeCortex AI lists the Services you can read and looks for Prometheus, Thanos Query, VictoriaMetrics or
Mimir Query.

- If it finds one, it asks whether to use it. If it finds several, you pick one in Settings. It
  never chooses for you.
- History is read through the API server's service proxy. If the API server cannot reach the
  Prometheus pod, or your account may not use `services/proxy`, the tab and Settings say which it
  is. If the proxy gives no answer within KubeCortex AI's 10 s limit for one query, before the API server
  says why (common when the control plane cannot reach the pod, as with Calico on EKS, but a slow
  Prometheus looks the same), they say "No answer" and name both causes. If your account may use
  `pods/portforward`, they offer **Use port-forward instead**. That is one click, and the context remembers the choice. If the forwarded pod restarts, KubeCortex AI moves to
  another ready pod behind the same Service on its own and says so.

**Settings > Context** holds the settings for one context. Pick the context at the top. Under
**Metrics source**, choose Auto, a found Service, or Off. External URL is a later step and is
shown disabled. The card under it shows what KubeCortex AI found or why it could not use the source, when
it last checked, and the Role rule to give an admin when the proxy is not allowed. **Check now**
looks again.

## Loading and Reduce motion

A screen that has not had its first answer shows grey bars where the text will be, under the
list's real column headers. The bars are never a count, a name or a status: nothing is shown as
read until it is read. A line says what is being read and from where ("Reading pods from lab... 4
s"); it appears after 2 seconds and turns amber after 15 seconds with "No answer from the API
server yet". A request that fails shows the usual failure card, not a skeleton.

A view that already has data keeps it while it is read again (F5 or Reconnect): the rows stay and
the header says "Reading again, 12 pods as read at 14:02:10" until the new answer arrives. In a
pod's pane, the buttons are drawn disabled with "Available once the pod has been read" until the
pod is read; a refresh keeps the pod on screen marked "Reading again".

The Metrics tabs of a pod, a node, a workload and a volume claim do the same for their history
charts. Until Prometheus answers, each chart keeps its title, its unit and its axis frame with the
times, and a faint shimmer fills the plot: no line and no values, because an empty chart is not
zero. A line above the charts says "Reading history from Prometheus... 4 s" with the same 2 and
15 second rules, counted from when the query was sent. Choosing another range is a new question,
so the charts become skeletons again; Read again on a cached result of the same range keeps the
charts that were drawn, with one line under the History header: "Reading again - history as read
at 14:04:10 - 4 s" (amber from 15 s, with "No answer from the API server yet"). If that read
stops before Prometheus answers, the charts stay under a notice "History was not read again" with
a Read again button; they are as read at the time shown, not now.

One soft crest sweeps across every loading bar at once. Settings > Appearance > Reduce motion
has three choices: Follow system, Reduce and Full motion. Reduce stops the sweep (the bars pulse
slowly instead, at about 10 frames a second) and also stops the live dot. Follow system follows
the operating system only where the platform tells the app; today egui and winit report no such
setting on Linux, Windows or macOS, so Follow system behaves as Full motion and the setting says
so. Pick Reduce to turn motion down. The choice is saved with the other Appearance settings
(`appearance.reduce_motion` in `settings.toml`).

## Protected contexts

A context marked as protected (the Settings row "Protected contexts") changes only through a pull
request. This is rule A11 in [docs/engineering-rules.md](engineering-rules.md).

- Most writes are never applied directly to a protected context. The exceptions are actions that
  ask a GitOps controller to do what Git already says: Argo CD sync, Flux reconcile, and Argo
  Rollouts promote and abort. You can run those from the UI after the usual confirmation. Through
  MCP they become pull request drafts, and nothing is applied.
- Any other write ends in a pull request draft against the Git source that owns the object (an Argo CD or
  Flux source, or a repository you linked to the context). If no source is known, the action is
  shown as unsupported, with the reason.
- These actions are not offered on a protected context: scale, restart, delete, cordon, drain, evict,
  copying files to or from a pod, debug containers, pod and node shell, a local terminal, and the AI CLI
  handoff. Reads, such as logs and port forwarding, still work.
- There is no override in the app.
- To turn the mark off, type the context name. The change is recorded in the audit log (`audit.jsonl`, next to `settings.toml`). The Audit pane in Settings does not show it yet.

## The assistant (removed)

Older versions had an in-app assistant (Ctrl+I) that asked an AI model about your cluster. It is
gone. To use an AI tool with KubeCortex AI, use the MCP server or the AI CLI handoff (Settings >
MCP server and CLI tools); both read through the same masked reads and only propose changes.

Older versions stored an AI API key in your operating system keychain, under the service name
`kubecortex` (before the renames, `lensai` or `lens-oss`), account `assistant-api-key`. KubeCortex AI
no longer reads it and does not delete it. Remove it with your keychain tool if you like. Your
`settings.toml` may still hold `[assistant]` and `[twin]` tables from older versions; they are
ignored and kept when the file is saved.

## Extensions

The engine has code for extension packages, but KubeCortex AI has no extension screen and no
extension API for you to use. An extension API and a marketplace are not planned (see
[docs/plans/decisions.md](plans/decisions.md), P10).

## The local terminal

Open the terminal dock with **Ctrl+J**, then open a local terminal from **Tools > Terminals**. A
local terminal is a shell on your own computer, bound to the context it was opened for. The tab
label names that context.

KubeCortex AI helps keep the terminal on its context:

- The session has one kubeconfig, holding only that context with its cluster and user. Its
  credentials are copied into it from your kubeconfig files. `kubectl config get-contexts` lists
  only that context.
- The session's files are in a private directory, readable only by you. It is removed when the
  shell exits or the tab is closed. KubeCortex AI waits for the shell to exit before it removes the
  directory.
- `kubectl` and `helm` are guarded. On Linux and macOS the guards are small scripts placed first on
  `PATH`. They refuse `--context`, `--kubeconfig`, `--cluster`, `--server`, `-s`, `--kube-context`
  and `--kube-apiserver`, and `kubectl config use-context`, `use`, `set-cluster`, `set-credentials`
  and `set`. Anything else runs the real tool.
- On Windows the shell is PowerShell (`pwsh` when it is on `PATH`, otherwise `powershell.exe`), and
  the same refusals are functions in its start script. A shell other than PowerShell, such as
  `cmd.exe`, is refused rather than started without the guards.
- For bash and zsh, KubeCortex AI's startup files run after your own rc files, so the guards stay first on
  `PATH`. They also remove any `kubectl` or `helm` function or alias your rc files defined, since the
  shell finds those before `PATH`.
- Fish gets the guards on `PATH` at start and nothing else from KubeCortex AI. Fish's own config can put
  another directory ahead of the guards, and KubeCortex AI does not remove a `kubectl` or `helm` function
  that your fish config defines.
- The local terminal is refused on a protected context (a production context, rule A11), and no
  shell starts.
- A read-only terminal is not offered in the app.

### Limits

The terminal is not a sandbox. It is your own shell, with your own rights, and the guards are a
convenience, not a security boundary. These are outside what KubeCortex AI does:

- A tool other than `kubectl` or `helm` that is given another kubeconfig by its own flag, or a
  script that calls the real `kubectl` or `helm` by its full path.
- A user who removes the guards from `PATH` on purpose, or changes the shell's own config to do so.
- Fish, which has no init from KubeCortex AI outside the guards on `PATH`. Its behaviour is not checked in
  the test suite.
- Windows PowerShell. Its behaviour is checked only on the Windows CI runner.

## Where to go next

- [README.md](../README.md): what KubeCortex AI does, how to build it, and its safety model.
- [docs/engineering-rules.md](engineering-rules.md): the full rules, with their numbers.
- [CONTRIBUTING.md](../CONTRIBUTING.md): building, the gates, and reporting problems without sharing
  cluster data.
- [SECURITY.md](../SECURITY.md): how to report a vulnerability.
