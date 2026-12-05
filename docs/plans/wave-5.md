# Wave 5: Edit YAML, terminals, port forwards

KubeCortex AI (formerly lens-oss). Names below are the current ones.

Done when:

- **Edit YAML:** `Y` on a selected object, or Edit in a detail panel, opens Edit YAML. It has
  Edit and Diff views, a server dry run, What changes, and Checks (schema, up to date, owner).
  Apply goes through the confirmation gate, and a conflict shows both versions and never
  overwrites.
- **Terminal dock:** `Ctrl+J` opens and closes the dock. It holds local kubectl, pod exec and
  node shell tabs, each bound to its context and coloured with it. Tabs survive moving between
  screens. An ended session says why and when.
- **Node shell:** it is a destructive action (A4), and its debug pod is deleted when the tab
  closes.
- **Port forwards:** they listen on 127.0.0.1 only, show Active and Reconnecting, can be
  stopped, and stop when the app quits.

Everything is in the mock (`design/mock/NOTES.md`: Edit YAML, Terminals, Port forwards). The
failure states (not valid YAML, dry run rejected, conflict, session ended, leftover node-shell pod) were added before this
plan.

Dependencies: `similar` (diff), `portable-pty` (local terminal), `serde_yaml` and kube's `ws`
feature (exec and port-forward) are already in `Cargo.lock` through upstream, so using them adds
no download. The terminal's escape-sequence parser is `vte` 0.14, taken from the local cargo
cache (MIT or Apache-2.0, checked by `cargo deny`). It is the one new direct dependency of the
wave, and the owner is asked to confirm it in the progress log. If the owner declines, the
parser is written by hand in `kubecortex-core` against the same interface.

## Step 0: interfaces (kubecortex-core, kubecortex-api, and the kubecortex-app wiring)

### Edit YAML (its own gated flow, like the reveal: `Action` is `Copy` and cannot carry a document)

- **Semantics: replace, not server-side apply.** The user edits the whole object, so Apply sends
  the edited object as a replace (PUT) with its `metadata.resourceVersion` set to the version the
  editor opened, plus `fieldManager=lensai` and `fieldValidation=Strict`. A moved object fails
  with 409 and is shown as a conflict; nothing is ever forced (A5). Server-side apply was rejected
  because it merges by field ownership: a field the user deleted in the editor would survive, and
  `force` would be needed to take fields owned by others. Neither matches "what you see is what
  is applied".
- `Api::prepare_apply(target: ObjectRef, edited: String) -> Ticket<Result<ApplyPlan,
  QueryError>>`:
  1. Refuses `ResourceKind::Secret` with `QueryError::Unsupported` (D7: the edit text would hold
     values). Secrets keep the guarded reveal only.
  2. Reads the live object with managedFields removed (A9, the same text the YAML tab shows) and
     its resource version.
  3. Parses `edited`. A parse error is `ApplyCheck::Invalid { line, message }` and nothing is
     sent. `apiVersion`, `kind`, name and namespace must equal the target's; a changed identity is
     `Invalid` too, and is never applied elsewhere. `Invalid` covers only these two cases.
  4. Runs the replace as a server dry run (`dryRun=All`), which returns the object the server
     would store. Type errors, unknown fields under strict validation and admission webhooks all
     arrive here as `DryRun::Rejected`, with the server's message verbatim (it names the field
     path). Strict validation is the schema check ("from this cluster's OpenAPI"); there is no
     client-side schema engine.
  5. Computes `diff` and `changes` from the live object against the dry-run result, not against
     the edited text, so defaults and webhook mutations show as changes. `metadata.resourceVersion`,
     `generation`, `managedFields` and `status` are left out of `changes`.
