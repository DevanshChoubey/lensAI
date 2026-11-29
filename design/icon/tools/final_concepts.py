# Writes the final-round SVGs (concepts/sre-*.svg). Geometry is hand-set numbers; this only avoids retyping shared parts.
# Usage: python3 -I design/icon/tools/final_concepts.py
import pathlib
C = pathlib.Path(__file__).resolve().parent.parent / "concepts"
G = '<defs><linearGradient id="g" gradientUnits="userSpaceOnUse" x1="0" y1="16" x2="0" y2="496"><stop offset="0" stop-color="#C42C7B"/><stop offset="1" stop-color="#9C1D5F"/></linearGradient></defs>'
BASE = '<rect x="16" y="16" width="480" height="480" rx="112" fill="url(#g)"/>\n  <rect x="22" y="22" width="468" height="468" rx="106" fill="none" stroke="#E0569C" stroke-width="12"/>'
TILE = '<rect x="16" y="16" width="480" height="480" rx="112" fill="currentColor" mask="url(#m)"/>'
INK, W, PALE = "#151A21", "#FFFFFF", "#F6B8D8"

def bust(cx, hy, r, w, top, h, bottom):
    """Solid head-and-shoulders: head circle plus a half-ellipse shoulder block."""
    return (f'<circle cx="{cx}" cy="{hy}" r="{r}"/>'
            f'<path d="M{cx-w} {bottom} V{top+h} A{w} {h} 0 0 1 {cx+w} {top+h} V{bottom} Z"/>')

def headset(cx, hy, r, sw, cup_w, cup_h, mic=False):
    band = f'<path d="M{cx-r} {hy} A{r} {r} 0 0 1 {cx+r} {hy}" fill="none" stroke-width="{sw}"/>'
    cups = (f'<rect x="{cx-r-cup_w//2}" y="{hy-cup_h//3}" width="{cup_w}" height="{cup_h}" rx="{cup_w//2-2}" stroke="none"/>'
            f'<rect x="{cx+r-cup_w//2}" y="{hy-cup_h//3}" width="{cup_w}" height="{cup_h}" rx="{cup_w//2-2}" stroke="none"/>') if cup_w else ""
    m = (f'<path d="M{cx+r} {hy+cup_h*2//3} Q{cx+r} {hy+cup_h+24} {cx+18} {hy+cup_h+24}" fill="none" stroke-width="14" stroke-linecap="round"/>') if mic else ""
    return band + cups + m

def svg(comment, body):
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512" width="512" height="512">\n  <!-- {comment} -->\n  {body}\n</svg>\n'

def write(slug, comment, colour, mono):
    (C / f"{slug}.svg").write_text(svg(comment, G + "\n  " + BASE + "\n  " + colour))
    (C / f"{slug}-mono.svg").write_text(svg(comment + " One colour.", mono + "\n  " + TILE))

def mask(*parts, defs=""):
    return f'<defs>{defs}<mask id="m"><rect width="512" height="512" fill="#fff"/>{"".join(parts)}</mask></defs>'

PULSE_A = '<path d="M306 362 H326 L338 338 L354 384 L366 362 H390" fill="none" stroke-width="16" stroke-linecap="round" stroke-linejoin="round"/>'

# ---------- A: side by side, pulse inside the twin's chest, twin bare-headed ----------
hum_a = bust(176, 214, 56, 76, 304, 60, 404)
hs_a = headset(176, 214, 76, 26, 34, 58, mic=True)
twin_a = '<circle cx="348" cy="214" r="42"/><path d="M286 390 V364 A62 46 0 0 1 410 364 V390 Z"/>'
write("sre-side", "Side by side: the human SRE in a headset; the twin beside them is an outline with the pulse in its chest.",
      f'<g fill="{W}">{hum_a}</g>\n  <g fill="{INK}" stroke="{INK}">{hs_a}</g>\n'
      f'  <g fill="none" stroke="{W}" stroke-width="28" stroke-linejoin="round">{twin_a}</g>\n  <g stroke="{PALE}">{PULSE_A}</g>',
      mask(f'<g fill="#000">{hum_a}</g>',
           f'<g fill="#fff" stroke="#fff">{headset(176, 214, 76, 46, 50, 74)}</g>',
           f'<g fill="#000" stroke="#000">{hs_a}</g>',
           f'<g fill="none" stroke="#000" stroke-width="28" stroke-linejoin="round">{twin_a}</g>',
           f'<g stroke="#000">{PULSE_A}</g>'))

