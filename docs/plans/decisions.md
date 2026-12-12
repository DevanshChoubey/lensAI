# Owner decisions

On 2026-11-29 the owner delegated the open decisions ("please take all these decisions"). Each entry below
is marked **delegated**: Claude decided it on the owner's behalf, and the owner can reverse any of them. Entries
marked **owner** were decided by the owner directly.

Some limits stay in force after the delegation:

- No rule is loosened. D6 says the model is contacted only on a user action. A10 says autonomy is opt-in. Both
  stay as written. Earlier the same day the owner said that no one would allow the twin to change a cluster
  directly.
- Choosing an option that needs a download is not permission to download. Those entries say **needs a
  download** and wait for the owner's yes when their wave starts.
- Nothing is done outside this machine: no pushes, no upstream issues or patches, and no run against a real
  cluster.

## Checks made before deciding (2026-11-29)

- `keyring` 4.2.0, `kubecortex-llm` and `kubecortex-agent` at rev e46211d0 were added in a scratch worktree.
  `cargo check -p kubecortex-api --offline` builds, and `cargo deny check` passes. All three, and everything they
  pull in, are already in the local cache, so none is a download.
- No Helm runner exists yet; task H1 builds it. The quit decision below sets what H1 must do.

## Cross-wave

| Decision | Choice | Who |
|---|---|---|
| Twin changes to objects managed from Git | A pull request or a copied patch, never a direct write. Everything else goes through the normal confirmation (`wave-8.md` O14). | owner |
| D6 | Owner decision 2026-11-30: the user chooses how the twin is triggered. A Settings toggle "Investigate automatically on watched contexts" (off by default); off means investigations start only from a button. D6 reworded to count that toggle as an explicit user action. The investigation prompt and what the twin reads are open for a larger discussion (`docs/plans/twin-prompt.md`). | owner |
| A10 | Owner decision 2026-11-30: unchanged. The twin, the assistant and the MCP server only read and propose; every change goes through the same confirmation as a human's. No autonomy. | owner |
| Backend: separate from upstream | Owner decision 2026-11-30: "just copy code as starters rest we will build". The nine upstream crates kubecortex-api used (rev `e46211d0`) were copied once into `crates/` as `kubecortex-agent-cli`, `-capability`, `-capability-mcp`, `-kube`, `-llm`, `-plugin-host`, `-registry`, `-sidecar-protocol` and `-streams` (MIT kept, notice in each `LICENSE-MIT` and `NOTICE`). The git dependency is gone; nothing is fetched from upstream again. Rule section G rewritten; plan to bring the crates up to our rules: `docs/plans/imported-backend.md`. | owner |
| A11 | Owner decision 2026-11-30: production contexts are PR-only, hard. Owner's words: "I Don't think we will ever have any prod env being touched without PR so let's only do PR hard only". Every change on a production context ends in a pull request draft or Unsupported; no direct apply, no in-app override. MCP and twin proposals on production become PR drafts. Defaults chosen (owner may change): Argo CD sync, Flux reconcile, Rollout promote/abort allowed; restart, cordon, drain, evict, shells and AI CLI handoff not offered on production; turning the flag off needs a typed name and is audited. Owner addition same day: a context can be linked to the team's own infrastructure repo (a local clone and/or remote), used when no Argo CD or Flux source owns the object. With a local clone, branch and commit work through the user's own git; push and PR need the Git host. Creating the PR needs a Git host client: host choice and download approval pending. | owner |
| MCP/AI CLI mock | Owner decision 2026-11-30: "approved as drawn". Pod and node shell, port forward, Secret and Helm value reveals stay off MCP; Esc keeps a proposal waiting; tokens shown once, Rotate is the recovery; "Also connect the MCP server" never starts it. | owner |
| Git host | **Superseded 2026-12-12:** no pull-request flow and no Git host client; Settings > Git hosts was removed and a token it kept is deleted from the keychain at start. Production changes end prepared for Git; the delivery tool applies them after a merge. Was: owner decision 2026-11-30: "use github for now". PRs go to GitHub through its REST API with a token the user enters (stored in the OS keychain, never logged); push uses the user's own git. Other hosts later. reqwest and keyring are already in Cargo.lock, so no download. D6 updated. | owner |
| Public release | Owner decisions 2026-11-30: rename before going public; owner chose "openlens", then changed it the same day to "lensAI" (owner aware "Lens" is another company's trademark for a Kubernetes app); publish the cleaned history to a fresh GitHub repo; all cluster and context names in the mock and tests are fictional; the release-notes research catalogue moves out of the repo. | owner |
| Terminal parser (`vte`) | Keep the hand-written parser from Wave 5. It is built and tested and needs no dependency. | delegated |
| `demo` feature on by default | Keep it on for development, so `cargo run -- --demo` works. Release packaging (Wave 9) builds with `--no-default-features`, and a CI check enforces that. | delegated |
| Geist Medium (weight 500 for row names) | Add it. The TTF is already on disk in the same OFL package the embedded Geist files came from (Regular is byte-identical, sha256 2c460a7a...), so no download is needed. Row names use it. | delegated |
| Upstream upstream patches | Kept as local notes in `docs/upstream-patches.md`. Filing them waits for the owner. Superseded 2026-11-30: the backend is ours (row "Backend: separate from upstream"); the open notes moved to `docs/plans/imported-backend.md`. | delegated |
| End-to-end test on a kind cluster | Stays the owner's. **Needs a download** (kind and a node image) and a local Docker. | delegated |

## Wave 6

| Decision | Choice |
|---|---|
| Quit while a Helm rollback or uninstall runs | Quitting does not wait. Task H1 must start `helm` so that it outlives the app: never `kill_on_drop`, and in its own process group, so the app's exit signal does not reach it. A test must show that dropping the runner leaves the child running. That way Helm finishes and never stays stuck in a pending status because the app quit. On the next open, the release is read again. |
| Release notes | Shown openly. Never logged and never sent to the assistant. |
| Pending release: lift the block for rollback and uninstall? (owner decision, open) | Default: keep blocking all three. Observed 2026-11-29 on Helm 4.3.2: rollback and uninstall of a pending-upgrade release are accepted (only upgrade refuses). The block reason now says so. Lifting it for rollback and uninstall needs the owner's choice. |

## Wave 7 (`wave-7.md`)

| # | Choice |
|---|---|
| O1 lock sign-in | (c) The lock ships disabled, with the "no system sign-in" state. |
| O2 keychain | Add `keyring` 4.2.0 (already cached; checked above). |
| O3 session-only key | Not offered. That state is removed from the mock. |
| O4 upstream crates | Add `kubecortex-llm` and `kubecortex-agent` at the pinned rev, used from kubecortex-api only (C2). Already cached; checked above. |
| O5 pod logs to the model | The masked last 200 lines, as in the mock, with a setting to turn it off. Off by default on protected contexts. |
| O6 conversations | In memory only. |
| O7 settings | The built and disabled split as in the plan's table. Stored as `settings.toml` through `toml_edit`, which is cached. |
| O8 proposal kinds | The plan's closed list. No token streaming in this wave. |
| O9 order | As planned: the Helm rollback review runs on fixtures until Wave 6 is merged. |

## Wave 8 (`wave-8.md`)

| # | Choice |
|---|---|
| O1 D6 | The model is contacted only when the user presses a button. |
| O2 start | Start is pressed once per session. Nothing starts automatically at launch. |
| O3 A10 | The wording is clarified for the twin's proposals. Autonomy stays off and is not built. |
| O4 notifications | Not built. |
| O5 dependencies | `serde_json`, with `tempfile` as a dev dependency. Both are already in the lock. No SQLite. |
| O6 more proposal kinds | Not in Wave 8. The fix is shown as diagnosis text. |
| O7 retention | 90 days for incidents, findings and activity. 14 days for baselines. Facts are kept until forgotten. |
| O8 runbooks | Imported only. The twin never fetches a URL. |
| O9 interface requests | Build IR-1 to IR-3. IR-4 is declined, and the PVC detector stays `Unsupported`. |
| O10 thresholds | Accept the plan's values as defaults, editable later. |
| O11 spend | Counted in tokens only. Dollars are shown only from a price the user types. |
| O12 provider | The twin uses the assistant's provider, model and key. |
| O13 order | Wave 7 step 0 merges first. The Helm detector runs on fixtures until Wave 6 is merged. |
| O14 | See Cross-wave (owner). |

## Wave 9 (`wave-9.md`)

| # | Choice |
|---|---|
| O1 server stack | (b) Our own thin `lens-server` on the `axum`, `hyper` and `rustls` crates already in the lock, plus `openidconnect`, which **needs a download**. O1b: OIDC sign-in, then impersonation. |
| O2 web path | Run the one-week spike first. If any of its gates fails, build the small approvals front end. The wasm32 target, `wasm-bindgen` and `trunk` **need a download**. |
| O3 four eyes | On. The person who asked cannot approve. On protected contexts, anyone who edited the proposal cannot approve either. It can be turned off by a chart value, documented for single-person teams. |
| O4 approvals store | One replica, with SQLite on a PVC. The SQLite crate **needs a download**. The audit log is kept 90 days and can be exported. |
| O5 sessions | 1 hour idle, 8 hours absolute. A host-only, `Secure`, `HttpOnly`, `SameSite=Strict` cookie. |
| O6 helm and node shell in web | Helm rollback stays `Unsupported` in web mode, so no helm is put in the image. Node shell is off. Pod exec is on and runs as the signed-in user. |
| O7 model key in a pod | A mounted Secret, never logged and never sent anywhere but the provider. |
| O8 inbound alert webhooks | Off. |
| O9 D6 and A10 | Unchanged. The twin proposes only on watched contexts. No autonomy. |

## Waves 10 to 13 (`wave-10.md` to `wave-13.md`), 2026-11-30

Source: the owner asked to turn a commercial desktop app's paid features from 2023 to 2026 into an open
plan (a private research catalogue of public release notes (kept outside the repo)). Clean room: the notes say what to
build, and the mock decides how it looks.

| # | Choice |
|---|---|
| P1 order | **delegated.** Wave 10 is custom resources and delivery: Argo CD, Flux and Rollouts. Wave 11 is scaling and External Secrets. Wave 12 is security, access review and spend. Wave 13 is built-in kinds and workspace. Wave 13 runs alongside 10 to 12. 11 and 12 start after Wave 10 step 0. |
| P2 CRD access | **delegated.** Use kube 4.2.1 through `kubecortex_kube::kube`. That is no new dependency, and `derive` is not used. There is one generic watcher and one gated merge patch. |
| P3 operators in tests | **delegated.** Tests use hand-written minimal CRDs, so no operator images or charts are downloaded. Controller effects stay `pending`. |
| P4 scanning | **delegated.** The app reads Trivy Operator reports and runs its own PSS checks. It does not scan images itself, because that needs a vulnerability database download. |
| P5 spend | **delegated.** Spend comes from OpenCost or prices the user types, otherwise `Unsupported`. There is no built-in price table. |
| P6: MCP server | **owner decision 2026-11-30: build.** A local MCP server in kubecortex-api, off by default and started only by the user. It listens on a Unix socket of mode 0600 in the user runtime directory, never on TCP, and a stdio bridge (`kubecortex-mcp-bridge`) connects to it. Each client has its own bearer token. Contexts are exposed one by one. A10 reading: an MCP client is one more proposer, like the assistant. Its read tools are the assistant's reads plus the screens' reads (key names only for Secrets, D7). Its propose tools only record a proposal with origin "MCP client <name>" and return its id. The user opens the proposal in the app, and the same plan and confirmation a click makes runs it (A4, A10). Nothing is written before that. Owner decision 2026-11-30, a hard rule: production (protected) contexts are changed only through a pull request. An MCP proposal on such a context is kept as a pull request draft (target, typed change, reason) and never reaches review, confirm or the cluster. No Git host client exists yet. Hand-written JSON-RPC, no new crate. Plan: `docs/plans/ai-tools.md`. |
| P7: external AI CLI handoff | **owner decision 2026-11-30: build.** The user's own AI CLI opens in the dock terminal with a kubeconfig scoped to one context (mode 0600, removed when the session ends). It gets a starter prompt with no Secret data and, optionally, an MCP client config. Installed tools are found by a PATH check only. Nothing is downloaded. The handed-off CLI is **not** gated by A4 or A10: it acts with the user's own rights, outside the app. Its only mitigation is the scoped kubeconfig. Because the app cannot hold it to pull-request-only, it is **not offered on a production (protected) context at all** (owner decision 2026-11-30; that replaces the typed-name confirmation first planned). Plan: `docs/plans/ai-tools.md`. |
| P8 held: AI that reads the screen and drives navigation | **owner decision needed.** It conflicts with D6 for any step that is not a user action. |
| P9 held: cloud import (EKS, AKS, GKE) | **owner decision needed.** It needs cloud SDK crates (a download), it handles cloud credentials, and it cannot be tested on kind. Clusters reached through kubeconfig exec plugins already work. |
| P10 held: extension API and marketplace | Needs its own design (sandboxing, signing). It is not planned. |
| P11 dropped | Shared team spaces, SSO/SCIM, central feature management, licence and offline activation, and account hierarchy. These belong to a hosted commercial service, and this app has no account. |
| P13 assistant and twin replaced | **owner decision 2026-12-09.** The in-app assistant (chat panel, provider and API-key storage, `kubecortex-llm`) and the SRE twin (incidents, investigations, memory, budget) are removed and replaced by the SRE agent: deterministic detectors, issues grouped by cause, and a handoff of an issue to the user's own AI tool over MCP or a command the user chose. The MCP server, its read and propose tools, the AI CLI handoff (P7) and the production gate (A11) stay unchanged. The masked reads moved to `kubecortex_api::reads`, the finding types to `kubecortex_core::sre`. Design: `docs/plans/2026-12-09-sre-agent-design.md`; plan: `docs/plans/wave-31.md`. |
| P12 naming | Plans, mock and UI use neutral names ("Delivery", "Scaling", "Secret sync", "Security", "Spend"). Never another product's feature names. |