- `ApplyPlan` holds (its `Debug` prints the target and counts only, never the document):
  - `target`, `resource_version`, `epoch`, `needs_typed_name`;
  - `diff: Vec<DiffLine { kind: Same | Added | Removed, text, old_line: Option<u32>,
    new_line: Option<u32> }>` (a line diff, `similar`);
  - `changes: Vec<FieldChange { path, before: Option<String>, after: Option<String> }>`, from the
    parsed values: paths like `spec.template.spec.containers[gateway].image`, where a list item
    with a `name` uses its name;
  - `checks: Vec<ApplyCheck>`: `SchemaValid`, `Invalid { line, message }`,
    `UpToDate { resource_version }`, `OutOfDate { opened, now }`,
    `OwnedBy { kind: Helm | Controller, name }`, read from `ownerReferences` and from Helm's
    `meta.helm.sh/release-name` annotation;
  - `dry_run: DryRun` (reused).
- `Api::apply(plan, Confirmation) -> Ticket<ApplyOutcome>`: the same shared gate function as
  confirm and reveal (epoch, accepted dry run, typed name). `ApplyOutcome { Done { summary },
  Conflict(ApplyConflict), Cancelled { reason }, Failed(QueryError) }`. On a 409 the backend reads
  the object again, and `ApplyConflict { cluster_now: String, now_version, changes_now:
  Vec<FieldChange> }` gives what the cluster has now against what the user opened, so the screen
  can show both. A conflict is never retried.
- Risk: Change, not Destructive, because A4 does not list apply. Every action on a protected
  context still needs the typed name. The confirm effect line is the mock's `CONFIRMS.apply`: "The
  object is replaced as you edited it, as field manager lensai, only if it is still at
  resourceVersion N."
- Unknown fields are kept (A9): the edited text is sent as parsed, with field order kept.
- `ClusterBackend::replace_dry_run(&ObjectRef, &str yaml, resource_version) ->
  BoxFuture<Result<(String /*result yaml*/, DryRun), QueryError>>` and `replace(&ObjectRef, &str,
  resource_version) -> BoxFuture<ApplyOutcome>`. Parsing, identity, diff and changes live in
  kubecortex-api and are shared by every backend.

### Terminals

- `TerminalKind { Local { context }, PodExec { target: ObjectRef, container: String, command:
  Vec<String> }, NodeShell { node: ObjectRef } }`.
- `Api::open_terminal(kind, size: TermSize { cols, rows }) -> TerminalSession`. A session has
  `write(&[u8])`, `resize(TermSize)`, `output_after(seq) -> (Vec<Arc<[u8]>>,
  dropped_before: u64)` (a bounded byte ring, oldest dropped and counted, D3), `state()` and
  `close()`. Dropping a session closes it.
- `TermState { Connecting, Open, Ended { at: SystemTime, reason: String }, Failed(QueryError) }`.
  The reason is concrete, for example "the pod was deleted", "the shell exited with code 0" or
  "connection lost".
- **Local:** `portable-pty` runs the user's `$SHELL`. `KUBECONFIG` is set to a generated
  one-line file with `current-context: <context>`, followed by the user's own kubeconfig paths,
  so kubectl in that tab targets the tab's context. The generated file goes in the app's runtime
  directory and is removed when the tab closes. No credentials are copied.
- **Pod exec:** kube `ws` exec with a TTY, through the backend.
- **Node shell:** its own gated flow, not an `Action` (the plan carries a pod spec):
  1. `Api::prepare_node_shell(node: ObjectRef) -> Ticket<Result<NodeShellPlan, QueryError>>`
     reads the node's resource version and runs a server dry run of creating the debug pod in
     `kube-system`. The pod is privileged with `hostPID`, `hostNetwork` and `hostIPC`, pinned to
     the node with `nodeName`, and labelled `app.kubernetes.io/managed-by=kubecortex` and
     `kubecortex/node-shell=<node>`. Risk: Destructive (A4).
  2. `Api::open_node_shell(plan, Confirmation) -> Ticket<Result<TerminalSession, QueryError>>`
     goes through the shared gate (epoch, accepted dry run, typed name on protected contexts),
     creates the pod and attaches.
  3. Closing the tab deletes the pod and shows the result.
  4. On start, the app lists pods with that label left over from a crash and offers to delete
     each one through `Api::prepare(Action::DeletePod)` and `confirm`, the normal gated delete.
     It never deletes them silently.
  - The image is a setting, defaulting to `busybox:1.36` (it has `nsenter`). The plan's effect
    line names the image, because the cluster will pull it.
