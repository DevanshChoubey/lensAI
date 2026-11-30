# Licensing

- `lensai-core`: MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`), so other projects can reuse
  the shared types.
- The Kubernetes backend crates `lensai-agent-cli`, `lensai-capability`, `lensai-capability-mcp`,
  `lensai-kube`, `lensai-llm`, `lensai-plugin-host`, `lensai-registry`, `lensai-sidecar-protocol` and
  `lensai-streams`: MIT (each crate's `LICENSE-MIT`). They started from the MIT code of srelens
  (https://github.com/srelens/srelens) at rev `e46211d`, imported on 2026-11-30, and are developed
  here since. srelens's copyright notice is kept in each crate's `LICENSE-MIT` and in `NOTICE`,
  and must stay (rule G3). The data files in `testdata/backend/` come from the same rev, also MIT.
- Every other crate and the binaries: AGPL-3.0-or-later (`LICENSE-AGPL`).
- The lensAI icon and its design files in `design/icon/` are original work under the same licence
  as `lensai-app` (AGPL-3.0-or-later), which embeds them. See `NOTICE`.
- Contributions are accepted under the Developer Certificate of Origin (sign-off).
- Fonts: Geist and Geist Mono are embedded in `lensai-app` under the SIL Open Font License 1.1
  (`crates/lensai-app/assets/fonts/OFL.txt`, credited in `NOTICE`). Phosphor icons (MIT) come in
  through the `egui-phosphor` crate.
