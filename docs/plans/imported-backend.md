# Imported backend crates: gaps and plan

Owner decision 2026-11-30 (`decisions.md`): separate from upstream, "just copy code as starters rest
we will build". On 2026-11-30 nine crates were copied once from upstream (MIT) at rev
`e46211d0010d5c68557e085e29fed3709ecf42f6`, from the local Cargo git checkout, and are developed
here since (rule section G). Nothing is fetched from upstream again.

| upstream crate | Here | Rust lines at import | Rust lines now (after `cargo fmt`) |
|---|---|---|---|
| `kubecortex-agent` (`crates/agent`) | `kubecortex-agent-cli` | 4,279 | 5,021 |
| `kubecortex-capability` (`crates/capability`) | `kubecortex-capability` | 5,954 | 6,138 |
| `kubecortex-kube` (`crates/kube`) | `kubecortex-kube` | 76,351 | 78,880 |
| `kubecortex-llm` (`crates/llm`) | removed in Wave 31 (with its `LICENSE-MIT`; the assistant it served is gone) | 3,943 | 4,027 |
| `kubecortex-mcp` (`crates/mcp`) | `kubecortex-capability-mcp` | 12,540 | 13,730 |
| `kubecortex-plugin-host` (`crates/plugin-host`) | `kubecortex-plugin-host` | 30,929 | 30,771 |
| `kubecortex-registry` (`crates/registry`) | `kubecortex-registry` | 48,715 | 48,874 |
| `kubecortex-sidecar-protocol` (`sdk/protocol`) | `kubecortex-sidecar-protocol` | 2,661 | 2,576 |
| `kubecortex-streams` (`crates/streams`) | `kubecortex-streams` | 8,315 | 8,558 |

Two names differ from a plain prefix swap: `kubecortex-agent` parses agent CLIs' output (Claude Code,
Codex, Cursor), so it is `kubecortex-agent-cli`, not to be confused with our assistant or SRE agent;
`kubecortex-mcp` exposes the capability registry over MCP, so it is `kubecortex-capability-mcp`, because
`kubecortex-api` already has its own MCP server (`mcp`), a `mcp_bridge` module and a `kubecortex-mcp-bridge`
binary.

The data files outside the crates that their tests read are in `testdata/backend/` under their
upstream paths (`examples/extensions/*.json`, `schemas/*.json`, `packages/core/src/lib/*.json`).

The crates keep edition 2021 and `license = "MIT"`, with its copyright notice in each `LICENSE-MIT`
and a header line in each manifest and `lib.rs`. That notice is required by the MIT licence and stays.

## Where they stand against our rules

They pass `cargo fmt`, `cargo clippy --all-targets --all-features -- -D warnings` (plain clippy plus
our `clippy.toml`), their own tests and `cargo deny` (with no advisory ignored). They are **not** on `[workspace.lints]`: each
manifest has an empty `[lints]` table on purpose. Counts below were taken on 2026-11-30 with a
script (text search, so approximate). "lib" is code outside `tests/`, `*tests.rs` files and
`#[cfg(test)]` items at column 0; "test" is the rest. Rule B2 allows unwraps in tests.

| Crate | `unwrap()` lib / test | `expect(` lib / test | `panic!`, `unreachable!`, `todo!` lib / test | `_ =>` arms lib / test | `unsafe` lib / test | files over 800 lines |
|---|---|---|---|---|---|---|
| `kubecortex-agent-cli` | 3 / 85 | 0 / 5 | 0 / 0 | 13 / 0 | 0 / 0 | 2 |
| `kubecortex-capability` | 2 / 71 | 0 / 20 | 0 / 2 | 8 / 0 | 0 / 0 | 3 |
| `kubecortex-capability-mcp` | 0 / 483 | 6 / 42 | 0 / 25 | 18 / 7 | 0 / 0 | 4 |
| `kubecortex-kube` | 4 / 1230 | 11 / 166 | 2 / 45 | 79 / 16 | 1 / 1 | 29 |
| `kubecortex-llm` (removed in Wave 31) | 0 / 20 | 0 / 2 | 0 / 13 | 5 / 3 | 0 / 0 | 1 |
| `kubecortex-plugin-host` | 6 / 578 | 17 / 122 | 6 / 93 | 55 / 11 | 27 / 2 | 10 |
| `kubecortex-registry` | 64 / 2351 | 30 / 61 | 13 / 43 | 50 / 17 | 3 / 2 | 27 |
| `kubecortex-streams` | 68 / 280 | 5 / 33 | 0 / 12 | 4 / 0 | 0 / 0 | 5 |
| `kubecortex-sidecar-protocol` | 1 / 54 | 4 / 3 | 1 / 4 | 2 / 2 | 0 / 0 | 1 |

