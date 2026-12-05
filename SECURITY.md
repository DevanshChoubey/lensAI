# Security policy

## Supported versions

Security fixes go to the `main` branch and to the latest release. Older releases are not patched;
update to the latest one. How releases are built and signed is in [CODE_SIGNING.md](CODE_SIGNING.md).

## What counts as a security issue

KubeCortex AI uses your kubeconfig credentials to act on your clusters, and it reads data that others
control: kubeconfig files, YAML, Helm charts, API responses, logs and terminal output. We treat
these as security issues:

- Input (a kubeconfig, manifest, chart, API response, log line or terminal escape sequence) that
  makes KubeCortex AI run code, write files outside what the user chose, hang, or use unbounded memory.
- A cluster change made without the confirmation the rules require, or a confirmation applied to a
  different context, namespace or object than the one shown.
- Tokens, client keys, exec-credential output, `Secret` data, assistant API keys or Git host
  tokens reaching logs, crash reports, the assistant, or any host other than the one they belong
  to.
- The MCP server, the AI CLI handoff or the assistant changing a cluster without the user's
  confirmation, or the MCP socket accepting a client that does not hold its token.
- A vulnerability in a release artifact or in the release process.

The backend crates (`kubecortex-kube`, `kubecortex-registry` and the others in `crates/`) started from
MIT-licensed code at rev `e46211d` and are maintained here; report problems in them to this project.

## Reporting a vulnerability

Please **do not open a public issue.** Use GitHub's private vulnerability reporting (repository
**Security** tab, then **Report a vulnerability**). Include the smallest input that triggers the
problem (with private data removed), the steps, the version and the platform.

We aim to acknowledge reports within 7 days and to agree on a disclosure date with the reporter.
