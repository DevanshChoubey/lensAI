# Final app icon

The chosen design is "D. Heavy overlap": a solid human SRE in a headset, with their digital twin
standing just behind in outline, wearing the same headset and carrying a pulse. Below 32 px the
icon switches to B's simplified version, which drops the pulse, the microphone and the twin's
headset. The reasoning is in `../IDEAS.md` under "Final round".

## Which file is used where

| File | Used for |
| --- | --- |
| `lens-oss.svg` | The master, used at 32 px and up. Also `hicolor/scalable/apps/lens-oss.svg`. |
| `lens-oss-small.svg` | The simplified version, used at 16 and 24 px only. |
| `lens-oss-mono.svg` | One-colour master (`currentColor`), for 32 px and up: symbolic icons, tray, print. |
| `lens-oss-small-mono.svg` | One-colour simplified version, for 16 and 24 px. |
| `png/lens-oss-<size>.png` | Renders at 16, 24, 32, 48, 64, 128, 256 and 512 px. 16 and 24 come from `lens-oss-small.svg`; the rest come from `lens-oss.svg`. |
| `hicolor/<size>x<size>/apps/lens-oss.png` | The same PNGs in the freedesktop icon-theme layout. |
| `crates/lens-app/assets/icon/lens-oss-256.png` | A copy of `png/lens-oss-256.png`. `crates/lens-app/src/main.rs` builds it into the binary as the window icon. |

## Regenerating

After editing either SVG, run:

```sh
python3 -I design/icon/tools/render_final.py
cp design/icon/final/png/lens-oss-256.png crates/lens-app/assets/icon/lens-oss-256.png
```

The script needs `google-chrome` and Pillow.

## Desktop entry (Linux)

Copy the theme tree into your user icon directory:

```sh
cp -r design/icon/final/hicolor ~/.local/share/icons/
gtk-update-icon-cache ~/.local/share/icons/hicolor 2>/dev/null || true
```

The `.desktop` file then references the icon as `Icon=lens-oss`.

The file name follows the working name. When the project is renamed, rename `lens-oss.png` and
`lens-oss.svg` in this tree and change the `Icon=` line to match.
