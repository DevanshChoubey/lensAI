# Licensing

- `lensai-core`: MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`), so other projects can reuse
  the shared types.
- Every other crate and the binaries: AGPL-3.0-or-later (`LICENSE-AGPL`).
- The Kubernetes backend is srelens (https://github.com/srelens/srelens), MIT licensed, used as a
  pinned git dependency. Its copyright notice is in `NOTICE`. Code copied from srelens into this
  repo keeps its MIT header (rule G3).
- Contributions are accepted under the Developer Certificate of Origin (sign-off).
- Fonts: Geist and Geist Mono are embedded in `lensai-app` under the SIL Open Font License 1.1
  (`crates/lensai-app/assets/fonts/OFL.txt`, credited in `NOTICE`). Phosphor icons (MIT) come in
  through the `egui-phosphor` crate.
