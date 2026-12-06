# Governance

## Maintainers

KubeCortex AI has a single maintainer, [@DevanshChoubey](https://github.com/DevanshChoubey). The maintainer
is the owner of every file in the repository (see `.github/CODEOWNERS`), and the person who merges
changes into `main`.

There is no process yet for adding maintainers. It will be written here when there is more than one.

## How decisions are made

- **Product and rule decisions** are recorded in [docs/plans/decisions.md](docs/plans/decisions.md),
  with the date and who decided. An owner decision is made by the maintainer directly. A delegated
  decision was made by an AI agent working for the maintainer, and the maintainer can reverse it.
- **The engineering rules** are in [docs/engineering-rules.md](docs/engineering-rules.md). They
  apply to every change. A change that weakens a file the tools check (the workspace lints,
  `clippy.toml`, `rustfmt.toml`, `deny.toml` or the CI workflow) needs its reason in the commit
  message and the maintainer's agreement.
- **The product promise** is the first of those rules: never show stale, partial or guessed cluster
  state as current, and never change a cluster without the user's confirmation. Production contexts
  change only through a pull request (rule A11). A decision that loosens either needs a recorded
  owner decision.
- **Changes** go in by pull request. The required CI checks must pass on all four platforms, and
  every commit carries a Developer Certificate of Origin sign-off. Rule F2 asks for a reviewer who
  reads the diff itself rather than the author's summary. With one maintainer, that reviewer is the
  maintainer, or a contributor the maintainer asks.
- **Security reports** are handled as described in [SECURITY.md](SECURITY.md), privately, before any
  public disclosure.

## Scope

KubeCortex AI is a local-first desktop app for Kubernetes. It reads the user's own kubeconfig and talks
only to the clusters the user opens. The status table in the [README](README.md) says what is built,
what is only an engine, and what is planned. Work outside that scope is decided case by case, and
is recorded in `docs/plans/`.

## Releases

There are no releases yet, so no release process is written down. Changes not yet released are
listed under Unreleased in [CHANGELOG.md](CHANGELOG.md).