# ---------- B: overlap, twin behind and up-right, bare-headed, no pulse ----------
hum_b = bust(196, 236, 60, 88, 324, 64, 424)
hs_b = headset(196, 236, 82, 28, 36, 60)
twin_b = '<circle cx="330" cy="168" r="46"/><path d="M256 330 V316 A74 52 0 0 1 404 316 V330 Z"/>'
halo_b = f'<g fill="url(#g)" stroke="url(#g)" stroke-width="44" stroke-linejoin="round">{hum_b}{headset(196, 236, 82, 28, 36, 60)}</g>'
write("sre-overlap", "Overlap: the twin, in outline, stands just behind the human SRE, who is solid and in front.",
      f'<g fill="none" stroke="{W}" stroke-width="28" stroke-linejoin="round">{twin_b}</g>\n  {halo_b}\n'
      f'  <g fill="{W}">{hum_b}</g>\n  <g fill="{INK}" stroke="{INK}">{hs_b}</g>',
      mask(f'<g fill="none" stroke="#000" stroke-width="28" stroke-linejoin="round">{twin_b}</g>',
           f'<g fill="#fff" stroke="#fff" stroke-width="44" stroke-linejoin="round">{hum_b}{headset(196, 236, 82, 28, 36, 60)}</g>',
           f'<g fill="#000">{hum_b}</g>',
           f'<g fill="#fff" stroke="#fff">{headset(196, 236, 82, 48, 52, 76)}</g>',
           f'<g fill="#000" stroke="#000">{hs_b}</g>'))

# ---------- C: both wear headsets, pulse between them ----------
hum_c = bust(150, 222, 50, 68, 306, 54, 400)
hs_c = headset(150, 222, 68, 24, 30, 52)
twin_c = '<circle cx="362" cy="222" r="37"/><path d="M306 386 V360 A56 40 0 0 1 418 360 V386 Z"/>'
hs_tc = '<path d="M294 222 A68 68 0 0 1 430 222" fill="none" stroke-width="18"/>'
PULSE_C = '<path d="M226 258 H244 L256 226 L272 292 L284 258 H290" fill="none" stroke-width="18" stroke-linecap="round" stroke-linejoin="round"/>'
write("sre-pair", "Pair: both wear headsets; the pulse runs between the human SRE and the twin.",
      f'<g fill="{W}">{hum_c}</g>\n  <g fill="{INK}" stroke="{INK}">{hs_c}</g>\n'
      f'  <g fill="none" stroke="{W}" stroke-width="24" stroke-linejoin="round">{twin_c}</g>\n  <g stroke="{W}">{hs_tc}</g>\n  <g stroke="{PALE}">{PULSE_C}</g>',
      mask(f'<g fill="#000">{hum_c}</g>',
           f'<g fill="#fff" stroke="#fff">{headset(150, 222, 68, 42, 44, 66)}</g>',
           f'<g fill="#000" stroke="#000">{hs_c}</g>',
           f'<g fill="none" stroke="#000" stroke-width="24" stroke-linejoin="round">{twin_c}</g>',
           f'<g stroke="#000">{hs_tc}{PULSE_C}</g>'))

