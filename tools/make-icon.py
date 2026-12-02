"""RSFaceTracking's mark: a solid eye. Solid shapes in the style of SteamVR's
own dashboard icons (our own drawing). Writes every logo file from one set
of measurements:

    python tools/make-icon.py

- docs/brand/rsfacetracking-logo.svg       tile, 1024
- docs/brand/rsfacetracking-logo-1024.png
- crates/rsf-app/assets/icon.png           tile, 256 (window + SteamVR tab)
- crates/rsf-app/icons/brand.svg           white mark, tinted at runtime
"""
import math
import os
from PIL import Image, ImageChops, ImageDraw

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
PINK, BG, EDGE = "#E88FA2", "#0B0B0D", "#2A2A2F"

CX, CY, EYE_W, EYE_H = 0.5, 0.5, 0.70, 0.40   # the almond
RING_R, PUPIL_R = 0.13, 0.065                  # dark ring, pupil
R = (EYE_W ** 2 / 4 + EYE_H ** 2 / 4) / EYE_H   # radius of the two arcs


def hexrgba(h):
    h = h.lstrip("#")
    return tuple(int(h[i:i + 2], 16) for i in (0, 2, 4)) + (255,)


def png(size):
    S = 8
    n = size * S
    X = lambda v: v * n
    im = Image.new("RGBA", (n, n), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    d.rounded_rectangle((X(8 / 1024), X(8 / 1024), X(1016 / 1024), X(1016 / 1024)), radius=X(232 / 1024), fill=hexrgba(BG), outline=hexrgba(EDGE), width=max(1, int(X(3 / 1024))))
    a = Image.new("L", (n, n), 0)
    ImageDraw.Draw(a).ellipse((X(CX - R), X(CY - EYE_H / 2), X(CX + R), X(CY - EYE_H / 2 + 2 * R)), fill=255)
    b = Image.new("L", (n, n), 0)
    ImageDraw.Draw(b).ellipse((X(CX - R), X(CY + EYE_H / 2 - 2 * R), X(CX + R), X(CY + EYE_H / 2)), fill=255)
    im.paste(Image.new("RGBA", (n, n), hexrgba(PINK)), (0, 0), ImageChops.multiply(a, b))
    d = ImageDraw.Draw(im)
    d.ellipse((X(CX - RING_R), X(CY - RING_R), X(CX + RING_R), X(CY + RING_R)), fill=hexrgba(BG))
    d.ellipse((X(CX - PUPIL_R), X(CY - PUPIL_R), X(CX + PUPIL_R), X(CY + PUPIL_R)), fill=hexrgba(PINK))
    return im.resize((size, size), Image.LANCZOS)


def svg(scale, tile=True, color=PINK):
    s = lambda v: f"{v * scale:.1f}"
    l, r = CX - EYE_W / 2, CX + EYE_W / 2
    almond = f"M{s(l)} {s(CY)} A{s(R)} {s(R)} 0 0 1 {s(r)} {s(CY)} A{s(R)} {s(R)} 0 0 1 {s(l)} {s(CY)} Z"
    # The dark ring is a hole (even-odd), so the mark works on any background.
    ring = (f"M{s(CX - RING_R)} {s(CY)} a{s(RING_R)} {s(RING_R)} 0 1 0 {s(2 * RING_R)} 0 "
            f"a{s(RING_R)} {s(RING_R)} 0 1 0 {s(-2 * RING_R)} 0 Z")
    view = f"0 0 {s(1)} {s(1)}" if tile else f"{s(0.12)} {s(0.12)} {s(0.76)} {s(0.76)}"
    p = [f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{view}">']
    if tile:
        p.append(f'<rect x="{s(8/1024)}" y="{s(8/1024)}" width="{s(1008/1024)}" height="{s(1008/1024)}" rx="{s(232/1024)}" fill="{BG}"/>')
        p.append(f'<rect x="{s(9.5/1024)}" y="{s(9.5/1024)}" width="{s(1005/1024)}" height="{s(1005/1024)}" rx="{s(230.5/1024)}" fill="none" stroke="{EDGE}" stroke-width="{s(3/1024)}"/>')
    p.append(f'<path d="{almond} {ring}" fill="{color}" fill-rule="evenodd"/>')
    p.append(f'<circle cx="{s(CX)}" cy="{s(CY)}" r="{s(PUPIL_R)}" fill="{color}"/>')
    return "\n  ".join(p) + "\n</svg>\n"


def main():
    p = lambda *a: os.path.join(ROOT, *a)
    with open(p("docs", "brand", "rsfacetracking-logo.svg"), "w", encoding="utf-8", newline="\n") as f:
        f.write(svg(1024))
    with open(p("crates", "rsf-app", "icons", "brand.svg"), "w", encoding="utf-8", newline="\n") as f:
        f.write("<!-- RSFaceTracking mark: a solid eye. White; tinted at runtime. Made by tools/make-icon.py. -->\n" + svg(48, tile=False, color="#FFFFFF"))
    png(1024).save(p("docs", "brand", "rsfacetracking-logo-1024.png"), optimize=True)
    png(256).save(p("crates", "rsf-app", "assets", "icon.png"), optimize=True)
    print("wrote the logo files")


if __name__ == "__main__":
    main()
