# lensAI

[![ci](https://github.com/DevanshChoubey/lensAI/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/DevanshChoubey/lensAI/actions/workflows/ci.yml)
[![licence: AGPL-3.0-or-later](https://img.shields.io/badge/licence-AGPL--3.0--or--later-blue.svg)](LICENSING.md)
[![rust 1.100](https://img.shields.io/badge/rust-1.100-orange.svg)](rust-toolchain.toml)

A local-first Kubernetes desktop app, written in Rust with
[egui](https://github.com/emilk/egui). It reads your own kubeconfig and talks straight to your API
servers: no account, no cloud service, no telemetry.

lensAI's Kubernetes backend crates (`lensai-kube`, `lensai-registry` and the crates they use)
started from the MIT-licensed code of [srelens](https://github.com/srelens/srelens) at rev
`e46211d`, imported on 2026-11-30, and are developed here since. They are no longer a dependency
on srelens. This repo also holds the desktop app, the facade between app and backend, and the
shared types.

The name is a working name and may change (see [NOTICE](NOTICE)).

## Status

**Pre-alpha. Not ready for everyday use, and there are no releases yet.**

"Checked on kind" means the `lensai-api` calls behind a screen were run against a throwaway local
kind cluster (Kubernetes 1.30) by the suite in `e2e/`. Nothing has been verified on a managed
cluster (EKS, GKE, AKS) yet.

| Area | State |
| :--- | :--- |
| Shell, contexts, Namespaces, Pods, pod detail, YAML, events, logs | Built. Tested on fixtures, checked on kind |
| Deployments, Nodes (cordon, drain), Events, Problems, command palette | Built. Tested on fixtures; delete pod checked on kind |
| Other workload and config kinds, Secrets with a confirmed reveal, custom resources, Overview | Built. Tested on fixtures, Secrets checked on kind |
| Edit YAML (a replace bound to the resource version), terminals, node shell, port forwards | Built. Checked on kind |
| Helm releases (history, diff, rollback, uninstall), topology | Built. Helm checked on kind with Helm 4 |
| Assistant panel and settings | Built. The model is called only when you press a button; API keys live in the OS keychain |
| Screen lock | Ships disabled, with a "no system sign-in" state |
| SRE twin (detectors, findings, investigations) | Interfaces, store and fixtures only. No detectors for real clusters yet (`Unsupported`), no screens |
| Argo CD, Flux, Argo Rollouts, HPA, VPA, KEDA, Karpenter, External Secrets, Gateway API, admission | Engine only, no screens yet. Live tests written, not yet run |
| MCP server and AI CLI handoff | Engine only |
| Web and in-cluster mode | Not built (planned) |
| Linux | The only platform the app has been built and run on |
| Windows, macOS, aarch64 Linux | In the CI test matrix, but never built or run yet. The MCP socket is Unix-only |

Where the app cannot know something it says so instead of guessing. Some things that are
`Unsupported` today: TLS certificate expiry on real clusters (srelens cannot read it without
reading secret values), editing a `Secret` in Edit YAML, and forwarding a Service port that does
not exist.

The plan is in [docs/plans/roadmap.md](docs/plans/roadmap.md); the findings from the first kind
run are in [docs/plans/wave-7c-e2e.md](docs/plans/wave-7c-e2e.md).

## What it looks like

There are no screenshots of the app in the repo yet. The design contract is a single HTML mock,
[design/mock/index.html](design/mock/index.html): download it and open it from disk in any
browser. [design/mock/NOTES.md](design/mock/NOTES.md) lists every screen, state and key. A screen
is built only after its states are in the mock, and is compared with them before merge. The app
icon is in [design/icon/final](design/icon/final).

All data in the mock and in the fixtures is fictional.

## Principles

- Never show stale, partial or guessed cluster state as current. Every value comes with how fresh
  it is, or is `Unsupported` with a reason, or is an error. "Forbidden" is not an empty list.
- Never change a cluster without confirmation. Destructive actions name the context, namespace,
  kind, name and effect, in the app and over MCP alike.
- Tokens, keys and `Secret` data never reach logs. The app contacts only the clusters you open.
- AI proposes, the backend computes, you confirm.

The full rules are in [docs/engineering-rules.md](docs/engineering-rules.md).

## Building

Requires Rust 1.100 (pinned in `rust-toolchain.toml`; `rustup` installs it on the first build). On
Linux the window needs the usual X11 or Wayland development libraries.

```bash
git clone https://github.com/DevanshChoubey/lensAI
cd lensAI
cargo build --workspace
cargo run -p lensai-app -- --demo      # fictional clusters, no kubeconfig needed
cargo run -p lensai-app                # your kubeconfig (KUBECONFIG, else ~/.kube/config)
cargo test --workspace               # or: cargo nextest run --workspace
```

`--demo` needs the `demo` feature, which is on by default for now. The live-cluster suite in
`e2e/` is separate and needs Docker and kind; see [CONTRIBUTING.md](CONTRIBUTING.md).

## How it is built

| Crate | Role |
| :--- | :--- |
| `lensai-core` | Shared domain types: freshness, action risk, the clock |
| `lensai-api` | The command, query and stream facade over the backend crates that the app and MCP use. Also holds the fixture backend and the `lensai-mcp-bridge` binary |
| `lensai-kube` | Kubernetes client layer: connect, list, watch, logs, exec, port-forward, Helm |
| `lensai-registry` | Registers every backend capability and the extension inventory |
| `lensai-capability`, `lensai-capability-mcp`, `lensai-streams`, `lensai-plugin-host`, `lensai-sidecar-protocol` | Capability registry and audit, its MCP bridge, streaming cores, extension host and its sidecar protocol |
| `lensai-llm`, `lensai-agent-cli` | LLM provider transport and agent loop; agent-CLI event parsing |
| `lensai-app` | The desktop app (egui) |
| `e2e` (`lensai-e2e`) | The live-cluster suite against a throwaway kind cluster. Its own workspace, not part of the gates |

The backend crates were imported from srelens (see above); their plan to meet this repo's rules is
[docs/plans/imported-backend.md](docs/plans/imported-backend.md). The app imports only `lensai-api` and
`lensai-core`, and only `lensai-api` imports the backend crates. The app does
not derive cluster state itself; `lensai-api` returns every status and count. Most tests run on
fixtures, so they need no cluster.

## Contributing

Bug reports and pull requests are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first: it
explains the rules every change follows and how to report a problem without sharing cluster data.
Everyone taking part follows the [code of conduct](CODE_OF_CONDUCT.md).

To report a security problem, see [SECURITY.md](SECURITY.md). Do not open a public issue.

## Licence

`lensai-app`, `lensai-api` and the e2e suite are AGPL-3.0-or-later. `lensai-core` is MIT OR Apache-2.0,
so other projects can reuse the shared types. The nine backend crates imported from srelens stay MIT,
with srelens's notice in each crate's `LICENSE-MIT`. See [LICENSING.md](LICENSING.md) and
[NOTICE](NOTICE).

## Clean room

lensAI is independent. It is not affiliated with, endorsed by or supported by Mirantis (Lens),
the Freelens project or the srelens project. "Lens" is a trademark of its owner.

The project's rule (F5 in [docs/engineering-rules.md](docs/engineering-rules.md)) is a clean room
for design: no code, artwork, icons or screenshots from Lens, Freelens or other Kubernetes desktop
apps are used as design input. The design contract is the mock in this repo. Part of the feature
plan was drawn from the public release notes of a commercial desktop app, as a list of what to
build, not of how it looks.
