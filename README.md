# lens-oss (working name)

A local-first Kubernetes desktop app, written in Rust with [egui](https://github.com/emilk/egui).

- **Backend:** the Rust crates of [srelens](https://github.com/srelens/srelens) (MIT), pinned to
  one commit. They talk straight to your API servers with your own kubeconfig.
- **This repo:** the egui app (`lens-app`), the facade between app and backend (`lens-api`), and
  shared types (`lens-core`).
- **Design:** `design/mock/index.html` is the central mock and the design contract. Open it in
  a browser from disk; `design/mock/NOTES.md` lists the screens and keys.

Status: Wave 0, skeleton only. Private while the design settles.

## Build

```bash
cargo build
cargo run -p lens-app
```

On Linux the egui window needs the usual X11/Wayland development libraries. The Rust version is
pinned in `rust-toolchain.toml`.

## Rules

Read [docs/engineering-rules.md](docs/engineering-rules.md) before writing code. The short form is
in [CLAUDE.md](CLAUDE.md). The one promise: never show stale, partial or guessed cluster state as
current, and never change a cluster without the user's confirmation.

## Licence

`lens-core` is MIT OR Apache-2.0; everything else is AGPL-3.0-or-later. See
[LICENSING.md](LICENSING.md) and [NOTICE](NOTICE).