# ---------- D: overlap, heavy strokes, twin wears a headset too, pulse in the twin's head ----------
hum_d = bust(190, 244, 62, 90, 334, 62, 432)
hs_d = headset(190, 244, 84, 30, 38, 62)
twin_d = '<circle cx="334" cy="176" r="56"/><path d="M252 336 V324 A82 54 0 0 1 416 324 V336 Z"/>'
hs_td = '<path d="M254 176 A80 80 0 0 1 414 176" fill="none" stroke-width="22" stroke-linecap="round"/>'
PULSE_D = '<path d="M306 178 H318 L328 160 L340 196 L350 178 H362" fill="none" stroke-width="14" stroke-linecap="round" stroke-linejoin="round"/>'
halo_d = f'<g fill="url(#g)" stroke="url(#g)" stroke-width="44" stroke-linejoin="round">{hum_d}{headset(190, 244, 84, 30, 38, 62)}</g>'
write("sre-heavy", "Heavy overlap: the twin behind, in a thick outline, wears the same headset, with the pulse in its head.",
      f'<g fill="none" stroke="{W}" stroke-width="34" stroke-linejoin="round">{twin_d}</g>\n  <g stroke="{W}">{hs_td}</g>\n'
      f'  <g stroke="{PALE}">{PULSE_D}</g>\n  {halo_d}\n  <g fill="{W}">{hum_d}</g>\n  <g fill="{INK}" stroke="{INK}">{hs_d}</g>',
      mask(f'<g fill="none" stroke="#000" stroke-width="34" stroke-linejoin="round">{twin_d}</g>',
           f'<g stroke="#000">{hs_td}{PULSE_D}</g>',
           f'<g fill="#fff" stroke="#fff" stroke-width="44" stroke-linejoin="round">{hum_d}{headset(190, 244, 84, 30, 38, 62)}</g>',
           f'<g fill="#000">{hum_d}</g>',
           f'<g fill="#fff" stroke="#fff">{headset(190, 244, 84, 50, 54, 78)}</g>',
           f'<g fill="#000" stroke="#000">{hs_d}</g>'))

# ---------- small (16/24 px) versions: bigger figures, no mic, no pulse, band only ----------
hum_s = bust(168, 204, 64, 88, 300, 72, 420)
band_s = '<path d="M86 210 A82 82 0 0 1 250 210" fill="none" stroke-width="40" stroke-linecap="round"/>'
twin_s = '<circle cx="374" cy="204" r="52"/><path d="M318 404 V372 A56 56 0 0 1 430 372 V404 Z"/>'
for slug in ("sre-side", "sre-pair"):
    write(f"{slug}-small", "16/24 px version: no mic, no pulse, thicker strokes.",
          f'<g fill="{W}">{hum_s}</g>\n  <g stroke="{INK}">{band_s}</g>\n  <g fill="none" stroke="{W}" stroke-width="40" stroke-linejoin="round">{twin_s}</g>',
          mask(f'<g fill="#000">{hum_s}</g>', f'<g stroke="#000">{band_s}</g>',
               f'<g fill="none" stroke="#000" stroke-width="40" stroke-linejoin="round">{twin_s}</g>'))
hum_o = bust(196, 240, 68, 96, 340, 72, 440)
band_o = '<path d="M110 246 A86 86 0 0 1 282 246" fill="none" stroke-width="34" stroke-linecap="round"/>'
twin_o = '<circle cx="340" cy="160" r="54"/><path d="M256 330 V318 A84 56 0 0 1 424 318 V330 Z"/>'
halo_o = f'<g fill="url(#g)" stroke="url(#g)" stroke-width="56" stroke-linejoin="round" stroke-linecap="round">{hum_o}{band_o}</g>'
for slug in ("sre-overlap", "sre-heavy"):
    write(f"{slug}-small", "16/24 px version: no mic, no pulse, thicker strokes.",
          f'<g fill="none" stroke="{W}" stroke-width="38" stroke-linejoin="round">{twin_o}</g>\n  {halo_o}\n  <g fill="{W}">{hum_o}</g>\n  <g stroke="{INK}">{band_o}</g>',
          mask(f'<g fill="none" stroke="#000" stroke-width="38" stroke-linejoin="round">{twin_o}</g>',
               f'<g fill="#fff" stroke="#fff" stroke-width="56" stroke-linejoin="round" stroke-linecap="round">{hum_o}{band_o}</g>',
               f'<g fill="#000">{hum_o}</g>', f'<g stroke="#000">{band_o}</g>'))
print("ok")
