# Engineering rules

These rules apply to every crate in this repo. Where a rule can be checked by a tool, the tool is
the authority: `[workspace.lints]` in `Cargo.toml`, `clippy.toml`, `rustfmt.toml`, `deny.toml` and
`.github/workflows/ci.yml`. A change that weakens one of those files needs the reason in the commit
message and the owner's agreement.

The product's one promise: **never show stale, partial or guessed cluster state as current, and
never change a cluster without the user's confirmation.** Section A exists to keep it.

The rules adapt the engineering rules of the author's earlier project. The
Kubernetes backend crates started from MIT-licensed code and are developed here (section G).

## A. Correctness: truthful cluster state, confirmed changes

1. Every query returns exactly one of: a value with its freshness, `Unsupported { reason }` naming
   what is not handled, or a typed error. "Forbidden by RBAC", "API group not served", "metrics
   server missing" and "connection failed" are distinct results, never an empty list. A result
   that covers only part of what was asked (some namespaces forbidden, a page limit hit) says it
   is partial and what is missing.
2. Freshness is part of the value (`kubecortex_core::Freshness`): live (watch connected), stale (watch
   dropped, with the time it dropped), or snapshot (one list, with the time it was taken). A view
   whose watch has dropped never keeps showing as live. The active context and namespace are
   always visible.
3. No wildcard (`_ =>`) match arms over the closed domain enums in `kubecortex-core` and `kubecortex-api`
   (`Freshness`, `ActionRisk`, `StreamState`, `ResultScope` and any later ones). A new variant must
   fail to compile until every match handles it. Enums mirroring open Kubernetes strings (pod
   phase, condition reason) keep an explicit `Other(String)` variant instead of a wildcard.
4. Every cluster-changing action has an `ActionRisk` (read, write, destructive). Destructive
   actions (delete, drain, scale to zero, rollback, uninstall, exec into a node, secret reveal)
   need a confirmation that names the context, namespace, kind, name and effect. The same gate
   applies in the UI, the CLI and over MCP. Use server-side dry run where the API offers it, and
   show its result before the real call.
5. A confirmed action is bound to the context, namespace and resource version it was confirmed
   for. Switching context or namespace cancels pending confirmations. A conflict (the object
   changed since it was shown) is reported, never retried silently with the newer version.
6. Every expected value in a test carries provenance, recorded next to it:
   - `observed`: recorded from a real API server (distribution, Kubernetes version, date), stored
     as a fixture under `fixtures/`; or
   - `derived`: worked out from the Kubernetes API reference, a KEP or the official docs (URL and
     date read), with the reasoning written in the test.
   Expected values never come from running our own code and copying the output. A case without
   provenance is `pending`, and the feature it covers counts as unverified.
7. Results are deterministic: same input, same output, regardless of thread count, hash seed,
   locale, time zone or platform. Collections that reach output are ordered (`BTreeMap`, sorted
   `Vec`), never `HashMap` iteration order. Table sorts are stable.
8. Resource quantities (CPU, memory, storage) are parsed exactly: CPU as integer millicores,
   bytes as integers. `f32` and `f64` are banned in headless crates (clippy `float_arithmetic`
   denied); `kubecortex-app` may use them for layout and for display-only ratios, with a reason.
9. YAML and JSON from the cluster keep unknown fields. Editing writes with server-side apply and a
   named field manager; a field is never dropped silently, and a lost field is a reported warning.
   The field manager is `kubecortex` (`kubecortex_kube::manifest::FIELD_MANAGER`); `lensai` is the
   name earlier versions wrote and is only ever read as such. A server-side apply conflict whose
   only manager is `lensai` is the app's own past edit: the dry run says so in plain words and the
   apply then forces, only in that case. A conflict with any other manager is reported (A5), never
   forced.
10. The MCP server only reads and proposes (the in-app assistant was removed, owner decision
    2026-12-09). A proposed change goes through the same confirmation as a human's (A4); no AI
    tool ever supplies a figure the backend did not return. On a production context (A11) a proposal ends in a pull request draft, never in a
    confirmation that applies it.
