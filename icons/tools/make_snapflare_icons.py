"""Every Snapflare icon, from the approved logo.

Source: the transparent brushed-metal "S" Brandon approved on 2026-11-20
(plan folder boards/snapflare-logo-transparent.png, 1254 px, the mark
inside it about 309..987 x 361..897).

  python icons/tools/make_snapflare_icons.py <logo.png>

needs Pillow, numpy and potracer (pip install pillow numpy potracer). Run
from the repository root; it rewrites everything listed in icons/README.txt.

How each size is made:
- 97 px and up: the photo-like mark itself, Lanczos-resized with alpha
  premultiplied (so the clear edge never goes grey).
- 33 to 96 px: the same, plus a 0.5 px dark edge outside the mark so it
  holds on a light taskbar.
- 16 to 32 px: a vector trace of the mark (potrace), filled with the metal's
  three tones at 135 degrees and given a 1 px dark edge; a resized photo is
  mush at that size.
"""
import io
import math
import os
import sys

import numpy as np
import potrace
from PIL import Image, ImageChops, ImageDraw, ImageFilter

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
ICONS = os.path.join(ROOT, "icons")
APP_ASSETS = os.path.join(ROOT, "snapflare-rs", "crates", "snapflare-app", "assets")

MARGIN = 0.06
TONES = [(0xF4, 0xF4, 0xF6), (0xB9, 0xBA, 0xC2), (0x8E, 0x8F, 0x98)]
EDGE = (0x1A, 0x1A, 0x1E)
EDGE_ALPHA = 0.55

WINDOWS_SIZES = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256]
LINUX_SIZES = [16, 22, 24, 32, 36, 48, 64, 72, 96, 128, 192, 256, 512]
MAC_SET = [("16x16", 16), ("16x16@2x", 32), ("32x32", 32), ("32x32@2x", 64), ("64x64@2x", 128),
           ("128x128", 128), ("128x128@2x", 256), ("256x256", 256), ("256x256@2x", 512),
           ("512x512", 512), ("512x512@2x", 1024)]
# The marks the app draws in its own windows, at 100 %, at Brandon's 150 %
# and 200 % displays, and at 300 % (the source averaged down for any other
# scale): 22, 64 and 84 logical px.
APP_MARKS = [22, 64, 84, 33, 96, 126, 44, 128, 168, 66, 192, 252]


