#!/usr/bin/env python3
"""Render every concept SVG at each app-icon size with headless Chrome, then build the contact sheet.

Usage: python3 -I design/icon/tools/render.py [abstract|twin ...]   (default: both sets)
Paths are resolved from this file, so it runs from anywhere.
Needs: google-chrome and Pillow. Installs nothing, fetches nothing.
"""
import pathlib, re, subprocess, sys, tempfile
from PIL import Image, ImageDraw, ImageFont

ROOT = pathlib.Path(__file__).resolve().parent.parent
CON, OUT = ROOT / "concepts", ROOT / "renders"
SIZES = [512, 128, 48, 32, 24, 16]
NAMES = {"confirm": "Confirm", "twin": "Twin", "prompt": "Prompt", "tab": "Context tab",
         "bars": "Honest bars", "bridge": "Bridge",
         "mirror": "Mirror", "pixel": "Pixel twin", "split": "Split", "headset": "On call",
         "twinhuman": "Twin + person", "reflection": "Reflection",
         "sre-side": "A. Side by side", "sre-overlap": "B. Overlap", "sre-pair": "C. Pair",
         "sre-heavy": "D. Heavy overlap"}
SMALL = (16, 24)  # sizes that use <slug>-small.svg / <slug>-small-mono.svg when those exist
# set name -> (concept order, contact sheet file)
SETS = {"abstract": (["twin", "confirm", "bridge", "bars", "prompt", "tab"], "contact-sheet.png"),
        "twin": (["mirror", "pixel", "headset", "twinhuman", "split", "reflection"], "contact-sheet-twin.png"),
        "final": (["sre-side", "sre-overlap", "sre-pair", "sre-heavy"], "contact-sheet-final.png")}
LIGHT, DARK = (242, 243, 245), (24, 26, 30)


VARIANTS = [("", "#000"), ("-mono", "#0F1419"), ("-mono-white", "#FFFFFF")]
ROW, PAD = 560, 24  # each (concept, variant) gets one row; sizes sit side by side


def render_concept(s: str) -> None:
    """Lay one concept's three variants out on one page, screenshot it once, then crop each icon.

    Headless Chrome's viewport is shorter than --window-size (window decoration is subtracted),
    so tiny windows crop the icon; a page with a generous bottom margin avoids that. Very tall
    pages (all concepts at once) came back with wrong pixels, so each concept gets its own page.
    """
    jobs, parts, y = [], [], PAD
    for suffix, color in VARIANTS:
        mono = "-mono" if suffix else ""
        body_big = (CON / f"{s}{mono}.svg").read_text()
        small = CON / f"{s}-small{mono}.svg"
        x = PAD
        for z in SIZES:
            body = small.read_text() if z in SMALL and small.exists() else body_big
            # Inline SVGs share one document, so give each copy its own ids.
            n = len(jobs)
            body_n = re.sub(r'id="([\w-]+)"', rf'id="\1-{n}"', body)
            body_n = re.sub(r'url\(#([\w-]+)\)', rf'url(#\1-{n})', body_n)
            body_n = body_n.replace('width="512" height="512"', f'width="{z}" height="{z}"', 1)
            parts.append(f'<div style="position:absolute;left:{x}px;top:{y}px;width:{z}px;height:{z}px;'
                         f'color:{color}">{body_n}</div>')
            jobs.append((OUT / s / f"{s}{suffix}-{z}.png", x, y, z))
            x += z + PAD
        y += ROW
    width, height = sum(SIZES) + PAD * (len(SIZES) + 1), y + 400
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
        for png, x, y0, z in jobs:
            png.parent.mkdir(parents=True, exist_ok=True)
            big.crop((x, y0, x + z, y0 + z)).save(png)


def main() -> None:
    for name in sys.argv[1:] or list(SETS):
        order, out = SETS[name]
        slugs = [s for s in order if (CON / f"{s}.svg").exists()]
        for s in slugs:
            render_concept(s)
        sheet(slugs, out)


SHOW512 = 256  # the 512 render is shown at half size on the sheet; full renders are in renders/


def shown(w: int) -> int:
    return SHOW512 if w == 512 else w


def strip(slugs, bg, fg, mono_variant, title):
    pad, label_w, gap, head = 24, 150, 28, 64
    cols = [(z, "") for z in SIZES] + [(32, mono_variant), (16, mono_variant)]
    row_h = SHOW512 + 2 * pad
    width = label_w + sum(shown(w) for w, _ in cols) + gap * (len(cols) + 1) + 40
    height = head + row_h * len(slugs) + pad
    im = Image.new("RGB", (width, height), bg)
    d = ImageDraw.Draw(im)
    font = ImageFont.load_default(size=16)
    small = ImageFont.load_default(size=12)
    d.text((pad, 14), title, fill=fg, font=font)
    x = label_w + gap
    for w, var in cols:
        lab = (f"mono {w}" if var else f"{w}px") + (" (shown at 1/2)" if w == 512 else "")
        d.text((x, 42), lab, fill=fg, font=small)
        x += shown(w) + gap
    for r, s in enumerate(slugs):
        y0 = head + r * row_h
        d.text((pad, y0 + row_h // 2 - 9), NAMES[s], fill=fg, font=font)
        x = label_w + gap
        for w, var in cols:
            p = OUT / s / (f"{s}-{var}-{w}.png" if var else f"{s}-{w}.png")
            ic = Image.open(p).convert("RGBA")
            if w == 512:
                ic = ic.resize((SHOW512, SHOW512), Image.LANCZOS)
            im.paste(ic, (x, y0 + (row_h - shown(w)) // 2), ic)
            x += shown(w) + gap
    return im


def sheet(slugs, out: str) -> None:
    a = strip(slugs, LIGHT, (15, 20, 25), "mono", "Light desktop: colour icon at every size, then the one-colour version")
    b = strip(slugs, DARK, (232, 235, 239), "mono-white", "Dark desktop: same renders; one-colour version in white")
    im = Image.new("RGB", (a.width + b.width, max(a.height, b.height)), LIGHT)
    im.paste(a, (0, 0))
    im.paste(b, (a.width, 0))
    im.save(ROOT / out)


if __name__ == "__main__":
    main()