- **VT model** (kubecortex-core, headless; the parser is behind it, so `vte` can be swapped for a
  hand-written one without touching callers): `TermGrid::new(TermSize)`, `feed(&mut self, &[u8])`,
  `resize`, `cell(row, col) -> TermCell { ch, fg: TermColor, bg: TermColor, bold, italic,
  underline, inverse }`, `cursor()`, `scrollback(n)`, `title()`. Covers what a shell and `top`
  need: cursor movement, erase, SGR 16, 256 and truecolour, the alternate screen, scroll regions
  and bracketed paste mode. Unknown sequences are ignored and counted, never drawn as garbage.
- `ClusterBackend::exec(ExecRequest, TermIo) -> BoxFuture<Result<(), QueryError>>` and
  `create_node_shell_pod` / `delete_node_shell_pod`. `TermIo` is the byte channel pair the
  session owns.

### Port forwards

- `Api::start_forward(ForwardRequest { target: ObjectRef (Pod or Service), remote_port: u16,
  local_port: Option<u16> }) -> Forward`. It binds `127.0.0.1` only, never `0.0.0.0`, and the
  OS picks the port when none is given.
- A forward has `state() -> ForwardState { Starting, Active { local: SocketAddr, pod: String },
  Reconnecting { reason }, Failed(QueryError), Stopped }`, `stop()`, `opened_at` and `url()`.
- A Service target picks a ready pod from its EndpointSlices. When that pod goes away the
  forward is `Reconnecting` with the reason, until another ready pod is found.
- `Api::forwards() -> Vec<ForwardSummary>` lists forwards across contexts, as the mock does
  ("across all clusters"). All forwards stop when the app quits and when their context is
  removed. A context switch does not stop forwards, because the mock lists them across
  clusters.
- Not a cluster change, so there is no confirmation; the New forward dialog is a form.
- `ClusterBackend::port_forward(&ObjectRef pod, remote_port, stream) -> BoxFuture<Result<(),
  QueryError>>`, one call per accepted local connection.

### kubecortex-app wiring (step 0 does it, so the screen tasks only build screens; the Wave 3 lesson)

- `Y` on a selected Pod, Deployment, Node or kind row, and Edit in detail panels, open the Edit
  YAML screen for that object.
- `Ctrl+J` toggles the dock. Tools > Terminals and Network > Port forwards become built entries.
  `F` opens Port forwards.
- Placeholder bodies for Edit YAML, the dock, Terminals and Port forwards, with feeds or handles
  reachable from `Feeds`. The keymap and palette entries are added, and app tests open each
  screen.

### Fixtures and stubs

