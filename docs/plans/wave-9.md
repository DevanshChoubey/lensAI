# Wave 9: web / in-cluster mode, approvals, Helm chart

Done when:

- **Web UI served by the in-cluster deployment.** A user opens the operator's Ingress URL, signs in through
  the cluster's identity provider (OIDC), and gets the same screens as the desktop app, backed by a
  `lens-server` pod. Sign-in, signing in, sign-in failed, session expired and not authorised are all drawn.
- **Requests run as the signed-in user** through Kubernetes impersonation (user name and groups from the
  verified ID token). The server's own account has no admin or write rights. A refusal is the user's RBAC
  refusal, shown as such (A1).
- **Every change goes through the same gate** as on the desktop: dry run, binding to context, namespace and
  resource version (Helm: revision), confirmation, typed name on protected contexts (A4, A5).
- **Approvals:** the twin proposes, a person in an approver group approves in the web UI, the engine runs the
  change as that person. One approval runs one change; a second approval, a stale view and an approval after
  the object moved never run anything twice or against a newer version. Four eyes: the person who asked
  cannot approve (O3, default on). Every attempt, including refused ones, is in an audit log.
- **The twin runs in the cluster** as its own pod, read-only, **propose-only, and only on contexts marked
  watched** until the owner changes D6 and A10 (rules section below). This wave builds no autonomy.
- **What web cannot do is visible:** local terminal, local port forwards, local kubeconfig contexts and node
  shell are drawn disabled with the reason, never hidden.
- **Helm chart** `deploy/helm/lens-server`: least-privilege RBAC, read-only by default, NetworkPolicy, no
  Ingress of its own unless the operator turns it on.
- **Web serving risk is decided by a spike first** (task A9). Nothing else is committed to before it reports.

All in the mock (`design/mock/NOTES.md`: Web sign-in, Twin approvals, Web mode limits; selectors "Mode: web,
in-cluster", "Web: ...", "Approvals: ..."). Mock first (rule F5): no screen below is built before its state is there.

Task ids (A9 to H9) share their spelling with rules A9, D9 and so on; in this plan a bare rule id such as D6
always means the rule, and tasks are called "task A9".

## Mock states added (this wave's design contract)

- **Sign-in (full-window gate, like the lock):** sign-in page (identity provider, who requests run as, what web
  cannot do), signing in (cancel, times out after 2 minutes), sign-in failed (what the provider said, what to
  do), session expired mid-use (names what was cancelled: waiting confirmations, open streams; says the twin
  and waiting approvals were not affected). **Not authorised:** page-level panel in the existing no-access
  style (access list refusal, not an empty cluster). Signed in: rail item and status line say who you are;
  the "who" dialog states the Kubernetes identity requests run as and the session limits.
- **Approvals screen (Twin sidebar):** queue (waiting, settled), detail (proposed by, asked by, bound to,
  dry run as proposed, who can approve, runs as), audit log. States: own request (four eyes), approved by
  someone else while you look (view refreshed, nothing ran twice), expired because the object moved
  (re-prepare), declined with a reason (reason required), role cannot approve, server has no helm
  (`Unsupported`), nothing waiting. The incident's proposal pane reads the same status as the queue.
- **Desktop vs web:** Connections (registered by the administrator; Add file and Paste kubeconfig disabled),
  Port forwards (empty state with the reason), terminal dock (local terminal and node shell tabs say why they
  are off; pod exec works), Services detail (Forward disabled), edge-lab sign-in notice.

## Dependencies and what is not available (checked against `Cargo.lock` and the local cache, 2026-11-29)

- **HTTP server stack is in the lock, as transitive crates only:** `axum` 0.7.9 (through `kubecortex-mcp`),
  `hyper` 1.13.0, `hyper-util` 0.1.21, `tower` 0.5.3, `tower-http` 0.6.11, `tokio-tungstenite` and `tungstenite`
  0.29.0, `rustls` 0.23.46, `ring` 0.17.14, `reqwest` 0.13.5. Which cargo features are enabled on them (axum
  `ws`, tower-http `fs`, `cors`) is **not verified**: the lock does not record features. `kubecortex-api` names none
  of them directly today.
- **Not in the lock:** `openidconnect`, `oauth2`, `jsonwebtoken` (no OIDC or JWT crate), `kubecortex-server`,
  `sqlx`, `rust-embed`. `kubecortex-server` at the pinned rev (e46211d) is in the git checkout: it provides OIDC
  login sessions (`openidconnect` 4), per-user cluster OIDC token handling, a capability registry over HTTP, a
  websocket hub and an asset server for upstream's own web frontend. Its header says streaming "arrives in a
  later plan". It pulls `sqlx` (sqlite), `aes-gcm`, `rust-embed`, `tikv-jemallocator`: new crates, new
  licences to check with `cargo deny`. Owner decision O1.
- **No settings, session store or cookie crate** is a direct dependency. A signed session cookie needs one
  (`cookie` or hand-built over `ring` HMAC). No new crate is added by this plan; each need is an owner decision.
- **Helm:** no `helm` binary can be assumed in a server image (O6). **Wasm tooling:** only the
  `x86_64-unknown-linux-gnu` Rust target is installed, `wasm-bindgen` and `wasm-pack` are absent, `trunk` is at
  `/usr/local/bin/trunk` (version not checked). Nothing has been built for wasm32 here.

## Serving the egui app on the web: the biggest risk, stated plainly

What is known (read 2026-11-29):

- `eframe` 0.36.2's manifest declares wasm32 dependencies (`wgpu`, `egui-wgpu`, `web-sys`, `wasm-bindgen`,
  `js-sys`) and describes itself as compiling "to web and/or natively". The workspace uses
  `default-features = false, features = ["wgpu", "default_fonts", "wayland", "x11", "accesskit"]`. So eframe
  has a web target. That is a claim from its manifest, **not something built or run here**.