Notes on the counts:

- `_ =>` counts every wildcard arm, most over strings or foreign types; rule A3 only bans them over
  our closed domain enums. Each needs a look, not a blind rewrite.
- `unsafe` is all FFI. In `kubecortex-plugin-host` it is the sidecar sandbox: the Windows AppContainer
  and Job Object calls (`sidecar/sandbox/windows.rs`), macOS `rusage` (`macos.rs`), the Linux
  launcher's `setrlimit`, `close_range` and `prctl(PR_SET_NO_NEW_PRIVS)` (`launch.rs`, `linux.rs`),
  `kill` in the watchdog, `geteuid`, and the `kubecortex-sidecar-probe` binary. In `kubecortex-kube` it is
  `access(2)` and `geteuid` in `path_lookup.rs`; in `kubecortex-registry` `flock` (`settings.rs`), the
  durable rename (`durable.rs`) and `geteuid` in tests. Our `unsafe_code = "forbid"` cannot apply
  to those crates as they are; each needs a safe wrapper crate (`rustix`, `nix`) or a named,
  documented exception.
- Files over 800 lines (rule C7): `kubecortex-kube` has `changed.rs` (9,540), `topology.rs` (5,553),
  `manifest.rs` (4,262), `bgp.rs` (4,211), `argo.rs` (3,534), `log_pages.rs` (3,288) and 23 more;
  `kubecortex-registry` has `extensions.rs` (5,487) and 26 more; `kubecortex-capability-mcp` has
  `stdio.rs` (4,323) and `http.rs` (2,928). Many of these hold large inline test modules.
- Public items are not all documented (`missing_docs` is off for them).

### chrono (RUSTSEC-2026-0543): removed

`chrono` is gone from the whole tree, so the advisory no longer applies and `deny.toml` has no
ignore. The four crates that used it (`kubecortex-capability`, `kubecortex-kube`, `kubecortex-registry`,
`kubecortex-streams`) now use `jiff` 0.2, the version the workspace and `kubecortex-app` already use.
Nothing else needed chrono: `k8s-openapi` 0.28 and `kube` 4 depend on `jiff`, not chrono, so no
feature had to stay on. Times users see keep their text: `$now` writes RFC 3339 UTC with
nanoseconds, the condition `lastTransitionTime` writes whole seconds, and the job `finished_at`
keeps the fraction width chrono chose (0, 3, 6 or 9 digits, `+00:00` offset).

### Lint exceptions added at import