- **FixtureBackend:**
  - apply for `payments-gateway`, covering every mock state: passes, server-rejected (the mock's
    webhook text), conflict (cluster now 884297, replicas 4, image 7.0.1);
  - exec scripted per pod (the mock's `wget` transcript), plus a session that ends ("the pod was
    deleted");
  - a node shell that creates, scripts and deletes;
  - forwards for the mock's `FORWARDS` rows, one of them Reconnecting.
- **upstream:** every new method returns `Unsupported { reason: "not wired yet" }` until task U.
- **Breakage:** step 0 also fixes what its additions break, including exhaustive matches over
  `Action` and the `ClusterBackend` test doubles. The step-0 delegate macros are extended.

## Tasks (after step 0)

| Task | Owns | Needs |
|---|---|---|
| U. upstream: replace dry run and replace (resourceVersion precondition, strict validation, conflict re-read), exec, node-shell pod lifecycle, port-forward transport | `kubecortex-api/src/kubecortex_backend/` | step 0 |
| V. Edit YAML screen: Edit and Diff views with highlighting, error line marker, Checks panel, conflict view, apply confirm | `kubecortex-app/src/screens/yaml/`, the apply view in `confirm/` | step 0 |
| X. VT model and local terminal: `TermGrid` with `vte`, local PTY session | `kubecortex-core/src/vt/`, `kubecortex-api/src/terminal/` | step 0 |
| W. Terminal dock, Terminals screen, node-shell confirm and leftover-pod offer | `kubecortex-app/src/dock/`, `kubecortex-app/src/screens/terminals/` | step 0, X |
| Y. Port forwards screen and New forward dialog | `kubecortex-app/src/screens/forwards/` | step 0 |

U, V, X and Y run in parallel after step 0; W runs after X. Every UI task renders PNGs and is
compared with the mock, including the failure states, before merge.

## Rules this wave leans on

- **A4:** node shell is destructive; apply is a change; both are gated, and so is deleting a
  leftover node-shell pod.
- **A5:** apply and node shell are bound to the resource version or dry run they were confirmed
  on; a conflict shows both versions and is never forced.
- **A9:** unknown fields kept; managedFields removed from the edit text.
- **C5:** diff, changes and checks are computed in kubecortex-api.
- **D3:** terminal and forward byte rings count what they drop.
- **D5:** terminal output is drawn from the grid, never interpreted as markup.
- **D7:** Secrets cannot be edited as YAML; `ApplyPlan` never prints the document; no secret
  values in terminals that we inject; KUBECONFIG holds no credentials.
- **D10:** the diff view is virtualised for large objects.

## Not verified in this wave

**Verified on a live kind cluster (v1.30.0, one node) on 2026-11-29** by the `e2e/` suite
(`e2e/run.sh`, `e2e/tests/live/`): Replace with a resourceVersion precondition (a dry-run diff of
one field, a real replace read back with kubectl, a moved object is a `Conflict` that changes
nothing, a Secret is refused); pod exec (a command, an interactive shell with typed input, a
missing binary is reported, not a quiet end); the node shell (gated on a protected context, lands
in the node's namespaces, the debug pod is deleted on close, no leftover); port-forward to a
Service and to a Pod (real HTTP through it, the port closes after stop, a Service with no ready pod
is never Active).

Differences found live, not yet fixed (details in `docs/plans/wave-7c-e2e.md`):

- The default node-shell image `busybox:1.36` is not in the e2e cluster; the suite sets
  `alpine:3.22`. Nothing else was pulled, so whether the default pulls fine on a normal cluster is
  still not checked.
- `Forward::stop` flips the state to Stopped at once but the listener closes when the runtime next
  polls the aborted task, so the port can accept a connection for a moment after "Stopped".

Not covered by the suite: Replace of a resource owned by Helm or a controller (the `OwnerKind`
checks), and node shell on a node without `nsenter` in the image.

### Step 0 as built

Decisions where the text above left a choice or could not be followed as written. Each one that
changes what a later task sees has a row in `docs/interface-requests.md`.

**kubecortex-core**

- **Apply types** (`apply.rs`): `DiffKind`, `DiffLine`, `FieldChange`, `OwnerKind`, `ApplyCheck`
  (each variant has `tone()`, `label()` and `explanation()`, so the screen picks nothing, C5),
  `ApplyConflict`, `ApplyOutcome`, `Compared`. `ApplyCheck::effect` says "N field changes"; the
  mock's "1 field changes" is a typo we do not copy.
- **Terminal and forward types** (`terminal.rs`, `forward.rs`): `TerminalKind`, `NodeShellPod`,
  `TermSize` (never zero), `TermState` (Connecting, Open, Ended { at, reason }, Failed),
  `ForwardId`, `ForwardRequest`, `ForwardState` (label "Reconnecting, <reason>", as the mock),
  `ForwardSummary`. `ResourceKind::api_version()` was added for the identity check.
- **TermGrid is a skeleton only** (`vt/mod.rs`). There is no VT parser and no `vte`: `feed` counts
  the bytes it was given and draws nothing, and `unsupported()` says so, so a screen that draws
  from it shows "not supported yet" and never a blank that looks like a quiet shell. The cell,
  cursor, colour and `TermAttrs` (a bit-flag newtype, because clippy refuses more than three
  bools in a struct) types are the shape task X fills in.

**kubecortex-api**

- **`Api::prepare_apply` and `Api::apply` are fully implemented** over the new backend methods
  `replace_dry_run` and `replace`, against the fixtures; upstream answers "not wired yet".
  - The backend traits return the raw `ReplacePreview { live, dry_run, server_result }` and
    `ReplaceOutcome { Done, Conflict { cluster_now, now_version }, Failed }`; `Api` builds the
    plan, the checks, the diff (`similar`, at most `MAX_CHANGES` = 500 changes) and the
    `ApplyConflict`. The plan said `BoxFuture<ApplyOutcome>`; moving the work to `Api` keeps task
    U to the transport only.
  - A missing `resourceVersion` in the edited text is `Invalid`, not a silent re-read.
  - The identity (apiVersion, kind, namespace, name) is checked against the kind's built-in
    apiVersion BEFORE the dry run, so an edit that changed it sends nothing.
  - A Secret is refused with `QueryErrorKind::Other` (D7): `QueryErrorKind` has no `Unsupported`
    variant and adding one would touch every exhaustive match. The text names the rule.
  - Field-change paths are `[name]` for list items with unique names and `["key"]` for odd keys;
    `resourceVersion`, `generation`, `managedFields` and `status` are not reported.
  - `ApplyPlan` has a hand-written `Debug` that never prints the document (D7). `blocked()` fails
    closed: anything it cannot read as passing blocks the apply.
- **Terminals.** `Api::open_terminal(&TerminalKind, TermSize)` takes the kind by reference
  (clippy `needless_pass_by_value`). A pod exec returns a `TerminalSession` at once, Connecting.
  A node shell asked for through `open_terminal` is `Failed` ("use prepare_node_shell"): the gate
  cannot be skipped. A local terminal is `Failed` "not wired yet" (the PTY is interface only).
  The byte ring is 1 MiB by default (clamped to at least 16 KiB), counts what it drops (D3), and
  a reader that asks from an old offset is told how many bytes it missed. `write` is
  non-blocking and capped at 64 KiB per call, and answers `Full` rather than waiting.
- **Node shells.** `prepare_node_shell` reads the node and dry-runs the debug pod; `open_node_shell`
  goes through the shared `gate_refusal` (a refusal is `Err(QueryErrorKind::Refused)`, not
  `Cancelled`) and creates the pod. The pod is deleted exactly once when the session ends, is
  closed or is dropped; if the shell cannot attach it is deleted at once. `NodeShellCleanup`
  (NotNeeded, OnClose, Pending, Deleted, Failed) is a status polled on the session, not a
  `Ticket`, so a screen can show it every frame. `leftover_node_shells` lists pods an earlier
  run left, leaving out the ones this app owns; deleting one goes through `Api::prepare` with
  `Action::DeletePod`.
- **Forwards.** `start_forward` returns `Result<Forward, Box<QueryError>>` and binds
  127.0.0.1 only; a taken local port is a `Failed` state, never another port. The run loop
  rechecks that a ready pod still exists (`DEFAULT_FORWARD_RECHECK`, `set_forward_recheck`),
  and caps open connections at `MAX_FORWARD_CONNECTIONS` (64). A new backend method,
  `forward_pods`, lists the pods behind a pod or service target; the plan did not name it.
  `stop_forward`, `forget_forward` (a stopped forward stays listed until forgotten) and
  `stop_forwards_for(context)` exist; dropping the `Api` stops every forward.
- **Fixtures.** `FixtureBackend::demo()` for `staging-eu`: `payments-gateway` apply (Accept,
  Reject with `MOCK_WEBHOOK_REJECTION`, MovedBeforePrepare and MovedAfterPrepare; the moved
  version is 884297 with 4 replicas and image 7.0.1, as the mock), the `wget` exec transcript,
  an exec session that ends "the pod checkout-api-7d9f8c6b5-2xkqp was deleted" after two
  commands, a node shell that is created, scripted and deleted, the leftover pod
  `lens-node-shell-ip-10-4-2-57` in kube-system, and forward pods. The fixture's leftover pods are
  NOT hooked to `execute` `DeletePod`: a test that deletes one sees the delete go through the
  gate and the fixture's delete answer, but the list does not shrink. The demo YAML adds a
  `resourceVersion` and a Helm annotation the mock's text lacks (the plan needs the version, and
  the Helm owner check needs the annotation).
- **upstream.** Every new method answers `Unsupported`-style "not wired yet" through
  `unscripted_wave5!`, which takes the message as an argument. The step-0 delegate macros are
  extended (`delegate_wave5!`); every `ClusterBackend` test double got one line.

**kubecortex-app**

- **Keys.** `Y` opens Edit YAML for the selected Pod (no detail open), Deployment, Node or
  generic-list row, in a new scope `Scope::EditYaml`, not in the lists' own scopes: the pins
  "deployments_and_nodes_have_the_list_keys_and_no_more" and "the_lists_column_follows_the_mocks_order"
  stay as they were. `Y` is not on the Secrets or Custom resources screens (D7). In a pod detail
  `Y` is still "YAML". `Ctrl+J` toggles the dock and fires from a text field; `F` goes to Port
  forwards. The new rows live in `keymap/wave5.rs` (the main table was at 766 lines) and are read
  with the rest through `keymap::all()`. `Esc` closes the editor through `Scope::Editor`, which
  is added only when no palette, keyboard map or confirmation is open, so one press closes one
  thing. Ctrl+J and F are rows of the mock's keyboard map and are listed on the overlay (Ctrl+J
  after the older Anywhere rows, not third as in the mock); `Y` and the editor's `Esc` are not
  in the mock's rows and are not listed. No bottom-bar hint was added for `Y`.
