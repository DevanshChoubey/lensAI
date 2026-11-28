# lens-oss (working name)

Open-source, local-first Kubernetes desktop app in Rust + egui. The backend is srelens's Rust
crates (MIT, pinned git dependency); this repo adds the egui app and the `lens-api` facade.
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
  documented public items. Headless crates never depend on UI crates. Only `lens-api` imports
  `srelens_*`.
- The UI thread never blocks; streams are bounded, cancellable, and drop loudly.
- Secrets and tokens never reach logs. Network only to clusters the user opened.
- Gates: `cargo fmt --check`, `cargo clippy --workspace --all-targets --all-features -- -D warnings`,
  `cargo nextest run --workspace`, `cargo deny check`.
- AI proposes, backend computes, human confirms.
- Clean room for design: no Lens/Freelens code, artwork or screenshots.
