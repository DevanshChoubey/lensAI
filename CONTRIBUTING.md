# Contributing to lens-oss

Thank you for helping. lens-oss acts on people's clusters, so most of what this page asks is about
one promise: **never show stale, partial or guessed state as current, and never change a cluster
without confirmation.** Read this page and [docs/engineering-rules.md](docs/engineering-rules.md)
before you open a pull request.

lens-oss is independent and is not affiliated with Mirantis (Lens), Freelens or srelens.
Everyone taking part follows the [code of conduct](CODE_OF_CONDUCT.md). To report a security
problem, see [SECURITY.md](SECURITY.md); do not open a public issue.

## The rules that matter most

- **A value with its freshness, `Unsupported { reason }`, or an error.** "Forbidden" is not an
  empty list. No `_ =>` arms over the domain enums.
- **Destructive actions are confirmed**, naming context, namespace, kind, name and effect, in the
  UI, CLI and MCP alike.
- **Expected values need provenance.** Each one in a test carries a `// provenance:` comment:
  `observed` (a recorded API server: distribution, version, date) or `derived` (the Kubernetes
  docs or API reference, URL and date read). Never copy our own output into an expected value.
- **Tests first.** A fix or feature starts with a failing test.
- **Never delete, ignore or loosen a test** to get green.
- **The UI never derives cluster state**; `lens-api` returns every status and count.
- **Clean room for design:** no code, artwork or screenshots from Lens, Freelens or other
  Kubernetes desktop apps. The mock in `design/mock/` is the design contract.
- Library crates: no `unwrap`, `expect`, `panic!` or `unsafe`; typed errors with `thiserror`;
  documented public items.

## Before you open a pull request

Run the same gates CI runs, and paste the summary lines in the PR:

```bash
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo nextest run --workspace
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps
cargo deny check
```

- UI changes: compare against `design/mock/index.html` and note any difference you leave.
- One topic per PR.

### The live-cluster suite (optional)

`e2e/` is its own cargo workspace and is not part of the gates above. It needs Docker, `kind`,
`kubectl` and `helm`, builds a throwaway kind cluster with fictional objects, and refuses to touch
any other kubeconfig or context. Run it with `e2e/run.sh`. In CI it is the manual `e2e` workflow.

## Never attach real cluster data

Do not attach kubeconfigs, tokens, real cluster names, hostnames, ARNs or object dumps to issues or
PRs. Make the smallest example with made-up names (`example.com`, `10.0.0.0/8`).

## Licensing and sign-off

Contributions are licensed under the licence of the crates they touch (see `LICENSING.md`).
Sign off each commit (`git commit -s`) to certify the
[Developer Certificate of Origin](https://developercertificate.org/). CI's `dco` job fails a pull
request if any non-merge commit lacks a `Signed-off-by:` line.

```bash
git commit -s --amend                  # the last commit
git rebase --signoff origin/main       # every commit on your branch
```
