# Contributing to KubeCortex AI

Thank you for helping. KubeCortex AI acts on people's clusters, so most of what this page asks is about
one promise: **never show stale, partial or guessed state as current, and never change a cluster
without confirmation.** Read this page and [docs/engineering-rules.md](docs/engineering-rules.md)
before you open a pull request.

KubeCortex AI is independent and is not affiliated with Mirantis (Lens) or Freelens.
Everyone taking part follows the [code of conduct](CODE_OF_CONDUCT.md). To report a security
problem, see [SECURITY.md](SECURITY.md); do not open a public issue. Questions and other help are
covered in [SUPPORT.md](SUPPORT.md), and decisions in [GOVERNANCE.md](GOVERNANCE.md).

## Development setup

1. Install [rustup](https://rustup.rs). The first build installs the toolchain pinned in
   `rust-toolchain.toml` (Rust 1.100, with `rustfmt` and `clippy`).
2. Install the Linux, macOS or Windows build prerequisites listed in the
   [README](README.md#install-and-build).
3. Clone the repository and run the app on fictional clusters:

   ```bash
   git clone https://github.com/DevanshChoubey/lensAI
   cd lensAI
   cargo run -p kubecortex-app -- --demo
   ```

4. Install the two test tools the gates use:

   ```bash
   cargo install cargo-nextest --locked
   cargo install cargo-deny --locked
   ```

Most tests run on recorded fixtures and need no cluster. The live-cluster suite in `e2e/` is its own
cargo workspace, excluded from the main one. It needs Docker, `kind`, `kubectl` and `helm`, builds a
throwaway kind cluster with fictional objects, and refuses to touch any other kubeconfig or context.
Run it with `e2e/run.sh`. In CI it is the manual `e2e` workflow.

## The gates

Run these before you open a pull request. CI runs the same checks, so a pull request that passes
them locally should pass CI.

```bash
cargo fmt --all --check
cargo clippy --all-targets --all-features -- -D warnings
cargo nextest run --workspace --all-features
cargo deny check
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
```

Paste the summary line of each gate into the pull request. UI changes also need a comparison with
`design/mock/index.html`, and any difference you leave is listed in the pull request.

## Continuous integration

Every pull request runs the CI workflow on four platforms: `ubuntu-latest` (x86_64),
`ubuntu-24.04-arm` (aarch64 Linux), `windows-latest` and `macos-latest`. The **required checks**
for merging are:

- `lint`: `cargo fmt --all --check`, clippy with `-D warnings`, and rustdoc with `-D warnings`;
- `deny`: `cargo deny check`;
- `headless-check`: no headless crate depends on a UI crate, and only the backend facade imports
  the backend crates;
- `test (ubuntu-latest)`, `test (ubuntu-24.04-arm)`, `test (windows-latest)` and
  `test (macos-latest)`: `cargo nextest run --workspace --all-features` and the doc tests;
- `dco`: every commit carries a sign-off (see below).

CI is the gate. A failing check blocks merge, and the fix goes in the same pull request. The
coverage job reports line coverage on Linux; it is not a required check yet.

## Branches, pull requests and `main`

- `main` is protected. Every change goes in through a pull request, and the required checks above
  must pass before it can merge.
- One topic per pull request. Link the issue it fixes, for example "Fixes #123".
- Use the pull request template. It asks for the behaviour source, the safety checks, the design
  comparison, the tests and the gate output.
- Keep a change small: rule F1 asks for one concern per change, ideally under 400 changed lines
  excluding snapshots.

## Developer Certificate of Origin (sign-off)

KubeCortex AI accepts contributions under the [Developer Certificate of Origin](https://developercertificate.org/).
Sign off every commit with `git commit -s`. The line it adds, `Signed-off-by: Your Name <you@example.com>`,
uses the `user.name` and `user.email` from your git configuration. The `dco` check fails a pull
request if any non-merge commit lacks that line.

```bash
git commit -s --amend                  # the last commit
git rebase --signoff origin/main       # every commit on your branch
```

Contributions are licensed under the licence of the crates they touch (see
[LICENSING.md](LICENSING.md)).

## The rules that matter most

- **A value with its freshness, `Unsupported { reason }`, or an error.** "Forbidden" is not an
  empty list. No `_ =>` arms over the domain enums.
- **Destructive actions are confirmed**, naming context, namespace, kind, name and effect, in the
  UI, CLI and MCP alike. Production contexts change only through a pull request (rule A11).
- **The UI never derives cluster state**; `kubecortex-api` returns every status and count.
- **The UI thread never blocks.** Streams are bounded and cancellable.
- **Tokens, keys and `Secret` values never reach logs**, crash reports or the assistant.
- **Clean room for design:** no code, artwork or screenshots from Lens, Freelens or other
  Kubernetes desktop apps. The mock in `design/mock/` is the design contract.

## Test rules

These come from section E of [docs/engineering-rules.md](docs/engineering-rules.md).

- **Tests first.** A bug fix or feature starts with a test that fails without the change. Show the
  failure on an assertion in the pull request.
- **Provenance on every expected value.** Each expected value has a `// provenance:` comment:
  - `observed`: recorded from a real API server, with the distribution, Kubernetes version and
    date, and stored as a fixture under `fixtures/`; or
  - `derived`: worked out from the Kubernetes API reference, a KEP or the official docs, with the
    URL and the date read, and the reasoning written in the test.

  Never copy our own output into an expected value. A case without provenance is `pending`, and
  the feature it covers counts as unverified.
- **Never delete, ignore or loosen a test to get green.** No `#[ignore]`, and no rewriting an
  expected value to match the code. If an expected value is wrong, fix it in a separate change that
  explains the new provenance.
- **Hermetic tests.** No network, no live cluster (except the `kind` job), no wall clock (inject
  the `Clock`), and no machine-specific paths.
- **Fictional data only.** Use `example.com`, `10.0.0.0/8` and made-up names. Never a real cluster
  name, hostname, ARN, account id, IP address, token or certificate.
- **Snapshot changes need a reason** in the commit message.

## Code rules

- Library crates do not panic on any input: no `unwrap`, `expect`, `panic!`, `unreachable!`,
  `todo!` or `unimplemented!`, and no `unsafe`. Tests may use them.
- Errors are typed per crate with `thiserror`. A user-facing error says what failed, where, and
  what the user can do.
- Public items in library crates are documented.
- Every `#[allow(...)]` has a `reason = "..."`. Prefer `#[expect(...)]`.
- Headless crates never depend on egui, eframe, wgpu, winit or any other UI crate.
- Only `kubecortex-api` imports the backend crates.
- No stubs, `todo!` or commented-out code is merged.

The imported backend crates do not yet meet every one of these rules. Their gaps, and the plan to
close them, are in [docs/plans/imported-backend.md](docs/plans/imported-backend.md).

## Commit messages

Commits explain why, not only what. A change that breaks one of the rules says so in its commit
message, and so does a change that weakens `clippy.toml`, `deny.toml`, `rustfmt.toml`, the workspace
lints or the CI workflow.

## Never attach real cluster data

Do not attach kubeconfigs, tokens, real cluster names, hostnames, ARNs or object dumps to issues or
PRs. Make the smallest example with made-up names (`example.com`, `10.0.0.0/8`).

## Clean room

KubeCortex AI does not use code, artwork, icons or screenshots from Lens, Freelens or other Kubernetes
desktop apps as design input. The working name "Lens" appears in no product icon. Factual
compatibility labels are fine.
