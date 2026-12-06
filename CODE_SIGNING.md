# Code signing policy

## Status

KubeCortex AI's Windows builds are **not code-signed yet**. KubeCortex AI is applying to
[SignPath Foundation](https://signpath.org) for free code signing for open-source projects. Until
the first signed release, Windows SmartScreen warns on the first run, and the release notes say so.
macOS builds are ad-hoc signed only, and Linux packages are not signed.

Every release, signed or not, carries a `SHA256SUMS` file and build provenance attestations, so
you can check that a file was built from this repository by its release workflow:

```bash
gh attestation verify <file> --repo DevanshChoubey/lensAI
```

When signing starts, this section will carry the line "Free code signing provided by
[SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org)",
and so will the release notes.

## What will be signed

- `kubecortex.exe` and `kubecortex-mcp-bridge.exe`, built from the tagged release commit on GitHub-hosted
  runners.
- The Windows installer, `kubecortex-vX.Y.Z-x86_64-pc-windows-msvc-setup.exe`.

The certificate is issued to SignPath Foundation, which is the named publisher. Only programs
built from this repository's own source are signed.

## How a release is signed

1. A `v*` tag builds the release from exactly that commit on GitHub-hosted runners
   ([release workflow](.github/workflows/release.yml)).
2. The release workflow submits the unsigned Windows files to SignPath.
3. A project approver checks the request and approves it in SignPath. Nothing is signed without
   that approval.
4. The signed files are packaged into the installer and the zip, and attached to the GitHub
   release with `SHA256SUMS` and build attestations.

## Team roles

Each member uses multi-factor authentication on GitHub and on SignPath.

- **Authors** (may commit without further review): [Devansh Choubey](https://github.com/DevanshChoubey)
- **Reviewers** (review changes from people outside the project): [Devansh Choubey](https://github.com/DevanshChoubey)
- **Approvers** (approve each signing request): [Devansh Choubey](https://github.com/DevanshChoubey)

How the project is run is described in [GOVERNANCE.md](GOVERNANCE.md).

## Privacy

KubeCortex AI has no telemetry. What it sends over the network, and to whom, is described in the
[privacy policy](PRIVACY.md).

## Reporting a problem

Report a security problem in a release, signed or not, privately as described in
[SECURITY.md](SECURITY.md). Do not open a public issue for it.
