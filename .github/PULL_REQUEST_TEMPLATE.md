## What this changes

<!-- One topic per PR. Link the related issue, for example "Fixes #123". -->

## Behaviour source

<!-- Kubernetes behaviour follows the API reference, KEPs or official docs, or a recorded API server. -->

- [ ] The behaviour follows a public source, cited in the code or test (URL and the date read).
- [ ] Or: it is checked against a recorded API-server fixture (distribution, version, date).

## Safety

- [ ] Any new cluster-changing action has an `ActionRisk`, and destructive ones go through the confirmation gate.
- [ ] Nothing new is done on the UI thread; new streams are bounded and cancellable.
- [ ] No token, key or `Secret` value can reach a log.

## Design

- [ ] Not a UI change.
- [ ] Or: the screen matches its approved mock state in `design/mock/index.html`; screenshot of
      screen and mock side by side attached, and any difference left is listed.

## Tests

- [ ] The change starts with a failing test, and I saw it fail on an assertion before the fix.
- [ ] Every new expected value has a `// provenance:` comment.
- [ ] No existing test was deleted, ignored or loosened.

## Gates

<!-- Paste the summary lines. -->

- [ ] `cargo fmt --all --check`
- [ ] `cargo clippy --all-targets --all-features -- -D warnings`
- [ ] `cargo nextest run --workspace --all-features`
- [ ] `cargo deny check`
- [ ] `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps`
- [ ] CI is green on all four platforms (the required checks in CONTRIBUTING.md)

## Changelog

- [ ] `CHANGELOG.md` has an entry under Unreleased, or this change is not visible to users.

## Licensing

- [ ] I agree to license this contribution under the licence of the crates it touches (see
      `LICENSING.md`), and I sign off my commits (Developer Certificate of Origin).
