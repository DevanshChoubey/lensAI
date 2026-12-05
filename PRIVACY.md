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
- **A Git host, when you open a pull request.** A change to a protected context ends in a pull
  request draft against the Git repository that owns the object. Requests for it go to that
  repository's host (for example GitHub) with your own credentials.
- **Helm repositories you use.** Installing or upgrading a chart fetches it from the repository
  you chose.

There is no update check. KubeCortex AI does not contact any server run by the project.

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