def square_crop(logo):
    """The mark with a 6 % margin, on a square transparent canvas."""
    box = logo.getchannel("A").point(lambda a: 255 if a > 8 else 0).getbbox()
    x0, y0, x1, y1 = box
    side = max(x1 - x0, y1 - y0)
    pad = round(side * MARGIN)
    full = side + 2 * pad
    canvas = Image.new("RGBA", (full, full), (0, 0, 0, 0))
    canvas.paste(logo.crop(box), (pad + (side - (x1 - x0)) // 2, pad + (side - (y1 - y0)) // 2))
    return canvas


def premultiplied_resize(img, size):
    a = np.asarray(img, dtype=np.float32) / 255.0
    pm = a.copy()
    pm[..., :3] *= pm[..., 3:4]
    chans = [Image.fromarray((pm[..., i] * 255).astype(np.float32), mode="F").resize((size, size), Image.LANCZOS)
             for i in range(4)]
    out = np.stack([np.asarray(c) for c in chans], axis=-1) / 255.0
    out = np.clip(out, 0, 1)
    alpha = out[..., 3:4]
    rgb = np.where(alpha > 1e-4, out[..., :3] / np.maximum(alpha, 1e-4), 0)
    res = np.concatenate([np.clip(rgb, 0, 1), alpha], axis=-1)
    return Image.fromarray((res * 255 + 0.5).astype(np.uint8), "RGBA")


def with_edge(img, width_px):
    """`img` with a dark edge `width_px` wide outside its alpha, underneath."""
    scale = 4
    big = img.resize((img.width * scale, img.height * scale), Image.LANCZOS)
    alpha = big.getchannel("A")
    grow = max(1, round(width_px * scale))
    dilated = alpha.filter(ImageFilter.MaxFilter(2 * grow + 1))
    edge_a = ImageChops.subtract(dilated, alpha).point(lambda v: round(v * EDGE_ALPHA))
    edge = Image.new("RGBA", big.size, EDGE + (0,))
    edge.putalpha(edge_a)
    edge = edge.resize(img.size, Image.LANCZOS)
    return Image.alpha_composite(edge, img)


def trace(crop):
    # potracer traces the dark pixels, so the mark goes in as False.
    mask = np.asarray(crop.getchannel("A")) > 127
    bitmap = potrace.Bitmap(~mask)
    return bitmap.trace(turdsize=8, alphamax=1.0, opticurve=True, opttolerance=0.2)


def xy(p):
    return (p.x, p.y) if hasattr(p, "x") else tuple(p)


def flatten(curve, steps=24):
    pts = [xy(curve.start_point)]
    for seg in curve.segments:
        if seg.is_corner:
            pts += [xy(seg.c), xy(seg.end_point)]
        else:
            p0 = pts[-1]
            c1, c2, p3 = xy(seg.c1), xy(seg.c2), xy(seg.end_point)
            for i in range(1, steps + 1):
                t = i / steps
                mt = 1 - t
                pts.append((mt ** 3 * p0[0] + 3 * mt * mt * t * c1[0] + 3 * mt * t * t * c2[0] + t ** 3 * p3[0],
                            mt ** 3 * p0[1] + 3 * mt * mt * t * c1[1] + 3 * mt * t * t * c2[1] + t ** 3 * p3[1]))
    return pts


def traced_mask(paths, src_side, size, oversample=8):
    big = size * oversample
    k = big / src_side
    mask = Image.new("L", (big, big), 0)
    for curve in paths:
        layer = Image.new("L", (big, big), 0)
        ImageDraw.Draw(layer).polygon([(x * k, y * k) for x, y in flatten(curve)], fill=255)
        mask = ImageChops.logical_xor(mask.convert("1"), layer.convert("1")).convert("L")
    return mask


def metal_fill(side):
    """The three tones at 135 degrees (top left light to bottom right dark)."""
    yy, xx = np.mgrid[0:side, 0:side].astype(np.float32) / max(side - 1, 1)
    t = (xx + yy) / 2.0
    out = np.zeros((side, side, 3), np.float32)
    lo = np.clip(t * 2, 0, 1)[..., None]
    hi = np.clip(t * 2 - 1, 0, 1)[..., None]
    a, b, c = (np.array(v, np.float32) for v in TONES)
    out = np.where((t < 0.5)[..., None], a + (b - a) * lo, b + (c - b) * hi)
    return out


def small_icon(paths, src_side, size):
    over = 8
    mask = traced_mask(paths, src_side, size, over)
    big = size * over
    rgb = metal_fill(big)
    fill = Image.fromarray(np.dstack([rgb, np.asarray(mask, np.float32)]).astype(np.uint8), "RGBA")
    dilated = mask.filter(ImageFilter.MaxFilter(2 * over + 1))
    edge_a = ImageChops.subtract(dilated, mask).point(lambda v: round(v * EDGE_ALPHA))
    edge = Image.new("RGBA", (big, big), EDGE + (0,))
    edge.putalpha(edge_a)
    return premultiplied_resize(Image.alpha_composite(edge, fill), size)


def icon(crop, paths, size):
    if size <= 32:
        return small_icon(paths, crop.width, size)
    img = premultiplied_resize(crop, size)
    return with_edge(img, 0.5) if size <= 96 else img


def template(paths, src_side, size):
    mask = traced_mask(paths, src_side, size).resize((size, size), Image.LANCZOS)
    out = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    out.putalpha(mask)
    return out


def svg(paths, side, edge):
    d = []
    for curve in paths:
        x, y = xy(curve.start_point)
        parts = [f"M{x:.2f} {y:.2f}"]
        for seg in curve.segments:
            if seg.is_corner:
                parts.append("L{:.2f} {:.2f}L{:.2f} {:.2f}".format(*xy(seg.c), *xy(seg.end_point)))
            else:
                parts.append("C{:.2f} {:.2f} {:.2f} {:.2f} {:.2f} {:.2f}".format(*xy(seg.c1), *xy(seg.c2), *xy(seg.end_point)))
        d.append("".join(parts) + "Z")
    stops = "".join(f'<stop offset="{o}" stop-color="#{r:02X}{g:02X}{b:02X}"/>'
                    for o, (r, g, b) in zip(("0", "0.5", "1"), TONES))
    stroke = (f' stroke="#{EDGE[0]:02X}{EDGE[1]:02X}{EDGE[2]:02X}" stroke-opacity="{EDGE_ALPHA}" '
              f'stroke-width="{side / 32:.2f}" paint-order="stroke"') if edge else ""
    return (f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {side} {side}" width="{side}" height="{side}">'
            f'<defs><linearGradient id="metal" x1="0" y1="0" x2="1" y2="1">{stops}</linearGradient></defs>'
            f'<path fill="url(#metal)" fill-rule="evenodd"{stroke} d="{" ".join(d)}"/></svg>\n')


def save(img, *parts):
    path = os.path.join(ICONS, *parts)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    img.save(path, optimize=True)


def main():
    logo = Image.open(sys.argv[1]).convert("RGBA")
    crop = square_crop(logo)
    paths = trace(crop)
    cache = {}

    def at(size):
        if size not in cache:
            cache[size] = icon(crop, paths, size)
        return cache[size]

    # `--app-marks`: only the app's own marks (assets/logo-*.png).
    if "--app-marks" in sys.argv[2:]:
        os.makedirs(APP_ASSETS, exist_ok=True)
        for s in APP_MARKS:
            at(s).save(os.path.join(APP_ASSETS, f"logo-{s}.png"), optimize=True)
        print("wrote", len(APP_MARKS), "app marks")
        return

    save(premultiplied_resize(crop, 1024), "snapflare-icon-master.png")
    for s in WINDOWS_SIZES:
        save(at(s), "windows_png", f"snapflare-{s}x{s}.png")
    for s in LINUX_SIZES:
        save(at(s), "linux_hicolor", f"{s}x{s}", "apps", "snapflare.png")
    for name, s in MAC_SET:
        save(at(s), "macos_iconset", "Snapflare.iconset", f"icon_{name}.png")
    for s in (16, 32):
        save(template(paths, crop.width, s), "macos_menubar_template", f"snapflare-menubar-template-{s}x{s}.png")
    biggest = at(256)
    biggest.save(os.path.join(ICONS, "Snapflare.ico"), sizes=[(s, s) for s in WINDOWS_SIZES],
                 append_images=[at(s) for s in WINDOWS_SIZES if s != 256])
    with open(os.path.join(ICONS, "Snapflare.ico"), "rb") as f:
        ico = f.read()
    with open(os.path.join(ROOT, "snapflare-rs", "wix", "Snapflare.ico"), "wb") as f:
        f.write(ico)
    at(1024).save(os.path.join(ICONS, "Snapflare.icns"),
                  append_images=[at(s) for s in (16, 32, 64, 128, 256, 512)])
    with open(os.path.join(ICONS, "snapflare.svg"), "w", newline="\n") as f:
        f.write(svg(paths, crop.width, edge=False))
    with open(os.path.join(ICONS, "snapflare-small.svg"), "w", newline="\n") as f:
        f.write(svg(paths, crop.width, edge=True))
    os.makedirs(APP_ASSETS, exist_ok=True)
    for s in APP_MARKS:
        at(s).save(os.path.join(APP_ASSETS, f"logo-{s}.png"), optimize=True)
    print("traced", len(paths), "curves from a", crop.width, "px crop")


if __name__ == "__main__":
    main()
