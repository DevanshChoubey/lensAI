# Final app icon

The chosen design (2026-12-05) is a ship's helm seen through an open lens, in white on blue: Kubernetes,
looked at closely. At 16 and 24 px the helm is only its spokes and the strokes are thicker. The helm is an
original drawing with six spokes and does not copy the Kubernetes logo. The reasoning is in `../IDEAS.md` under
"Kubernetes round".

## Which file is used where

| File | Used for |
| --- | --- |
| `kubecortex.svg` | The master, used at 32 px and up. Also `hicolor/scalable/apps/kubecortex.svg`. |
| `kubecortex-small.svg` | The simplified version, used at 16 and 24 px only. |
| `kubecortex-mono.svg` | One-colour master (`currentColor`), for 32 px and up: symbolic icons, tray, print. |
| `kubecortex-small-mono.svg` | One-colour simplified version, for 16 and 24 px. |
| `png/kubecortex-<size>.png` | Renders at 16, 24, 32, 48, 64, 128, 256 and 512 px. 16 and 24 come from `kubecortex-small.svg`; the rest come from `kubecortex.svg`. |
| `hicolor/<size>x<size>/apps/kubecortex.png` | The same PNGs in the freedesktop icon-theme layout. |
| `crates/kubecortex-app/assets/icon/kubecortex-256.png` | A copy of `png/kubecortex-256.png`. `crates/kubecortex-app/src/main.rs` builds it into the binary as the window icon. |

## Regenerating

After editing either SVG, run:

```sh
python3 -I design/icon/tools/render_final.py
cp design/icon/final/png/kubecortex-256.png crates/kubecortex-app/assets/icon/kubecortex-256.png
```

The script needs `google-chrome` and Pillow.

## Desktop entry (Linux)

Copy the theme tree into your user icon directory:

```sh
cp -r design/icon/final/hicolor ~/.local/share/icons/
gtk-update-icon-cache ~/.local/share/icons/hicolor 2>/dev/null || true
```

The `.desktop` file then references the icon as `Icon=kubecortex`.

The file name follows the working name. When the project is renamed, rename `kubecortex.png` and
`kubecortex.svg` in this tree and change the `Icon=` line to match.