Each carries a reason pointing here. None was needed because of our `clippy.toml` alone (its
thresholds for these lints equal clippy's defaults); they are real findings left for later.

- `#[expect(clippy::too_many_arguments)]` on 18 functions: `kubecortex-kube` `argo.rs` (2), `bgp.rs`
  (2), `changed.rs` (2), `crds.rs` (1), `lineage.rs` (4), `logs.rs` (2), `manifest.rs` (1), `topology.rs`
  (1); `kubecortex-streams` `forward.rs` (1), `helm.rs` (1).
- `#[expect(clippy::type_complexity)]` on 4 items: `kubecortex-kube` `changed.rs`
  (`evaluate_pod_failures`), `kubecortex-plugin-host` `manifest.rs` (`contributions`), `kubecortex-registry`
  `extensions/catalog.rs` (`published_0_3_line`, test) and `github.rs` (test `Server`).
- `#![allow(clippy::type_complexity)]` for `kubecortex-plugin-host/tests/validation.rs` (case tables of
  `fn` pointers).
- `#[allow(clippy::await_holding_lock)]` on the test modules of `kubecortex-kube` `argo.rs`,
  `changed.rs` and `workload_images.rs`: they serialise on a std `Mutex` across awaits on purpose.

### Tests not imported

Upstream ignored tests stay ignored (21 tests: 16 OS-sandbox conformance tests that upstream ran in a
separate CI job we do not have yet, 4 that need a live cluster, Helm or kubectl, and 1 that
downloads the public upstream catalog).
These were left out, and should come back when what they need exists here:

- Need `jsonschema` 0.58, which is not in the offline cache (not downloaded):
  `kubecortex-sidecar-protocol` tests `what_kubecortex_writes_is_a_host_message`,
  `what_a_sidecar_writes_is_a_sidecar_message`, `a_call_id_past_its_bound_is_refused` (`messages.rs`)
  and `an_app_request_is_an_operation_the_manifest_could_declare` (`schema.rs`);
  `kubecortex-plugin-host` `job_callback_schema_and_broker_agree_on_scope_and_bounded_inputs`,
  `the_protocol_schema_takes_exactly_the_calls_the_broker_takes`,
  `the_protocol_schema_takes_the_connect_params_the_connection_takes` (with their helper
  `conformance_cases`, `sidecar/broker.rs`) and
  `everything_kubecortex_writes_is_a_host_message_in_the_protocol_schema` (`tests/sidecar/main.rs`).
- Read upstream files that were not imported (its prose docs, its desktop app's `main.rs`, its
  TypeScript sources): `kubecortex-registry` `mcp_catalog_md_is_in_sync`,
  `every_tool_identifier_in_mcp_md_is_registered`,
  `every_flag_named_in_the_docs_is_real_or_explicitly_absent`, `every_json_block_in_the_docs_parses`,
  `every_anchor_the_mcp_docs_link_to_exists` (with helpers `doc`, `workspace_rust_sources`,
  `DOCUMENTED_AS_ABSENT`; `lib.rs`), `every_flag_the_configs_name_exists_in_the_cli`
  (`mcp_docs.rs`), `the_review_states_the_hosts_own_facts_for_the_pod_capabilities`
  (`extensions/pods.rs`, read a `.tsx` file); `kubecortex-plugin-host`
  `the_reference_example_is_a_manifest_this_host_accepts` (`tests/executable.rs`) and
  `every_code_is_documented_in_the_specification` (`tests/validation.rs`).
- Trimmed, Rust assertions kept: `a_web_users_registry_has_apps_but_no_desktop_settings`
  (`kubecortex-registry` `lib.rs`, dropped the check against `capabilities.ts`) and
  `the_refusal_is_the_one_the_manifest_reference_quotes` (`extensions/version_tests.rs`, dropped
  the check against `docs/extensions/manifest.md`).
- The two `examples/` targets (`kubecortex-plugin-host` `extension_host.rs`, `kubecortex-registry`
  `pack-extension.rs`) were not imported.

### Names

Done in wave 12 (`wave12/main-fixes`): the imported name is gone from code, identifiers, test
names, comments, docs and fixtures. The one exception is the copyright line in each crate's
`LICENSE-MIT`, which the MIT License requires and which must not change. Crate, binary and Rust
identifiers, the `org.lensai` namespace, the publisher `lensai`, the `lensaiApiVersion` manifest
field and the `LENSAI_*` variables are the lensAI names.

Removed, with the fallbacks they served: the `legacy_env` module, so each `LENSAI_*` variable no
longer falls back to an old name (timeout, kubeconfig dir, managed OIDC marker, argo cache dir,
sandbox launcher and cgroup root, skills dir); the settings migration from the old app folder
(`settings::migrate_legacy_settings`); the skills folder under the old name; and the managed-dir
entry for tools installed under the old name. Tests deleted with them:
`legacy_env::tests` (three tests), `sidecars` `the_old_lensai_variables_are_still_read_when_the_new_ones_are_unset`,
`settings::legacy_migration_tests` (two tests) and `toolbox`
`tools_installed_before_the_rename_stay_in_a_managed_dir`.

Fixtures: the test trust root ships a test publisher `lensai` (namespace `org.lensai`), signed by a
test key from seed `0xd1`, in place of the imported release key. The release manifests
(`argocd-*`, `flux-*`) and the example release are re-signed with test keys, and the test
`releases_signed_before_559_verify_under_the_shipped_lensai_delegation` keeps its meaning for
them. `tests/fixtures/trust/generate.py` writes the signed fixtures. The pinned `root.json` is not
rewritten by it. The two upstream release keys are not in the repo any more; their key IDs are
inline in `the_pinned_root_verifies_and_trusts_no_upstream_release_key`, which, with
`the_pinned_root_is_kubecortexs_and_trusts_no_upstream_key`, guards that the pinned root trusts none of
the upstream keys.

## Inherited issues

Moved from `docs/upstream-patches.md` (closed): these are now our own backlog.

| Date | Issue | Workaround here | Plan |
|---|---|---|---|
| 2026-11-29 | `kubecortex-kube` depends on `kube` 4.0.0, which pins `serde-saphyr` 0.0.27, which needs `smallvec` < 1.16. egui 0.37 needs `smallvec` 1.16, so the two cannot share a lockfile. | egui and eframe held at 0.36 in `Cargo.toml`. | Move `kubecortex-kube` to `kube` 5.x (needs `serde-saphyr` 2.x). Needs a download. |
| 2026-11-29 | `PodSummary.ready` totals `status.containerStatuses`, so a pod the kubelet has not reported on reads `0/0` where `kubectl get pods` reads `0/N` (`summarise_pod`, `kubecortex-kube` `workloads.rs`). | `KubeBackend` takes the total from `PodSummary.containers` when present. | Total from `spec.containers` in `kubecortex-kube`. |
| 2026-11-29 | `watch_pods` / `watch_namespaces` never return an error for an unreachable or unauthorised-but-not-forbidden cluster: `watch_typed` only returns on "forbidden" and otherwise reports `Reconnecting`, so before the first list arrives no `ConnectionFailed` or `AuthExpired` can be reported. | None: the screen stays in its connecting state. | Pass the last watcher error with `WatchStatus::Reconnecting` in `kubecortex-kube`. |
| 2026-11-29 | `DeploymentSummary` and `NodeSummary` carry no conditions, images, strategy or zone, flatten roles into text, drop the cordon taint and read `allocatable.pods` through an `f64`; the generic `watch_typed` and `scoped_api` are private. | `kubecortex-api` runs its own kube-rs watcher over `Api<Deployment>` and `Api<Node>` (`kube_backend/raw_watch.rs`), duplicating about 80 lines of the loop. | Export `watch_typed` (or a raw-object watch) from `kubecortex-kube` and drop the copy. |
| 2026-11-29 | kube-core 4.2.1 `Request::evict` writes the Eviction body's options under `delete_options`, while the API's key is `deleteOptions`, so `EvictParams.delete_options` would be silently ignored. This is kube-rs. | `kubecortex-api` never sets `delete_options`; `dryRun` goes as a query parameter. | Report to kube-rs, or recheck on `kube` 5. |

The 2026-11-29 note about missing `license` fields is closed: the manifests now say `license = "MIT"`
and `deny.toml` needs no clarification.

## Plan

One crate at a time, smallest first, each its own change with its tests green:

1. `kubecortex-sidecar-protocol`, `kubecortex-llm`, `kubecortex-agent-cli`, `kubecortex-capability`: document public
   items, replace library unwraps and `expect`s with typed errors (`thiserror` 2;
   `kubecortex-capability`, `kubecortex-kube` and `kubecortex-llm` are still on `thiserror` 1), review each `_ =>`, split files over 800 lines, then set
   `[lints] workspace = true` and fix what it reports.
2. `kubecortex-kube`, then `kubecortex-streams` and `kubecortex-capability-mcp`: the same, and split `changed.rs`,
   `topology.rs` and the other long modules; remove each `too_many_arguments` expect by grouping
   arguments.
3. `kubecortex-registry` and `kubecortex-plugin-host`: the same; decide how the sandbox's `unsafe` is
   allowed (one audited crate, or a named exception) before the crate takes `[workspace.lints]`.
4. Rename the remaining upstream names above, with a migration for anything already on disk.
5. Bring back the left-out tests once `jsonschema` is available and the docs they check exist here
   in our own words.
6. Done (2026-11-30): the four crates' `chrono` uses (RFC 3339 timestamps, log spool times) moved
   to `jiff`, and the `RUSTSEC-2026-0543` ignore is dropped from `deny.toml`.
7. Edition 2024 for each crate once it is on our lints.

## Removal of `kubecortex-llm` (Wave 31, 2026-12-09)

The in-app assistant was the only user of `kubecortex-llm`, so the crate was deleted with it
(`docs/plans/wave-31.md`). Its `LICENSE-MIT` went with it; rule G3 keeps a crate's notice only
while the crate stays, and the copied code no longer exists here. `kubecortex-api` no longer
depends on `keyring`, `reqwest` or `async-trait` (the other crates keep their own `reqwest` and
`async-trait`). `kubecortex-agent-cli` is still in the workspace; nothing depends on it now.
