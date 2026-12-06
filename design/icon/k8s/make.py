"""Draws the Kubernetes-focused icon options (2026-12-05) and their contact sheet."""
from math import cos, sin, radians
import pathlib
import sys

HERE = pathlib.Path(__file__).parent
C = 256
COLOURS = {"blue": ("#3D7BF0", "#1E4FC2", "#7FA9FF", "#BFD6FF"), "raspberry": ("#C42C7B", "#9C1D5F", "#E0569C", "#F6B8D8")}

def pt(r, a, x=C, y=C):
    return x + r * cos(radians(a)), y + r * sin(radians(a))

def hexa(r, x=C, y=C, start=-90):
    return " ".join(f"{px:.1f},{py:.1f}" for px, py in (pt(r, start + 60 * i, x, y) for i in range(6)))

def pulse(x, y, s, col, w):
    p = [(-28, 0), (-14, 0), (-4, -20), (8, 18), (16, 0), (28, 0)]
    d = "M" + " L".join(f"{x + a * s:.1f} {y + b * s:.1f}" for a, b in p)
    return f'<path d="{d}" fill="none" stroke="{col}" stroke-width="{w}" stroke-linecap="round" stroke-linejoin="round"/>'

def helm(t, small):
    """A ship's wheel with six handles; its hub is a pod."""
    w = 34 if small else 26
    s = "".join('<line x1="{:.1f}" y1="{:.1f}" x2="{:.1f}" y2="{:.1f}"/>'.format(*pt(62, a), *pt(186, a)) for a in range(-90, 270, 60))
    hub = f'<polygon points="{hexa(70)}" fill="#fff" stroke="#fff" stroke-width="16" stroke-linejoin="round"/>'
    return (f'<g fill="none" stroke="#fff" stroke-width="{w}" stroke-linecap="round"><circle cx="{C}" cy="{C}" r="132"/>{s}</g>'
            + hub + ("" if small else pulse(C, C, 1.55, t[1], 15)))

def cluster(t, small):
    """Six pods around the one you are looking at."""
    r, d = 62, 121
    out = "".join('<polygon points="{}" fill="{}" fill-opacity="{}" stroke="#fff" stroke-width="12" stroke-linejoin="round"/>'.format(
        hexa(r - 8, *pt(d, a)), "#fff", 1 if small else 0.16) for a in range(0, 360, 60))
    if small:
        out = out.replace('stroke="#fff"', 'stroke="none"')
        return out + f'<polygon points="{hexa(r - 8)}" fill="{t[3]}"/>'
    return out + f'<polygon points="{hexa(r - 6)}" fill="#fff" stroke="#fff" stroke-width="12" stroke-linejoin="round"/>' + pulse(C, C, 1.25, t[1], 13)

def container(t, small):
    """A container under a lens."""
    x, y, r = 226, 226, 86 if small else 80
    top, l, rr = [f"{px:.1f},{py:.1f}" for px, py in (pt(r, -90, x, y), pt(r, 210, x, y), pt(r, -30, x, y))]
    lb, b, rb = [f"{px:.1f},{py:.1f}" for px, py in (pt(r, 150, x, y), pt(r, 90, x, y), pt(r, 30, x, y))]
    c = f"{x},{y}"
    cube = (f'<g stroke="{t[1]}" stroke-width="{8 if small else 9}" stroke-linejoin="round"><polygon points="{top} {rr} {c} {l}" fill="#fff"/>'
            f'<polygon points="{l} {c} {b} {lb}" fill="{t[3]}"/><polygon points="{rr} {c} {b} {rb}" fill="{t[2]}"/></g>')
    w = 40 if small else 30
    return f'<circle cx="{x}" cy="{y}" r="136" fill="none" stroke="#fff" stroke-width="{w}"/><line x1="332" y1="332" x2="406" y2="406" stroke="#fff" stroke-width="{w + 18}" stroke-linecap="round"/>' + cube

def plane(t, small):
    """The control plane and its nodes; one is lit."""
    w, n = (30, 42) if small else (18, 36)
    angs = range(-90, 270, 60)
    s = "".join('<line x1="{}" y1="{}" x2="{:.1f}" y2="{:.1f}"/>'.format(C, C, *pt(152, a)) for a in angs)
    nodes = "".join('<circle cx="{:.1f}" cy="{:.1f}" r="{}" fill="{}"/>'.format(*pt(152, a), n, "#FFC94D" if a == -30 else "#fff") for a in angs)
    ring = "" if small else f'<polygon points="{hexa(152)}"/>'
    return f'<g fill="none" stroke="#fff" stroke-width="{w}" stroke-opacity="{1 if small else .75}" stroke-linejoin="round">{s}{ring}</g>{nodes}<polygon points="{hexa(66)}" fill="#fff" stroke="#fff" stroke-width="16" stroke-linejoin="round"/>' + ("" if small else pulse(C, C, 1.4, t[1], 14))

L = 220  # centre of the lens in the options below

