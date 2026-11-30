# Imported backend crates: gaps and plan

Owner decision 2026-11-30 (`decisions.md`): separate from srelens, "just copy code as starters rest
we will build". On 2026-11-30 nine crates were copied once from srelens (MIT) at rev
`e46211d0010d5c68557e085e29fed3709ecf42f6`, from the local Cargo git checkout, and are developed
here since (rule section G). Nothing is fetched from srelens again.

| srelens crate | Here | Rust lines at import | Rust lines now (after `cargo fmt`) |
|---|---|---|---|
| `srelens-agent` (`crates/agent`) | `lensai-agent-cli` | 4,279 | 5,021 |
| `srelens-capability` (`crates/capability`) | `lensai-capability` | 5,954 | 6,138 |
| `srelens-kube` (`crates/kube`) | `lensai-kube` | 76,351 | 78,880 |
| `srelens-llm` (`crates/llm`) | `lensai-llm` | 3,943 | 4,027 |
| `srelens-mcp` (`crates/mcp`) | `lensai-capability-mcp` | 12,540 | 13,730 |
| `srelens-plugin-host` (`crates/plugin-host`) | `lensai-plugin-host` | 30,929 | 30,771 |
| `srelens-registry` (`crates/registry`) | `lensai-registry` | 48,715 | 48,874 |
| `srelens-sidecar-protocol` (`sdk/protocol`) | `lensai-sidecar-protocol` | 2,661 | 2,576 |
| `srelens-streams` (`crates/streams`) | `lensai-streams` | 8,315 | 8,558 |

Two names differ from a plain prefix swap: `srelens-agent` parses agent CLIs' output (Claude Code,
Codex, Cursor), so it is `lensai-agent-cli`, not to be confused with our assistant or SRE agent;
`srelens-mcp` exposes the capability registry over MCP, so it is `lensai-capability-mcp`, because
`lensai-api` already has its own MCP server (`mcp`), a `mcp_bridge` module and a `lensai-mcp-bridge`
binary.

The data files outside the crates that their tests read are in `testdata/backend/` under their
upstream paths (`examples/extensions/*.json`, `schemas/*.json`, `packages/core/src/lib/*.json`).

The crates keep edition 2021 and `license = "MIT"`, with srelens's notice in each `LICENSE-MIT`
and a header line in each manifest and `lib.rs`. That notice is required by the MIT licence and stays.

## Where they stand against our rules

They pass `cargo fmt`, `cargo clippy --all-targets --all-features -- -D warnings` (plain clippy plus
our `clippy.toml`), their own tests and `cargo deny` (with no advisory ignored). They are **not** on `[workspace.lints]`: each
manifest has an empty `[lints]` table on purpose. Counts below were taken on 2026-11-30 with a
script (text search, so approximate). "lib" is code outside `tests/`, `*tests.rs` files and
`#[cfg(test)]` items at column 0; "test" is the rest. Rule B2 allows unwraps in tests.

| Crate | `unwrap()` lib / test | `expect(` lib / test | `panic!`, `unreachable!`, `todo!` lib / test | `_ =>` arms lib / test | `unsafe` lib / test | files over 800 lines |
|---|---|---|---|---|---|---|
| `lensai-agent-cli` | 3 / 85 | 0 / 5 | 0 / 0 | 13 / 0 | 0 / 0 | 2 |
| `lensai-capability` | 2 / 71 | 0 / 20 | 0 / 2 | 8 / 0 | 0 / 0 | 3 |
| `lensai-capability-mcp` | 0 / 483 | 6 / 42 | 0 / 25 | 18 / 7 | 0 / 0 | 4 |
| `lensai-kube` | 4 / 1230 | 11 / 166 | 2 / 45 | 79 / 16 | 1 / 1 | 29 |
| `lensai-llm` | 0 / 20 | 0 / 2 | 0 / 13 | 5 / 3 | 0 / 0 | 1 |
| `lensai-plugin-host` | 6 / 578 | 17 / 122 | 6 / 93 | 55 / 11 | 27 / 2 | 10 |
| `lensai-registry` | 64 / 2351 | 30 / 61 | 13 / 43 | 50 / 17 | 3 / 2 | 27 |
| `lensai-streams` | 68 / 280 | 5 / 33 | 0 / 12 | 4 / 0 | 0 / 0 | 5 |
| `lensai-sidecar-protocol` | 1 / 54 | 4 / 3 | 1 / 4 | 2 / 2 | 0 / 0 | 1 |