- **Screens.** `Screen::PortForwards` and `Screen::Terminals` are new; `NavItem::PortForwards` and
  `NavItem::Terminals` are built. Edit YAML is not a `Screen`: it takes the whole content slot
  while `Running.w5.edit` is set, as a pod detail does, and any screen change, a tab close or a
  context switch closes it (A5). Placeholder bodies are in `screens/forwards`,
  `screens/terminals`, `screens/yaml` and `dock/`, the places tasks Y, W and V will fill. They
  draw the real handles (forward rows with the engine's state words and tone, sessions with
  title and state, the edit target) and say they are placeholders.
- **State.** Wave 5 handles are in `app/wave5.rs`, NOT in `w4`, which `open_context` resets:
  terminal sessions and forwards belong to their own context and outlive a switch. Only the
  Edit YAML target is dropped on a switch. `Feeds` gained `forwards`, `terminals` and `edit`.
- **Palette.** Two commands: "Edit YAML of selected object" (disabled, "Select a row first",
  when there is nothing to edit; `Source.can_edit`) and "Toggle terminal dock". Port forwards and
  Terminals are listed as screens because they are built.
- **Demo.** `App::with_demo_forwards()` (tests and the `demo` feature) adds the mock's three
  forwards to `staging-eu` as scripted forwards: no listener, two Active and `svc/metrics-relay`
  Reconnecting, "pod restarted". The `--demo` run calls it.