- `kubecortex-app` depends on `kubecortex-api` **in-process** (`Api` is a concrete struct, `kubecortex-app/Cargo.toml`), and
  `kubecortex-api` owns a multi-threaded tokio runtime, `kube`, `reqwest` and upstream (D1, C2). That stack does not
  target wasm32 as written. Also `jiff` with `tz-system`, `tracing-subscriber`, `regex` and any `std::thread`,
  `std::fs` or keychain use in `kubecortex-app` are unchecked for wasm32.

What this means: the question is not "does eframe run in a browser", it is "can `kubecortex-app` be compiled without
`kubecortex-api`". The web build needs `kubecortex-app` to talk to a remote `Api` over HTTP and websocket from wasm32,
while the desktop build keeps the in-process one. That is a new seam (C3 allows one trait per seam; today's
only one is `ClusterBackend`, below `Api`), it freezes a wire contract for every call and stream, and it needs
a caller identity on every call (step 0). Unknown: wgpu on the WebGPU and WebGL2 paths for 10,000-row tables
(D10), text input and IME, copy and paste, accessibility (accesskit has no web screen reader story here),
bundle size, and whether `egui_extras` tables behave. Any of these can sink "same UI in the browser".

Options (O2): (a) **eframe wasm32 over a remote `Api` client**, one UI, largest risk; (b) a **separate small
web front end** (HTML and TypeScript or Rust-to-wasm without egui) for sign-in, the approval queue and incident
read-only views only; two UIs, mock still the contract, lowest risk, covers the mock's web states; (c) the
**desktop app as a thin client** to the in-cluster server (no browser): no wasm risk, not a "web UI".
**Plan default:** run the spike (A9) on (a); if it fails any gate below, ship (b) for this wave and leave the
rest of the screens to the desktop app. The wave is not scoped further until A9 reports.

Spike gates (A9, one week at most, output: a note, not merged UI): `kubecortex-core` and a `kubecortex-app` shell
(rail, Pods table with 10,000 fixture rows, one dialog) build for `wasm32-unknown-unknown` with `trunk`; frame
time under 16 ms on the table in a real browser (D10); typed-name confirmation works with a keyboard and paste;
the bundle size and first paint are written down; the dependency list of the `kubecortex-app` wasm build excludes
`kubecortex-api`, tokio and kube. Needs the wasm32 target and `wasm-bindgen` (not installed: a download; O2 covers it).

