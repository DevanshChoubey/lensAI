# Privacy policy

KubeCortex AI is a desktop app that runs on your computer. It has no account and no cloud service of its
own, and it collects no telemetry, analytics or crash reports. The project receives nothing from
your copy of KubeCortex AI.

## What KubeCortex AI sends, and where

KubeCortex AI uses the network only for the following, and only when you cause it:

- **Your clusters.** It reads your kubeconfig and talks to the Kubernetes API servers of the
  contexts you open, through the auth plugins your kubeconfig names. Starting the app contacts no
  cluster until you open a context.
- **The AI assistant, if you turn it on.** When you press a button that asks the assistant, your
  question and the cluster details the assistant is given are sent to the AI provider you
  configured (for example Anthropic or OpenAI), with your own API key. Secret values, tokens and
  client keys are never sent. The provider handles that data under its own privacy policy.
- **Helm repositories you use.** Installing or upgrading a chart fetches it from the repository
  you chose.
- **A metrics address you enter.** If you set a context's metrics source to an External URL, it
  reads metrics from that address, with the credentials you chose for it (kept in your operating
  system's keychain). The Offline switch stops it.
- **The update check, if you turn it on.** It is off by default. With Settings > Updates set to
  Weekly, once a week (and once when you turn it on) KubeCortex AI asks GitHub for the latest
  release of this project, at `api.github.com/repos/DevanshChoubey/lensAI/releases/latest`. The
  request is a plain read: it carries no version, machine or cluster detail, and nothing is
  downloaded. A newer version is shown with a link. The Offline switch stops it. GitHub handles
  the request under its own privacy policy.

KubeCortex AI does not contact any server run by the project.

## What KubeCortex AI stores

Settings, the audit log of actions it took, and its caches stay on your computer, in your user
profile. The AI assistant's API key is kept in your operating system's keychain. Nothing is
uploaded.

## Your controls

- Leave the AI assistant off, or remove its API key, and no request goes to an AI provider.
- Close a context to stop its cluster requests.
- Uninstall: on Windows through Settings → Apps, on macOS by deleting the app, on Linux through
  your package manager. Your settings folder and keychain entries can then be deleted by hand.

## Contact

Ask about privacy in a [GitHub issue](https://github.com/DevanshChoubey/lensAI/issues), or report a
security problem privately as described in [SECURITY.md](SECURITY.md).
