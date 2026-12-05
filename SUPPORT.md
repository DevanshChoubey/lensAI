# Support

KubeCortex AI is pre-1.0 and has no releases yet. It is maintained by a single maintainer, so replies can
take time. Read the [README](README.md) first: its status table says what is built, what is only an
engine, and what is planned.

## Where to go

| You want to | Go to |
| :--- | :--- |
| Report a bug: a crash, a wrong or stale status, a screen that does not work, a build or install failure | [Open a bug report](https://github.com/DevanshChoubey/lensAI/issues/new?template=bug.yml) |
| Ask for a feature or a change of behaviour | [Open a feature request](https://github.com/DevanshChoubey/lensAI/issues/new?template=feature.yml) |
| Ask a question about using KubeCortex AI | Open a feature request and start the title with "Question:". Discussions are not enabled on this repository |
| Report a security vulnerability | Use private vulnerability reporting, as described in [SECURITY.md](SECURITY.md). Do not open a public issue |
| Contribute a change | [CONTRIBUTING.md](CONTRIBUTING.md) |

Blank issues are disabled, so start from one of the templates. Search the existing issues first;
someone may have reported the same thing.

## What to include

- The KubeCortex AI version or commit, your platform (for example Ubuntu 26.04 x86_64, macOS 16 arm64 or
  Windows 11), and the Kubernetes distribution and version of the cluster.
- The steps you took, from opening a context, and what you expected.
- The error text or log, with anything private removed.

**Never attach a kubeconfig, a token, a real cluster name, a hostname, an ARN or an object dump.**
Make the smallest example with fictional names such as `example.com` and `10.0.0.0/8`.

A state shown as live when it was stale, or a change made without confirmation, is the most serious
kind of bug here. Say which screen it was, and what you expected to happen.

## What is not supported

- Releases and packages: none exist yet. Build from source as described in the README.
- Managed clusters (EKS, GKE, AKS) are not verified yet. The e2e suite runs on kind.
- Web and in-cluster mode are not built.