## Step 0: interfaces (kubecortex-core, kubecortex-api, lens-server)

Cannot start until O1 (server stack) and O2 (web path) have answers; A9 runs first. Implements every flow below
against fixtures (`FixtureBackend`, a `FixtureIdentityProvider`), tasks B9 to G9 fill in the real halves.

### Caller identity (open problem 8 in `sre-agent.md`)

`Api` and `ClusterBackend` calls carry no caller today. Step 0 adds `kubecortex_core::Caller { subject, name, groups,
session }` and one entry point, `Api::as_caller(&Caller) -> CallerApi`, whose methods are today's methods.
Desktop uses `Caller::local()` (the kubeconfig identity); the server builds one per request. No method exists
that runs a cluster call without a `Caller` (a test enumerates the public surface). `ClusterBackend` gets an
`Identity { Kubeconfig, Impersonate { user, groups } , Twin }` argument; `Twin` can only read (type-level: the
write methods do not accept it). This is an interface change to frozen crates (C8): filed in
`docs/interface-requests.md` for the wave reviewer.

### Types (kubecortex-core, closed enums, A3)

- `SessionState { SignedOut, SigningIn, SignedIn(Caller), Expired { at }, Failed(SignInError), NotAuthorised {
  subject, groups } }`. `SignInError { ProviderRefused { error_code }, LoginTimeout, TokenInvalid, NoGroupClaim,
  Unreachable { issuer_host } }`: the mock's failed state names the provider's code and what to do.
- `ApprovalRequest { id, proposal: Proposal, proposed_by: Origin, asked_by: Option<Subject>, context,
  namespace, target: ObjectRef, bound: BoundTo, dry_run: DryRunResult (as proposed), created_at, state:
  ApprovalState }`. `BoundTo { ResourceVersion(String), HelmRevision(i64) }`.
  `ApprovalState { Pending, Approved { by, at }, Declined { by, at, reason }, Expired { reason: MovedReason, at },
  Failed { by, error } }`. A transition is a compare-and-set from `Pending` only (below).
- `ApprovalRefusal { NotApprover { needs_group }, OwnRequest, AlreadySettled(ApprovalState), Expired,
  DryRunChanged { diff }, Unsupported { reason } (no helm in the image), Locked, Conflict }`. `Unsupported` is the mock's
  "server has no helm" state. No wildcard arms (A3).
- `AuditEntry { at, who: Subject, action: AuditAction { Proposed, Approved, Declined, Expired, Refused(ApprovalRefusal),
  SignedIn, SignedOut, SessionExpired }, request: Option<ApprovalId>, result }`. No object contents, no values (D8).
- `Origin` (Wave 7) gains `Twin { incident }`; the dialog already says "Proposed by the twin".

### Server (`lens-server`, new binary crate; the one place that serves HTTP)

- Routes: `GET /` (the web build), `/auth/login`, `/auth/callback`, `/auth/logout`, `/api/*` (one route per
  `CallerApi` call, JSON), `/ws` (watches, logs, exec as bounded, cancellable streams with the same dropped-lines
  marker, D2 to D4), `/healthz`. Every `/api` and `/ws` request needs a session; a missing or expired one is
  `401` with the typed `SessionState`, which the page turns into the expired gate.
- **Session expiry mid-use:** the server cancels that session's pending confirmations (it holds them, A5), closes
  its streams and returns `Expired`; the page draws "Confirmations that were waiting were cancelled: N" from the
  count the server sends, not from page state. Sessions: 1 hour idle, 8 hours absolute (values, O5).