Notes on the counts:

- `_ =>` counts every wildcard arm, most over strings or foreign types; rule A3 only bans them over
  our closed domain enums. Each needs a look, not a blind rewrite.
- `unsafe` is all FFI. In `lensai-plugin-host` it is the sidecar sandbox: the Windows AppContainer
  and Job Object calls (`sidecar/sandbox/windows.rs`), macOS `rusage` (`macos.rs`), the Linux
  launcher's `setrlimit`, `close_range` and `prctl(PR_SET_NO_NEW_PRIVS)` (`launch.rs`, `linux.rs`),
  `kill` in the watchdog, `geteuid`, and the `srelens-sidecar-probe` binary. In `lensai-kube` it is
  `access(2)` and `geteuid` in `path_lookup.rs`; in `lensai-registry` `flock` (`settings.rs`), the
  durable rename (`durable.rs`) and `geteuid` in tests. Our `unsafe_code = "forbid"` cannot apply
  to those crates as they are; each needs a safe wrapper crate (`rustix`, `nix`) or a named,
  documented exception.
- Files over 800 lines (rule C7): `lensai-kube` has `changed.rs` (9,540), `topology.rs` (5,553),
  `manifest.rs` (4,262), `bgp.rs` (4,211), `argo.rs` (3,534), `log_pages.rs` (3,288) and 23 more;
  `lensai-registry` has `extensions.rs` (5,487) and 26 more; `lensai-capability-mcp` has
  `stdio.rs` (4,323) and `http.rs` (2,928). Many of these hold large inline test modules.
- Public items are not all documented (`missing_docs` is off for them).

### chrono (RUSTSEC-2026-0543): removed

`chrono` is gone from the whole tree, so the advisory no longer applies and `deny.toml` has no
ignore. The four crates that used it (`lensai-capability`, `lensai-kube`, `lensai-registry`,
`lensai-streams`) now use `jiff` 0.2, the version the workspace and `lensai-app` already use.
Nothing else needed chrono: `k8s-openapi` 0.28 and `kube` 4 depend on `jiff`, not chrono, so no
feature had to stay on. Times users see keep their text: `$now` writes RFC 3339 UTC with
nanoseconds, the condition `lastTransitionTime` writes whole seconds, and the job `finished_at`
keeps the fraction width chrono chose (0, 3, 6 or 9 digits, `+00:00` offset).

### Lint exceptions added at import