- **Pins changed, with their reasons** (never loosened): the sidebar test of built entries
  and the shell test of enabled and disabled entries each gained Port forwards and Terminals
  (they are built now); the first test was renamed to say Wave 5. No other test was edited.
- **Not done in step 0:** the detail panels' Edit button and the rail's terminal icon stay
  disabled ("Not built yet"); the kind detail test pins that text, and the screen tasks own both.
  There was no screenshot comparison against the mock: no real screen exists yet, and each
  UI task renders and compares its own.
- **Size.** `app.rs` was at 799 lines; the subject-pod actions moved to `app/subject.rs` and the
  pod detail's key handling to `screens/pod_detail/keys.rs` (that module was already 804 lines
  before this wave). Every module is now under 800 lines and every function under 80.

**Known flakes** (not caused by step 0; the test and its race are untouched)

- `kubecortex-api` `api::tests_workloads::problems_are_assembled_from_the_watches_and_carry_freshness`
  failed once in one full run ("nodes (still connecting)") and passes alone.
- `kubecortex-app` `screens::kinds::tests_wiring::a_namespace_scope_restarts_a_namespaced_list_but_not_a_cluster_scoped_one`
  failed once under full-suite load (it counts watch handles that the backend drops on another
  thread); it passes 40 of 40 times alone.
