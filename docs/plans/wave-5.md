# Wave 5: Edit YAML, terminals, port forwards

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
feature (exec and port-forward) are already in `Cargo.lock` through srelens, so using them adds
no download. The terminal's escape-sequence parser is `vte` 0.14, taken from the local cargo
cache (MIT or Apache-2.0, checked by `cargo deny`). It is the one new direct dependency of the
wave, and the owner is asked to confirm it in the progress log. If the owner declines, the
parser is written by hand in `lens-core` against the same interface.

## Step 0: interfaces (lens-core, lens-api, and the lens-app wiring)

### Edit YAML (its own gated flow, like the reveal: `Action` is `Copy` and cannot carry a document)

- **Semantics: replace, not server-side apply.** The user edits the whole object, so Apply sends
  the edited object as a replace (PUT) with its `metadata.resourceVersion` set to the version the
  editor opened, plus `fieldManager=lens-oss` and `fieldValidation=Strict`. A moved object fails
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
  object is replaced as you edited it, as field manager lens-oss, only if it is still at
  resourceVersion N."
- Unknown fields are kept (A9): the edited text is sent as parsed, with field order kept.
- `ClusterBackend::replace_dry_run(&ObjectRef, &str yaml, resource_version) ->
  BoxFuture<Result<(String /*result yaml*/, DryRun), QueryError>>` and `replace(&ObjectRef, &str,
  resource_version) -> BoxFuture<ApplyOutcome>`. Parsing, identity, diff and changes live in
  lens-api and are shared by every backend.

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
     the node with `nodeName`, and labelled `app.kubernetes.io/managed-by=lens-oss` and
     `lens-oss/node-shell=<node>`. Risk: Destructive (A4).
  2. `Api::open_node_shell(plan, Confirmation) -> Ticket<Result<TerminalSession, QueryError>>`
     goes through the shared gate (epoch, accepted dry run, typed name on protected contexts),
     creates the pod and attaches.
  3. Closing the tab deletes the pod and shows the result.
  4. On start, the app lists pods with that label left over from a crash and offers to delete
     each one through `Api::prepare(Action::DeletePod)` and `confirm`, the normal gated delete.
     It never deletes them silently.
  - The image is a setting, defaulting to `busybox:1.36` (it has `nsenter`). The plan's effect
    line names the image, because the cluster will pull it.
- **VT model** (lens-core, headless; the parser is behind it, so `vte` can be swapped for a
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

### lens-app wiring (step 0 does it, so the screen tasks only build screens; the Wave 3 lesson)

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
- **srelens:** every new method returns `Unsupported { reason: "not wired yet" }` until task U.
- **Breakage:** step 0 also fixes what its additions break, including exhaustive matches over
  `Action` and the `ClusterBackend` test doubles. The step-0 delegate macros are extended.

## Tasks (after step 0)

| Task | Owns | Needs |
|---|---|---|
| U. srelens: replace dry run and replace (resourceVersion precondition, strict validation, conflict re-read), exec, node-shell pod lifecycle, port-forward transport | `lens-api/src/srelens_backend/` | step 0 |
| V. Edit YAML screen: Edit and Diff views with highlighting, error line marker, Checks panel, conflict view, apply confirm | `lens-app/src/screens/yaml/`, the apply view in `confirm/` | step 0 |
| X. VT model and local terminal: `TermGrid` with `vte`, local PTY session | `lens-core/src/vt/`, `lens-api/src/terminal/` | step 0 |
| W. Terminal dock, Terminals screen, node-shell confirm and leftover-pod offer | `lens-app/src/dock/`, `lens-app/src/screens/terminals/` | step 0, X |
| Y. Port forwards screen and New forward dialog | `lens-app/src/screens/forwards/` | step 0 |

U, V, X and Y run in parallel after step 0; W runs after X. Every UI task renders PNGs and is
compared with the mock, including the failure states, before merge.

## Rules this wave leans on

- **A4:** node shell is destructive; apply is a change; both are gated, and so is deleting a
  leftover node-shell pod.
- **A5:** apply and node shell are bound to the resource version or dry run they were confirmed
  on; a conflict shows both versions and is never forced.
- **A9:** unknown fields kept; managedFields removed from the edit text.
- **C5:** diff, changes and checks are computed in lens-api.
- **D3:** terminal and forward byte rings count what they drop.
- **D5:** terminal output is drawn from the grid, never interpreted as markup.
- **D7:** Secrets cannot be edited as YAML; `ApplyPlan` never prints the document; no secret
  values in terminals that we inject; KUBECONFIG holds no credentials.
- **D10:** the diff view is virtualised for large objects.

## Not verified in this wave

Replace with a precondition, exec, the node shell and port-forward are built against fixtures and
srelens, not run on a live cluster. The owner is asked to check them end to end on a throwaway
kind cluster.