Each carries a reason pointing here. None was needed because of our `clippy.toml` alone (its
thresholds for these lints equal clippy's defaults); they are real findings left for later.

- `#[expect(clippy::too_many_arguments)]` on 18 functions: `lensai-kube` `argo.rs` (2), `bgp.rs`
  (2), `changed.rs` (2), `crds.rs` (1), `lineage.rs` (4), `logs.rs` (2), `manifest.rs` (1), `topology.rs`
  (1); `lensai-streams` `forward.rs` (1), `helm.rs` (1).
- `#[expect(clippy::type_complexity)]` on 4 items: `lensai-kube` `changed.rs`
  (`evaluate_pod_failures`), `lensai-plugin-host` `manifest.rs` (`contributions`), `lensai-registry`
  `extensions/catalog.rs` (`published_0_3_line`, test) and `github.rs` (test `Server`).
- `#![allow(clippy::type_complexity)]` for `lensai-plugin-host/tests/validation.rs` (case tables of
  `fn` pointers).
- `#[allow(clippy::await_holding_lock)]` on the test modules of `lensai-kube` `argo.rs`,
  `changed.rs` and `workload_images.rs`: they serialise on a std `Mutex` across awaits on purpose.

### Tests not imported

Upstream ignored tests stay ignored (21 tests: 16 OS-sandbox conformance tests that srelens ran in a
separate CI job we do not have yet, 4 that need a live cluster, Helm or kubectl, and 1 that
downloads the public srelens catalog).
These were left out, and should come back when what they need exists here:

- Need `jsonschema` 0.58, which is not in the offline cache (not downloaded):
  `lensai-sidecar-protocol` tests `what_srelens_writes_is_a_host_message`,
  `what_a_sidecar_writes_is_a_sidecar_message`, `a_call_id_past_its_bound_is_refused` (`messages.rs`)
  and `an_app_request_is_an_operation_the_manifest_could_declare` (`schema.rs`);
  `lensai-plugin-host` `job_callback_schema_and_broker_agree_on_scope_and_bounded_inputs`,
  `the_protocol_schema_takes_exactly_the_calls_the_broker_takes`,
  `the_protocol_schema_takes_the_connect_params_the_connection_takes` (with their helper
  `conformance_cases`, `sidecar/broker.rs`) and
  `everything_srelens_writes_is_a_host_message_in_the_protocol_schema` (`tests/sidecar/main.rs`).
- Read srelens files that were not imported (its prose docs, its desktop app's `main.rs`, its
  TypeScript sources): `lensai-registry` `mcp_catalog_md_is_in_sync`,
  `every_tool_identifier_in_mcp_md_is_registered`,
  `every_flag_named_in_the_docs_is_real_or_explicitly_absent`, `every_json_block_in_the_docs_parses`,
  `every_anchor_the_mcp_docs_link_to_exists` (with helpers `doc`, `workspace_rust_sources`,
  `DOCUMENTED_AS_ABSENT`; `lib.rs`), `every_flag_the_configs_name_exists_in_the_cli`
  (`mcp_docs.rs`), `the_review_states_the_hosts_own_facts_for_the_pod_capabilities`
  (`extensions/pods.rs`, read a `.tsx` file); `lensai-plugin-host`
  `the_reference_example_is_a_manifest_this_host_accepts` (`tests/executable.rs`) and
  `every_code_is_documented_in_the_specification` (`tests/validation.rs`).
- Trimmed, Rust assertions kept: `a_web_users_registry_has_apps_but_no_desktop_settings`
  (`lensai-registry` `lib.rs`, dropped the check against `capabilities.ts`) and
  `the_refusal_is_the_one_the_manifest_reference_quotes` (`extensions/version_tests.rs`, dropped
  the check against `docs/extensions/manifest.md`).
- The two `examples/` targets (`lensai-plugin-host` `extension_host.rs`, `lensai-registry`
  `pack-extension.rs`) were not imported.

### Names still saying srelens

Renamed (wave 12, PR for `wave12/srelens-rename`): crate, binary and Rust identifiers; the
`application/vnd.lensai.{root,catalog,publisher}+json` DSSE payload types, with the pinned root
re-signed by root keys 1 and 2 and the test-root envelopes re-signed with the test seeds; the
`LENSAI_*` environment variables, each still reading its `SRELENS_*` name as a fallback
(`lensai_capability::legacy_env`); the `x-lensai-*` schema keys; the `lensai-extension-package`
format string; the sidecar host name and the MCP server name (`lensai`). Migrations, each with a
test: `settings.json` is copied from `app.srelens.desktop` to `app.lensai.desktop` once
(`settings::migrate_legacy_settings`); skills are still read from `~/.config/srelens/assistant/skills`
(`candidate_skills_dirs`); tools installed to `~/.srelens/bin` still count as managed
(`managed_dirs`). The argo cache dir and the sandbox and kubeconfig variables are read under both
names. Tools in `~/.srelens/bin` are not copied; they are found where they are.

Kept on purpose, and why:

- Credit and history: LICENSE-MIT files, the "Started from srelens (MIT) at rev e46211d" headers,
  `NOTICE`, `LICENSING.md`, `README.md`, `deny.toml`, `docs/`.
- Extension IDs and namespace `org.srelens` (and `org.srelensx` in the refusal test), the publisher
  id and name `srelens`, `srelens-apps.pub`, `srelens-publisher.pub`, `srelens.json`, and the
  release manifests and `.sig` files signed by srelens's own release key (`argocd-*`, `flux-*`,
  `example-release.json.sig`, `trust/srelens-*`). Those signatures cover the bytes, so they cannot be
  re-signed here. Renaming them needs a new signed release from the owner's key.
- `srelensApiVersion`, the manifest field the same signed manifests carry. Renaming it changes the
  bytes those signatures cover, for the same reason.
- Real srelens URLs: `github.com/srelens/...`, `raw.githubusercontent.com/srelens/srelens/...`
  (schema `$id`s), `api.github.com/repos/srelens/srelens/releases/latest`, the catalog repositories.
  They point at srelens-owned resources; the owner decides whether they move.
