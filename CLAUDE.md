# KubeCortex AI

Open-source, local-first Kubernetes desktop app in Rust + egui. The Kubernetes backend crates
(`kubecortex-kube`, `kubecortex-registry`, `kubecortex-streams` and the rest) were imported once from an MIT-licensed
project at rev e46211d and are ours now; they keep LICENSE-MIT and are not yet on
`[workspace.lints]` (gaps: `docs/plans/imported-backend.md`). `kubecortex-api` is the facade the app,
CLI and MCP use.
Mock: `design/mock/index.html` (notes: `design/mock/NOTES.md`).

## Rules (full text: `docs/engineering-rules.md`; read it before writing code)

- **Never show stale, partial or guessed state as current.** Value with freshness,
  `Unsupported { reason }`, or a typed error. RBAC-forbidden is not an empty list. No `_ =>` arms
  over domain enums.
- **Never change a cluster without confirmation.** Destructive actions name context, namespace,
  kind, name and effect, in the UI, CLI and MCP alike. Confirmations bind to that context.
- **Expected values need provenance:** `observed` (recorded API server: distribution, version,
  date) or `derived` (Kubernetes API reference/KEP/docs URL + date). Never copy our own output.
- **Never delete, ignore or loosen a test to get green.** Bug fixes start with a failing test.
- Library crates: no `unwrap`/`expect`/`panic!`/`todo!`, no `unsafe`, `thiserror` errors,
  documented public items. Headless crates never depend on UI crates. The app imports only
  `kubecortex-api` and `kubecortex-core`; only `kubecortex-api` imports the backend crates.
- The UI thread never blocks; streams are bounded, cancellable, and drop loudly.
- Secrets and tokens never reach logs. Network only to clusters the user opened.
- Gates: `cargo fmt --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`,
  `cargo nextest run --workspace`, `cargo deny check`, `RUSTDOCFLAGS="-D warnings" cargo doc
  --workspace --no-deps`. They run in CI on the pull request (Linux, Windows, macOS); locally run
  only `cargo fmt`, `cargo check` and the tests you are writing.
- main is protected: every change is a pull request; every commit carries `Signed-off-by`
  (`git commit -s`).
- AI proposes, backend computes, human confirms.
- Clean room for design: no Lens/Freelens code, artwork or screenshots.
