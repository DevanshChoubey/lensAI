#!/usr/bin/env python3
"""Render the chosen icon into design/icon/final/: PNGs per size and a hicolor tree.

Usage: python3 -I design/icon/tools/render_final.py
Sizes 16 and 24 use kubecortex-small.svg; 32 and up use kubecortex.svg. Needs google-chrome and Pillow.
"""
import pathlib, re, shutil, subprocess, tempfile
from PIL import Image

FINAL = pathlib.Path(__file__).resolve().parent.parent / "final"
SIZES = [16, 24, 32, 48, 64, 128, 256, 512]
SMALL = (16, 24)
PAD = 24


def main() -> None:
    parts, jobs, x = [], [], PAD
    for n, z in enumerate(SIZES):
        src = FINAL / ("kubecortex-small.svg" if z in SMALL else "kubecortex.svg")
        body = src.read_text()
        body = re.sub(r'id="([\w-]+)"', rf'id="\1-{n}"', body)
        body = re.sub(r'url\(#([\w-]+)\)', rf'url(#\1-{n})', body)
        body = body.replace('width="512" height="512"', f'width="{z}" height="{z}"', 1)
        parts.append(f'<div style="position:absolute;left:{x}px;top:{PAD}px;width:{z}px;height:{z}px">{body}</div>')
        jobs.append((z, x))
        x += z + PAD
    width, height = x, 512 + 2 * PAD + 400
    html = ("<!doctype html><html><head><style>html,body{margin:0;background:transparent}svg{display:block}</style>"
            f'</head><body style="position:relative;width:{width}px;height:{height}px">' + "".join(parts) + "</body></html>")
    with tempfile.TemporaryDirectory() as tmp:
        page, shot = pathlib.Path(tmp) / "page.html", pathlib.Path(tmp) / "page.png"
        page.write_text(html)
        subprocess.run(["google-chrome", "--headless=new", "--disable-gpu", "--hide-scrollbars",
                        "--force-device-scale-factor=1", "--default-background-color=00000000",
                        f"--window-size={width},{height}", f"--screenshot={shot}", f"file://{page}"],
                       check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        big = Image.open(shot).convert("RGBA")
    for z, x0 in jobs:
        png = FINAL / "png" / f"kubecortex-{z}.png"
        png.parent.mkdir(parents=True, exist_ok=True)
        big.crop((x0, PAD, x0 + z, PAD + z)).save(png)
        dest = FINAL / "hicolor" / f"{z}x{z}" / "apps" / "kubecortex.png"
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(png, dest)
    scal = FINAL / "hicolor" / "scalable" / "apps" / "kubecortex.svg"
    scal.parent.mkdir(parents=True, exist_ok=True)
    shutil.copyfile(FINAL / "kubecortex.svg", scal)


if __name__ == "__main__":
    main()
