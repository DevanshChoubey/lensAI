# Licensing

- `kubecortex-core`: MIT OR Apache-2.0 (`LICENSE-MIT`, `LICENSE-APACHE`), so other projects can reuse
  the shared types.
- The Kubernetes backend crates `kubecortex-agent-cli`, `kubecortex-capability`, `kubecortex-capability-mcp`,
  `kubecortex-kube`, `kubecortex-llm`, `kubecortex-plugin-host`, `kubecortex-registry`, `kubecortex-sidecar-protocol` and
  `kubecortex-streams`: MIT (each crate's `LICENSE-MIT`). They started from MIT-licensed code, imported
  at rev `e46211d` on 2026-11-30, and have been developed here since. Each crate's `LICENSE-MIT`
  keeps the copyright notice, which must stay (rule G3). The data files in `testdata/backend/` come
  from the same rev, also MIT.
- Every other crate and the binaries: AGPL-3.0-or-later (`LICENSE-AGPL`).
- The KubeCortex AI icon and its design files in `design/icon/` are original work under the same licence
  as `kubecortex-app` (AGPL-3.0-or-later), which embeds them. See `NOTICE`.
- Contributions are accepted under the Developer Certificate of Origin (sign-off).
- Fonts: Geist and Geist Mono are embedded in `kubecortex-app` under the SIL Open Font License 1.1
  (`crates/kubecortex-app/assets/fonts/OFL.txt`, credited in `NOTICE`). Phosphor icons (MIT) come in
  through the `egui-phosphor` crate.