def handle(w, start=330, end=412):
    return f'<line x1="{start}" y1="{start}" x2="{end}" y2="{end}" stroke="#fff" stroke-width="{w}" stroke-linecap="round"/>'

def wheel(x, y, r, col, w, hub, spokes=1.36):
    s = "".join('<line x1="{:.1f}" y1="{:.1f}" x2="{:.1f}" y2="{:.1f}"/>'.format(x, y, *pt(r * spokes, a, x, y)) for a in range(-90, 270, 60))
    return (f'<g fill="none" stroke="{col}" stroke-width="{w}" stroke-linecap="round"><circle cx="{x}" cy="{y}" r="{r}"/>{s}</g>'
            f'<circle cx="{x}" cy="{y}" r="{hub}" fill="{col}"/>')

def lens_wheel(t, small):
    """A solid lens with the helm inside."""
    return handle(62 if small else 52) + f'<circle cx="{L}" cy="{L}" r="156" fill="#fff"/>' + wheel(L, L, 78, t[1], 26 if small else 19, 30 if small else 26, 1.45)

def wheel_is_lens(t, small):
    """The helm is the lens: one spoke runs on and becomes the handle."""
    w = 38 if small else 28
    angs = [45 + 60 * i for i in range(6)]
    s = "".join('<line x1="{}" y1="{}" x2="{:.1f}" y2="{:.1f}"/>'.format(L, L, *pt(172, a, L, L)) for a in angs[1:])
    return (handle(w + 24, 336) + f'<g fill="none" stroke="#fff" stroke-width="{w}" stroke-linecap="round"><circle cx="{L}" cy="{L}" r="122"/>{s}'
            f'<line x1="{L}" y1="{L}" x2="336" y2="336"/></g><circle cx="{L}" cy="{L}" r="{48 if small else 44}" fill="#fff"/>')

def lens_pods(t, small):
    """A solid lens with a cluster of pods inside."""
    r, d = (37, 82) if small else (41, 82)
    pods = "".join('<polygon points="{}" fill="{}"/>'.format(hexa(r, *pt(d, a, L, L)), t[1]) for a in range(0, 360, 60))
    return handle(62 if small else 52) + f'<circle cx="{L}" cy="{L}" r="156" fill="#fff"/>{pods}<polygon points="{hexa(r, L, L)}" fill="{t[2]}"/>'

def lens_ring(t, small):
    """An open lens with a white helm inside."""
    return handle(58 if small else 48) + f'<circle cx="{L}" cy="{L}" r="148" fill="none" stroke="#fff" stroke-width="{30 if small else 24}"/>' + wheel(L, L, 62, "#fff", 24 if small else 17, 26 if small else 22, 1.5)

OPTIONS = [("5-lens-helm", "5. Helm inside a solid lens", lens_wheel), ("6-helm-is-lens", "6. The helm is the lens", wheel_is_lens), ("7-lens-pods", "7. Pods inside a solid lens", lens_pods), ("8-lens-open", "8. Helm inside an open lens", lens_ring)]
if "--first" in sys.argv:
    OPTIONS = [("1-helm", "1. Helm", helm), ("2-cluster", "2. Cluster of pods", cluster), ("3-container", "3. Container under a lens", container), ("4-control-plane", "4. Control plane", plane)]

def svg(draw, colour, small=False):
    t = COLOURS[colour]
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 512 512"><defs><linearGradient id="{colour}" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="{t[0]}"/>'
            f'<stop offset="1" stop-color="{t[1]}"/></linearGradient></defs><rect x="16" y="16" width="480" height="480" rx="112" fill="url(#{colour})"/>{draw(t, small)}</svg>')

cells = ""
for key, label, draw in OPTIONS:
    rows = ""
    for colour in COLOURS:
        big, little = svg(draw, colour), svg(draw, colour, True)
        (HERE / f"{key}-{colour}.svg").write_text(big + "\n")
        (HERE / f"{key}-{colour}-small.svg").write_text(little + "\n")
        sizes = "".join(f'<i style="width:{s}px">{big if s >= 48 else little}</i>' for s in (64, 48, 32, 24, 16))
        rows += f'<div class="r"><i style="width:150px">{big}</i><div class="s">{sizes}</div><div class="s d">{sizes}</div></div>'
    cells += f"<section><h2>{label}</h2>{rows}</section>"
(HERE / ("index.html" if "--first" in sys.argv else "lens.html")).write_text(f"""<!doctype html><meta charset="utf-8"><title>KubeCortex AI icon options</title><style>
body{{font:15px system-ui;margin:24px;background:#fff;color:#151A21;display:grid;grid-template-columns:1fr 1fr;gap:20px 36px;width:1420px}}
h2{{font-size:17px;margin:0 0 8px}}i{{display:inline-block;line-height:0}}svg{{width:100%;height:auto}}
.r{{display:flex;align-items:center;gap:16px;margin-bottom:12px}}.s{{display:flex;align-items:center;gap:10px;padding:10px;border-radius:10px;background:#EEF1F5}}.d{{background:#15181D}}</style>{cells}
""")