- **Approvals store and "never double-runs":** an approval is a compare-and-set `Pending -> Approved` taken
  *before* the change runs, in a store with atomic conditional update. Default (O4): one `lens-server` replica
  (`replicas: 1`, `Recreate` strategy) with a SQLite file on a PVC; or a `ConfigMap`/CRD-backed store with
  `resourceVersion` compare-and-set if the operator wants more replicas. A crash between the compare-and-set and
  the change leaves `Approved`-with-no-result, which the server reports as `Failed`, never re-runs.
- **Approve path = the existing gate:** `review_proposal` re-runs the dry run as the approver; if the result
  differs from the proposal's, or the bound version moved, the request becomes `Expired` and nothing runs. The
  typed name is checked on the server, not the page. The twin has no code path to approve (grep test, as Wave 7).
- **Four eyes:** `asked_by` is the person who asked the twin or the assistant to propose it (twin chat, the
  incident's "Ask the twin"); detector-raised proposals have none. Default (O3): the approver must differ from
  `asked_by`, and on protected contexts must differ from anyone who asked or edited the proposal.
- **Identity mapping and impersonation:** the server verifies the ID token (issuer, audience, expiry, signature
  with the provider's keys, cached with their own expiry), takes `name` and `groups` through a configured claim
  map, requires a group in `auth.allowedGroups`, and impersonates `Impersonate-User` and `Impersonate-Group`
  with the API server's own prefix (for example `oidc:`) so names cannot collide with `system:*`. On clusters
  whose RBAC subjects come from cloud IAM, not the OIDC login (open problem 2), `identityMapping` in the values
  maps a claim to the Kubernetes user and groups to impersonate; without a mapping the page says so instead of
  guessing (A1). Primary path rationale below.
- **Watches per user, not shared:** a shared cache read with the server's account would show one user objects
  they cannot read (open problem 3). Default: one set of watches per signed-in user's impersonated identity,
  capped per user and per server (`limits.watchesPerUser`), closed on session end. The twin's own cluster-wide
  reads are filtered per cited object with `SubjectAccessReview` as the viewer before a finding is shown.
- **Secrets and D7:** Secret reveal and Helm values stay behind the same guarded reveal, over the user's own
  identity. The server logs no tokens, ID tokens or object contents (D7, D8). The identity provider token is
  dropped after sign-in; the session keeps name, groups and expiry only. Local `ApiKey` storage (Wave 7) has no
  OS keychain in a pod: the model key is a mounted Secret (O7).

### Primary sign-in path, and why

**OIDC login at the server, then impersonation.** Why: (1) it is the design `sre-agent.md` already commits to
(only the server's account holds `impersonate`; the agent's account never does); (2) it works with any cluster
whose RBAC is written against names and groups, including ones where the API server does not trust the same
identity provider; (3) the server never holds a user's cluster token, so there is no per-user credential to
refresh, store or leak (D7); (4) one identity provider, one login, for any number of registered clusters.
The cost is that `impersonate` is the dangerous permission: its `resourceNames` can list groups but cannot list
OIDC users ahead of time, so the chart limits `impersonate` on groups to `auth.allowedGroups` and the server
refuses to impersonate any user or group not derived from a verified token (a unit test and the NetworkPolicy
cannot stop a bug in this code; it is the main thing to review). **Kept as an owner decision (O1b):** an
ingress auth proxy that hands the server the user's own kubeconfig or token (forward the user's token, no
impersonation): simpler RBAC (no `impersonate`), but needs the API server to trust that token, short-lived
token refresh in the proxy, and the server must hold user tokens in memory for watches and streams.

## Twin in-cluster (builds on Wave 8; seams only here)

- Own pod `lens-twin`, own ServiceAccount: `get/list/watch` on workloads, events, nodes, Helm release Secrets
  *metadata only if the cluster allows it* (otherwise Helm detectors report "could not check"), **no `secrets`
  read, no write verbs, no `impersonate`**. Its own account cannot write: the only writes are approvals run as
  a person. Detectors, investigations, memory and budgets are Wave 8's; this wave adds the host.
- It proposes with `Origin::Twin { incident }` and a dry run the *server's* identity computed read-only; an
  approver's run repeats it as the approver. It never approves, never confirms, never types the name.
- **Still propose-only and watched contexts only** (A10, D6 below). "May act alone" stays drawn and off.
- Output to Slack or tickets carries the approver's name; webhooks inbound (Alertmanager and similar) are an
  owner decision (O8): an inbound request is untrusted input (D5) and needs a shared secret.
- Model key from a mounted Secret or an OpenAI-compatible gateway inside the network; D6 wording is the open item.

## Helm chart (`deploy/helm/lens-server`)

- **values:** `image`, `replicas` (1), `ingress` (disabled by default; class, host, TLS, annotations: the
  operator brings their own auth or terminates TLS), `auth.oidc` (issuer, client id, secret name, scopes,
  claim map), `auth.allowedGroups`, `auth.approverGroups` (default `[]`: nobody can approve until set),
  `auth.fourEyes` (true), `identityMapping`, `clusters` (the contexts the server may reach: in-cluster by
  default), `protectedContexts`, `session` (idle, absolute), `limits`, `twin.enabled` (false), `twin.watched`,
  `twin.model` (endpoint, key secret name), `helm.enabled` (false, O6), `persistence` (PVC size, storage class),
  `networkPolicy.enabled` (true), `resources`.
- **RBAC it creates** (nothing cluster-admin; read-only by default, writes only via approvals):
  - `lens-server` ServiceAccount: ClusterRole with `impersonate` on `groups` (resourceNames =
    `auth.allowedGroups`) and on `users`, `userextras/scopes`; `authentication.k8s.io` `tokenreviews` only if
    O1b is chosen. **No read or write of workloads.** Everything else runs as the impersonated user.
  - `lens-twin` ServiceAccount: read-only ClusterRole above, no Secrets.
  - No `ClusterRoleBinding` to `cluster-admin`; a render test (`helm template` + `kubectl auth can-i` against
    a kind cluster, E1) lists every rule and fails on a wildcard verb, wildcard resource or `secrets`.
- **NetworkPolicy:** server ingress only from the ingress controller's namespace (value) and probes; server
  egress to the Kubernetes API, the OIDC issuer and the twin; twin egress to the API, the model endpoint and
  Slack/ticket hosts by value. Default deny both ways (D6: no other network).
- **Ingress:** the server binds to a ClusterIP Service on one port with its own HTTP; TLS and any outer
  authentication are the Ingress's job. The chart refuses to render `ingress.enabled` without a host.
  `Secure`, `HttpOnly`, `SameSite=Lax` session cookie; `Host` and `Origin` checked against `ingress.host`.
- **Pod:** non-root, read-only root filesystem, no privilege, seccomp `RuntimeDefault`, resource limits,
  PodDisruptionBudget not needed at one replica (written in the chart README).
- **Helm in the image** (rollback and uninstall from approvals): a pinned `helm` 3 or 4 binary would have to
  be added to the image, running with the impersonated identity (`--kube-as-user`, `--kube-as-group`). That is a
  download and a licence check. Until O6 says yes, `HelmRollback` approvals return `Unsupported` (drawn).

## Tasks (after step 0)

| Task | Owns | Needs |
|---|---|---|
| A9. Web spike: wasm32 build of a `kubecortex-app` shell, table frame time, paste, bundle size; written note | scratch crate or branch, not merged | O2 |
| B9. `lens-server`: routes, session and cookie, OIDC verification and callback, caller identity, expiry handling | `crates/lens-server/src/{auth,session}` | step 0, O1 |
| C9. Impersonating backend: `Identity` through `ClusterBackend`, per-user watch set and limits, streams over `/ws` | `kubecortex-api` (caller, identity), `lens-server/src/streams` | step 0 |
| D9. Approvals engine: store with compare-and-set, review as approver, four eyes, expiry on moved object, audit log | `kubecortex-api/src/approvals/`, `lens-server/src/store` | step 0, O3, O4 |
| E9. Twin host: `lens-twin` pod binary, read-only identity, proposals with `Origin::Twin`, SAR filter on findings | `crates/lens-twin` | step 0, Wave 8 |
| F9. Web front end: per A9's result, (a) `kubecortex-app` wasm build over a `RemoteApi`, or (b) the small approvals front end; sign-in gates, approvals, disabled-with-reason states | `kubecortex-app` or `crates/lens-web` | A9, step 0 |
| G9. Helm chart, values schema, render and RBAC tests, NetworkPolicy, chart README | `deploy/helm/lens-server/` | step 0 |
| H9. Adversarial suite, by a different agent than B9 and D9: impersonation escape, token and cookie canaries in logs, double approval race, replay after expiry, four-eyes bypass, cross-user finding leak | `crates/lens-server/tests/` | step 0, then B9, D9 |

Every UI task renders each mock state of its screen and compares it with the mock before merge.

## Tests (E, A6)

- **Double run:** N concurrent approvals of one request (two callers, retries, a replayed request id): exactly one
  `Approved`, one execution recorded by the backend double, every other call `AlreadySettled`. Crash between
  compare-and-set and execution: `Failed`, no re-run. Provenance: `derived` from the store's compare-and-set
  contract, written in the test.
- **Moved object:** the bound resource version or Helm revision changes between proposal and approval: `Expired`,
  zero writes. Dry run result changes: `DryRunChanged`, zero writes. Late approval after hours: same path (A5).
- **Four eyes:** approver equals `asked_by`: `OwnRequest`; approver in the approver group but asked_by empty:
  allowed; a user not in `approverGroups`: `NotApprover`; the twin's `Caller`: does not type-check.
- **Identity:** a token with a bad signature, wrong audience, expired, no allowed group, or an extra group claim
  not in the map: no session, typed `SignInError`. An impersonated request carries exactly the mapped user and
  groups (backend double records headers). The server's account has no `impersonate` on a group outside
  `allowedGroups` (chart render test, `derived` from the Kubernetes RBAC documentation, URL and date by the task owner).
- **Expiry:** an expired session cancels pending confirmations and streams; a late `confirm` is refused (A5).
- **Leak:** two users with different RBAC, one finding citing an object only one can read: the other sees
  "could not check", not the finding. **Canaries:** ID token, cookie value, a Secret value: absent from logs,
  errors, audit entries and `Debug` output (D7, D8).
- **Web states:** the mock's states against `FixtureIdentityProvider` and `FixtureBackend`, screenshot-compared (F7 task rule).
- **Chart:** `helm lint`, `helm template` golden files, the RBAC and NetworkPolicy checks above, on a kind cluster.

## Rules this wave leans on

- **A1, A2:** refusal vs empty, `Unsupported` for helm, expired and stale distinct; freshness on web watches.
- **A4, A5, A10:** the same gate, bound to context and resource version, propose only; one approval, one run.
- **C2, C3, C5, C8:** `lens-server` and the web client reach upstream only through `kubecortex-api`; the new `RemoteApi`
  seam; every status computed in `kubecortex-api`; the `Caller` change goes through `interface-requests.md`.
- **D1 to D4:** tickets, bounded and cancellable streams over `/ws`, dropped-lines marker; **D5:** tokens, cookies
  and the web build's input are untrusted and fuzzed where parsed (JWT parsing, cookie, callback query).
- **D7, D8:** no tokens or object contents in logs; **B1, B2, B3:** no `unsafe`, no panics, typed errors.

## Rule conflicts and wording found

- **D6** ("network goes only to API servers of contexts the user opened ... no telemetry; starting the app
  contacts no cluster until opened") does not fit a server that fetches the identity provider's keys at start, a
  twin that contacts a model without a user action, or a server that watches from boot. Needs rewording (O9);
  until then the twin is propose-only and runs only on watched contexts, as `roadmap.md` says.
- **A10** ("the assistant and the MCP server only read and propose") needs a sentence for the twin and for
  opt-in autonomy before Wave 9 ships anything beyond propose-only.
- **D7** says AI credentials live in the OS keychain only; a pod has none, so the model key is a mounted Secret.
  Needs the owner (O7). Related: D7's "tokens never reach logs" now also covers ID tokens and cookies.
- **C3** (one trait per seam): web adds the `RemoteApi`/`Api` seam and an identity provider seam; both have two
  implementations from day one (remote and in-process; real and fixture).
- **C1** ("headless crates never depend on UI crates"): `lens-server` and `lens-twin` are headless; the wasm
  build of `kubecortex-app` must not pull `kubecortex-api`. A `cargo tree` check is added to CI.
- **A9** ("YAML and JSON keep unknown fields") holds on the wire: the JSON for `/api` carries raw objects through.
- **Mock vs plan:** the mock shows a Helm rollback approval in web mode; it works only after O6 (else `Unsupported`).

## Not verified in this wave

- That `kubecortex-app` or any egui screen compiles and runs acceptably for wasm32 (nothing was built here; target and
  `wasm-bindgen` are not installed). Frame time, text input, paste, accessibility on web: unknown.
- Cargo features on the locked axum, hyper and tower-http; `openidconnect` and `kubecortex-server` build and
  licences (not in the lock); the SQLite or CRD store choice under load.
- Impersonation against a real API server, an EKS access-entry cluster, and a cluster whose OIDC prefix is
  non-default; the interaction of Helm's `--kube-as-user` with the pinned helm version.
- That `resourceNames` on `impersonate` for groups behaves as described on every supported Kubernetes version
  (to be read from the RBAC documentation by task G9; `derived`, with the URL and date).
- Any identity provider in practice (claims, refresh, logout); session behaviour behind a real Ingress; WebSocket
  idle timeouts of ingress controllers (the page must show a stream as stale when one drops, A2).
- Everything on a live cluster. The twin's behaviour is Wave 8's.

## Owner decisions needed (each with a default)

1. **O1, server stack:** (a) depend on `kubecortex-server` (OIDC, sessions, asset server, ws hub; new crates: `sqlx`,
   `openidconnect`, `aes-gcm`, `rust-embed`, `jemalloc`; and we still build the approval and streaming layer);
   or (b) our own thin `lens-server` on the `axum`, `hyper` and `rustls` already locked plus `openidconnect`
   (one new crate; audit with `cargo deny`). Default: (b). **O1b:** primary sign-in path: OIDC login plus
   impersonation (default, reasons above) or an ingress auth proxy handing over the user's token.
2. **O2, web path:** eframe wasm32 over a remote `Api` (the spike decides), the small separate approvals front end,
   or the desktop thin client. Default: run A9, then (b) if any gate fails. Needs adding the wasm32 target,
   `wasm-bindgen` and `trunk` to CI and the dev setup.
3. **O3, four eyes:** approver must not be the person who asked (default on); also on protected contexts, anyone
   who edited the proposal (default on); off by value for single-person teams (stated in the chart README).
4. **O4, approvals store:** one replica with SQLite on a PVC (default), or a CRD-backed store with
   compare-and-set for several replicas. Retention of the audit log (default: 90 days, exportable).
5. **O5, sessions:** idle 1 hour, absolute 8 hours (defaults in the mock); cookie name and domain handling.
6. **O6, helm in the image:** ship a pinned `helm` (a download) and enable Helm approvals, or leave
   `HelmRollback` as `Unsupported` in web mode. Default: unsupported until you say yes. **Node shell in web:**
   default off (privileged pod); pod exec on, as the user.
7. **O7, model key in a pod:** a mounted Secret (default) or a gateway without a key; D7 rewording.
8. **O8, inbound alert webhooks** (Alertmanager and similar): default off in this wave.
9. **O9, D6 and A10 wording** before the twin runs unattended, as `roadmap.md` already says. Default: wave ships
   propose-only on watched contexts and no autonomy.
10. **Dependence on Waves 7 and 8:** `Origin`, `Proposal`, `review_proposal` (Wave 7) and the twin engine
    (Wave 8) are used as designed in `docs/plans/wave-7.md` and `docs/plans/sre-agent.md`; until merged, step 0
    runs on fixtures.

**Decided 2026-11-29** on the owner's delegation: see `docs/plans/decisions.md`.