11. A context flagged production is changed only through a pull request (owner decision
    2026-11-30: "we will ever have any prod env being touched without PR so let's only do PR hard
    only"). KubeCortex AI never applies a change there, from the UI or MCP:
    every write or destructive action ends in a pull request draft against the object's Git source
    (the Argo CD or Flux source that owns it, else a repository the user linked to the context, matched
    by kind, namespace and name; several matches mean the user picks, never a guess), or `Unsupported { reason }` when no source is known.
    It never falls back to a direct apply, and there is no override in the app. Allowed through A4:
    reads (logs, port forward, Secret reveal) and actions that only apply what Git already holds or
    step a release Git defines (Argo CD sync, Flux reconcile, Rollout promote and abort). Not
    offered: restart, cordon, drain, evict, pod delete (no Git source to draft against), pod and node
    shell, a local terminal, and the AI CLI handoff (these run with the user's own rights, so KubeCortex AI
    cannot hold them to this rule). MCP refuses the same kinds with the same reason. Turning the production flag off
    needs the context name typed and is recorded in Audit.

## B. Code quality

1. `unsafe` is forbidden (`unsafe_code = "forbid"`) in every crate except a named FFI crate
   (`lens-ffi`, created only when needed). Every `unsafe` block there has a `// SAFETY:` comment.
2. Library crates do not panic on any input: no `unwrap`, `expect`, `panic!`, `unreachable!`,
   `todo!`, `unimplemented!`, or panicking indexing/slicing/arithmetic on outside data. Tests,
   benches and build scripts may use them.
3. Errors are typed per crate (`thiserror`). `anyhow` only in binaries. A user-facing error says
   what failed, where (context, namespace, kind, name, container, file and line) and what the user
   can do.
4. `cargo clippy --all-targets --all-features -- -D warnings` and `cargo fmt --check` pass. No
   stubs, `todo!` or commented-out code is merged.
5. Every `#[allow(...)]` has a `reason = "..."`. Prefer `#[expect(...)]`.
6. Public items in library crates are documented (`missing_docs`).
7. Dependencies are checked by `cargo-deny`: permissive licences only (MIT, Apache-2.0, BSD-2/3,
   ISC, Zlib, Unicode-3.0, MPL-2.0), no known advisories, crates.io sources only (no git
   dependencies). The MIT/Apache crates may depend only on
   MIT/Apache/BSD/ISC crates.
8. C/C++ dependencies must build on Windows, macOS and Linux in CI with no manual install step
   (vendored/bundled features).

## C. Complexity and structure

1. Headless crates (everything except `kubecortex-app`) never depend on egui/eframe/wgpu/winit or any UI
   crate. CI checks this with `cargo tree`.
2. The backend crates (`kubecortex-kube`, `kubecortex-registry`, `kubecortex-agent-cli` and the
   crates they use, section G) are used from `kubecortex-api` only. `kubecortex-app` never depends on them; it talks to
   `kubecortex-api` and the types in `kubecortex-core`.
3. One trait per seam: `ClusterBackend` (`kubecortex-api` ↔ the backend crates), so tests run against recorded
   fixtures. No other traits or generics until a second implementation exists.
4. Limits: cognitive complexity 25, function length 80 lines, 7 arguments, type complexity 250.
   Exceeding one needs an `#[expect]` with a reason.
5. One query path for cluster state: every status, count, readiness figure and age on screen comes
   from `kubecortex-api`. The UI never derives cluster state (no counting pods, no computing readiness).
6. No global mutable state. Configuration and the clock (`Clock` value) are passed in.
7. Modules over 800 lines get split, unless generated or one coherent table of cases.
8. Crate boundaries are frozen per wave: a task may not change another crate's public interface;
   it files the need in `docs/interface-requests.md` and the wave reviewer decides.

## D. Production grade

1. The UI thread never blocks or awaits: no I/O, cluster call, exec, port forward, Helm render or
   AI call on it. `kubecortex-api` owns one async runtime on background threads. A request returns a
   ticket the screen polls each frame.
2. Streams (watches, logs, exec, port forwards, events) deliver through bounded channels and wake
   the UI through a repaint callback (`Fn() + Send + Sync`), so `kubecortex-api` never depends on
   egui. Many streams run at once; none blocks another.
3. Backpressure is visible. When a log or event stream outruns the UI, the oldest lines are
   dropped and a "N lines dropped" marker is shown. Nothing is lost silently.
4. Every stream and long operation can be cancelled, and cancellation is tested (stops promptly,
   leaves no partial state). Closing a tab or switching context cancels its streams.
5. Kubeconfig files, YAML, Helm charts, API responses, log bytes and terminal output (escape
   sequences) are untrusted input. Parsers are fuzzed (`cargo-fuzz`) and never panic, hang or
   allocate without bound.
6. Network goes only to the API servers of contexts the user opened, the auth plugins their
   kubeconfig names, and explicit user actions (update check, and pushing or opening a pull request on the Git
   host the user connected; GitHub first, owner decision 2026-11-30). A standing choice the
   user turns on in Settings counts as such an action. No telemetry. Starting the app contacts
   no cluster until a context is opened, except the contexts the user set the SRE agent to
   watch (owner decision 2026-12-09).
7. Secrets: tokens, client keys, exec-credential output and `Secret` data never reach logs,
   crash reports or an AI tool. Secret values stay hidden until an explicit reveal. App
   credentials live in the OS keychain only.
8. Logging and tracing use `tracing`, with spans around every request, stream, action and file
   operation. Logs never contain object contents by default.
9. CI runs the tests on Linux (x86_64 and aarch64), Windows and macOS. Frame-time and startup
   budgets get benchmarks once the shell exists; a regression over 10% fails the benchmark job.
10. Large lists are virtualised: a table of 10,000 rows keeps a frame under 16 ms.

## E. Tests

1. Layers, each with a home: unit tests next to the code; `insta` snapshots for parsed and
   rendered view models; `proptest` for invariants and round-trips; recorded API fixtures behind
   `ClusterBackend`; UI tests with `egui_kittest`; an end-to-end job against a local `kind`
   cluster once the shell exists.
2. A bug fix starts with a test that fails without the fix.
3. Never delete, `#[ignore]`, loosen or rewrite a test's expected value to get CI green. If an
   expected value is wrong, fix it with new provenance (A6) in a separate, explained change.
4. Tests are hermetic: no network, no live cluster (except the `kind` job), no wall clock (inject
   `Clock`), no machine-specific paths.
5. Coverage floor: 85% line coverage on `kubecortex-core` and `kubecortex-api` (checked with
   `cargo-llvm-cov`), once implemented.
6. Snapshot changes need a reason in the commit.
7. Test data is fictional: no real cluster names, hostnames, ARNs, account IDs, IPs, tokens or
   certificates. Use `example.com`, `10.0.0.0/8` and made-up names.

## F. Process

1. Small changes: one concern per change, ideally under 400 changed lines excluding snapshots.
2. Review: a fresh reviewer reads the diff itself, not the author's summary.
3. Commits explain why. Breaking a rule above requires saying so in the commit message.
4. CI must be green before merge.
5. Clean room for the design: no code, artwork, icons or screenshots from Lens, Freelens or other
   Kubernetes desktop apps are used as design input. The mock (`design/mock/index.html`) is the
   design contract. "Lens" is a working name and appears in no product icon; factual
   compatibility labels are fine.
6. UI: a UI wave is not done until each mock state is rendered from the app (examples/) and
   compared side by side with the mock render; the plan records the comparison.
7. UI: "No disabled placeholder controls. A control the app cannot perform yet is not shown; a
   control that cannot act right now says why next to it and stays clickable to explain." The
   wave that adds it lists every greyed control in today's app and either builds or removes it.
   (Added with the SRE agent design, owner decision 2026-12-09.)

## G. The backend crates (imported under the MIT License)

1. The Kubernetes backend is our own code. Owner decision 2026-11-30 (`docs/plans/decisions.md`):
   "just copy code as starters rest we will build". The eight crates `kubecortex-agent-cli`,
   `kubecortex-capability`, `kubecortex-capability-mcp`, `kubecortex-kube`, `kubecortex-plugin-host`,
   `kubecortex-registry`, `kubecortex-sidecar-protocol` and `kubecortex-streams` were copied once from MIT-licensed
   code at rev `e46211d0010d5c68557e085e29fed3709ecf42f6` and are developed here since. There is no
   upstream pin and no git dependency, and code is not fetched from that project again. A change to
   the backend is an ordinary change to this repo.
2. The imported crates do not yet meet sections A to E (unwraps, wildcard arms, long modules,
   `[workspace.lints]`). `docs/plans/imported-backend.md` lists the gaps per crate and the plan to
   close them; until a crate is brought up to the rules and opts into `[workspace.lints]`, it must
   still pass `cargo fmt`, plain `clippy -D warnings`, its tests and `cargo deny`. New code in those
   crates follows the rules in full.
3. The imported code is MIT licensed and stays MIT. Each imported crate's `LICENSE-MIT` keeps the
   copyright notice, and each crate's manifest and `lib.rs` header points to that file. The
   `LICENSE-MIT` files must not be removed or edited.