- `testdata/backend/` (upstream copies of srelens's schemas and examples), except the generated
  `sidecar-protocol.*.json` schemas, which follow our types.
- The test names `the_pinned_root_is_lensais_and_trusts_no_srelens_key` and
  `the_pinned_root_verifies_and_trusts_no_srelens_release_key`, and the test that asserts srelens
  keys are absent.
- `tests/fixtures/trust/generate.sh` names srelens's seeds and calls `scripts/extensions/trust.mjs`,
  which is not in this repository, so it cannot regenerate the fixtures. The fixtures were re-signed
  with a one-off script that reproduced the existing signatures first.

Other user-facing wording and comments still to clean up are listed by
`grep -ri srelens --exclude-dir=docs --exclude-dir=testdata`.

## Inherited issues

Moved from `docs/upstream-patches.md` (closed): these are now our own backlog.

| Date | Issue | Workaround here | Plan |
|---|---|---|---|
| 2026-11-29 | `lensai-kube` depends on `kube` 4.0.0, which pins `serde-saphyr` 0.0.27, which needs `smallvec` < 1.16. egui 0.37 needs `smallvec` 1.16, so the two cannot share a lockfile. | egui and eframe held at 0.36 in `Cargo.toml`. | Move `lensai-kube` to `kube` 5.x (needs `serde-saphyr` 2.x). Needs a download. |
| 2026-11-29 | `PodSummary.ready` totals `status.containerStatuses`, so a pod the kubelet has not reported on reads `0/0` where `kubectl get pods` reads `0/N` (`summarise_pod`, `lensai-kube` `workloads.rs`). | `KubeBackend` takes the total from `PodSummary.containers` when present. | Total from `spec.containers` in `lensai-kube`. |
| 2026-11-29 | `watch_pods` / `watch_namespaces` never return an error for an unreachable or unauthorised-but-not-forbidden cluster: `watch_typed` only returns on "forbidden" and otherwise reports `Reconnecting`, so before the first list arrives no `ConnectionFailed` or `AuthExpired` can be reported. | None: the screen stays in its connecting state. | Pass the last watcher error with `WatchStatus::Reconnecting` in `lensai-kube`. |
| 2026-11-29 | `DeploymentSummary` and `NodeSummary` carry no conditions, images, strategy or zone, flatten roles into text, drop the cordon taint and read `allocatable.pods` through an `f64`; the generic `watch_typed` and `scoped_api` are private. | `lensai-api` runs its own kube-rs watcher over `Api<Deployment>` and `Api<Node>` (`kube_backend/raw_watch.rs`), duplicating about 80 lines of the loop. | Export `watch_typed` (or a raw-object watch) from `lensai-kube` and drop the copy. |
| 2026-11-29 | kube-core 4.2.1 `Request::evict` writes the Eviction body's options under `delete_options`, while the API's key is `deleteOptions`, so `EvictParams.delete_options` would be silently ignored. This is kube-rs. | `lensai-api` never sets `delete_options`; `dryRun` goes as a query parameter. | Report to kube-rs, or recheck on `kube` 5. |

The 2026-11-29 note about missing `license` fields is closed: the manifests now say `license = "MIT"`
and `deny.toml` needs no clarification.

## Plan

One crate at a time, smallest first, each its own change with its tests green:

1. `lensai-sidecar-protocol`, `lensai-llm`, `lensai-agent-cli`, `lensai-capability`: document public
   items, replace library unwraps and `expect`s with typed errors (`thiserror` 2;
   `lensai-capability`, `lensai-kube` and `lensai-llm` are still on `thiserror` 1), review each `_ =>`, split files over 800 lines, then set
   `[lints] workspace = true` and fix what it reports.
2. `lensai-kube`, then `lensai-streams` and `lensai-capability-mcp`: the same, and split `changed.rs`,
   `topology.rs` and the other long modules; remove each `too_many_arguments` expect by grouping
   arguments.
3. `lensai-registry` and `lensai-plugin-host`: the same; decide how the sandbox's `unsafe` is
   allowed (one audited crate, or a named exception) before the crate takes `[workspace.lints]`.
4. Rename the remaining srelens names above, with a migration for anything already on disk.
5. Bring back the left-out tests once `jsonschema` is available and the docs they check exist here
   in our own words.
6. Done (2026-11-30): the four crates' `chrono` uses (RFC 3339 timestamps, log spool times) moved
   to `jiff`, and the `RUSTSEC-2026-0543` ignore is dropped from `deny.toml`.
7. Edition 2024 for each crate once it is on our lints.
