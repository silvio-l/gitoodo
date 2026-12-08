#!/usr/bin/env python3
"""Derive the brand assets from the master lockup, deterministically and without redrawing anything.

Source: assets/brand/gitoodo-lockup.svg (mark + wordmark, supplied by the maintainer).
The mark is every subpath left of the wordmark (x < SPLIT_X); the wordmark is the rest.
Subpaths keep their original coordinates, fill and fill-rule (counters/holes stay intact
because subpaths of one source path stay together in one output path).

Outputs (assets/brand/):
  gitoodo-mark.svg            the picture mark alone, transparent
  gitoodo-wordmark.svg        the word "Gitoodo" alone, transparent
  gitoodo-app-icon.svg        1024x1024 app icon: mark centred on a white rounded plate (macOS grid)
  gitoodo-app-icon-small.svg  the same plate for 16/32 px: the three hand-drawn bars become plain
                              pills (same position and height) so they stay apart when rasterised
  gitoodo-tray.svg            monochrome tray silhouette (simplified bars + tray + check cut-out),
                              black on transparent; used as macOS template image
`--png` renders gitoodo-app-icon.png (1024) via rsvg-convert, the input for `npx tauri icon`.
`--icons` (implies --png) regenerates the bundle icon set in src-tauri/icons:
  1. `npx tauri icon assets/brand/gitoodo-app-icon.png` for all sizes,
  2. the 16/32 px entries (32x32.png, icns 16/16@2x/32, ico 16/24/32) from the small icon,
  3. the tray icons in src-tauri/icons/tray/ (16 px and 32 px @2x high, square 32 px for Windows).
`--tray` (also part of --icons) renders only the Windows/Linux square tray icons and the attention
  icons. Windows/Linux: one square 32 px set per taskbar theme, `-on-light` (black glyph; attention
  in dark grey) and `-on-dark` (white glyph; attention in light grey), the attention ones with a
  red check; every glyph keeps >= 3:1 against its taskbar and the overflow flyout
  (light #f3f3f3/#eeeeee, dark #1c1c20/#2c2c2c, `src-tauri/src/tray.rs` tests). The app picks the
  set by the taskbar theme. macOS attention icon: layers in the frame of the template image, a
  body without check in black (light menu bar) and white (dark menu bar) plus the red check alone,
  once with a 1 pt outer outline in each body colour (#1383: red alone has 1.2:1 against a
  wallpaper-tinted bar, the outline keeps the marker edge >= 3:1 on every bar); the app picks body
  and check by the menu bar appearance each time it draws, so the glyph matches the template image
  and only the check is red. The outline needs Pillow.
Needs rsvg-convert, iconutil (macOS) and the npm dev dependencies.
"""
import re
import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BRAND = ROOT / "assets" / "brand"
ICONS = ROOT / "src-tauri" / "icons"
TRAY = ICONS / "tray"
SRC = BRAND / "gitoodo-lockup.svg"
SPLIT_X = 240.0  # mark ends at x~228, the "G" starts at x~249
PAD = 6.0  # breathing room around the tight bbox of mark/wordmark

# macOS app icon grid: 1024 canvas, 824 plate, corner radius ~185.4, mark fills ~70 % of the plate width
CANVAS, PLATE, RADIUS, MARK_W = 1024, 824, 185.4, 580

# Check circle (centre, radius) in lockup units; simplified bars end GAP units before it.
CHECK_C, CHECK_R, GAP = (183.5, 60.5), 35.0, 7.0
INSET = 1.5  # the bbox of a hand-drawn bar includes control points; trim to the drawn edge


def subpaths(d):
    return re.findall(r"M[^M]*", d)


def bbox(parts):
    xs, ys = [], []
    for sp in parts:
        if re.search(r"[^MCLZ\d\s.,-]", sp):
            raise SystemExit(f"only absolute M/C/L/Z paths are supported: {sp[:40]}")
        nums = [float(n) for n in re.findall(r"-?\d+\.?\d*", sp)]
        xs += nums[0::2]
        ys += nums[1::2]
    return min(xs), min(ys), max(xs), max(ys)


def split():
    svg = SRC.read_text()
    mark, word = [], []
    for attrs, d in re.findall(r"<path(.*?) d=\"([^\"]*)\"", svg):
        m = [sp for sp in subpaths(d) if bbox([sp])[2] < SPLIT_X]
        w = [sp for sp in subpaths(d) if bbox([sp])[2] >= SPLIT_X]
        if m:
            mark.append((attrs.strip(), m))
        if w:
            word.append((attrs.strip(), w))
    return mark, word


def paths_xml(group):
    return "".join(f'<path {a} d="{"".join(p)}"/>' for a, p in group)


def extent(group):
    x0, y0, x1, y1 = bbox([sp for _, p in group for sp in p])
    return x0 - PAD, y0 - PAD, x1 - x0 + 2 * PAD, y1 - y0 + 2 * PAD


def standalone(group, label):
    x, y, w, h = extent(group)
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{x:g} {y:g} {w:g} {h:g}" '
        f'width="{w:g}" height="{h:g}" role="img" aria-label="{label}"><title>{label}</title>'
        f"{paths_xml(group)}</svg>\n"
    )


def app_icon(group, frame):
    x, y, w, h = frame
    s = MARK_W / w
    tx = (CANVAS - w * s) / 2 - x * s
    ty = (CANVAS - h * s) / 2 - y * s
    off = (CANVAS - PLATE) / 2
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {CANVAS} {CANVAS}" '
        f'width="{CANVAS}" height="{CANVAS}" role="img" aria-label="Gitoodo"><title>Gitoodo</title>'
        f'<rect x="{off:g}" y="{off:g}" width="{PLATE}" height="{PLATE}" rx="{RADIUS}" fill="#ffffff"/>'
        f'<g transform="translate({tx:.3f} {ty:.3f}) scale({s:.6f})">{paths_xml(group)}</g></svg>\n'
    )


def is_bar(sp):
    x0, y0, x1, y1 = bbox([sp])
    return (x1 - x0) / (y1 - y0) > 3


def bar_d(sp):
    """A hand-drawn bar as a plain pill, shortened so it keeps its gap to the check circle."""
    x0, y0, x1, y1 = (v + d for v, d in zip(bbox([sp]), (INSET, INSET, -INSET, -INSET)))
    (cx, cy), r = CHECK_C, CHECK_R
    dy = 0.0 if y0 <= cy <= y1 else min(abs(y0 - cy), abs(y1 - cy))
    if dy < r:
        x1 = min(x1, cx - (r * r - dy * dy) ** 0.5 - GAP)
    rr = (y1 - y0) / 2
    return (
        f"M{x0 + rr:.1f} {y0:.1f}L{x1 - rr:.1f} {y0:.1f}"
        f"A{rr:.1f} {rr:.1f} 0 0 1 {x1 - rr:.1f} {y1:.1f}"
        f"L{x0 + rr:.1f} {y1:.1f}A{rr:.1f} {rr:.1f} 0 0 1 {x0 + rr:.1f} {y0:.1f}Z"
    )


def simplified(group):
    return [(a, [bar_d(sp) if is_bar(sp) else sp for sp in p]) for a, p in group]


def mono(group):
    return [(re.sub(r'fill="#[0-9a-fA-F]+"', 'fill="#000000"', a), p) for a, p in group]


# Windows/Linux square tray icons per taskbar theme: (normal glyph, attention body, attention check).
# The red check carries the attention signal; the grey body sets it apart from the normal glyph. The
# light taskbar and its flyout are Mica surfaces tinted by the wallpaper (measured down to #DDD7DA),
# where the brand red falls below 3:1, so the light set takes a deeper red. Keep in step with the
# contrast test in src-tauri/src/tray.rs.
ATTENTION_CHECK = "#E5484D"
TRAY_THEMES = {
    "on-light": ("#000000", "#5C5C61", "#C42B1C"),
    "on-dark": ("#FFFFFF", "#8E8E93", ATTENTION_CHECK),
}


def recolour(group, colour):
    return [(re.sub(r'fill="#[0-9a-fA-F]+"', f'fill="{colour}"', a), p) for a, p in group]


def attention(group, body_colour, check_colour):
    """The mono silhouette with a grey body and a red check (the last path is the check)."""
    *body, check = group
    return recolour(body, body_colour) + recolour([check], check_colour)


def attention_icons(silhouette, frame):
    TRAY.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory() as tmp:
        *body, check = silhouette
        layers = (
            ("body-light", body),
            ("body-dark", recolour(body, "#FFFFFF")),
        )
        for name, group in layers:
            layer = Path(tmp) / f"attention-{name}.svg"
            layer.write_text(tray_svg(group, frame))
            render(layer, TRAY / f"tray-attention-{name}@2x.png", h=32)
        check_svg = Path(tmp) / "attention-check.svg"
        check_svg.write_text(tray_svg(recolour([check], ATTENTION_CHECK), frame))
        check_png = Path(tmp) / "attention-check.png"
        render(check_svg, check_png, h=32)
        for name, colour in (("light", (0, 0, 0)), ("dark", (255, 255, 255))):
            outlined(check_png, TRAY / f"tray-attention-check-{name}@2x.png", colour)
        for theme, (glyph, body_colour, check_colour) in TRAY_THEMES.items():
            square = Path(tmp) / f"square-{theme}.svg"
            square.write_text(tray_svg(recolour(silhouette, glyph), frame, square=True))
            render(square, TRAY / f"tray-square-{theme}.png", 32, 32)
            square = Path(tmp) / f"attention-square-{theme}.svg"
            square.write_text(tray_svg(attention(silhouette, body_colour, check_colour), frame, square=True))
            render(square, TRAY / f"tray-attention-square-{theme}.png", 32, 32)


OUTLINE_PX = 2  # 1 pt in the 32 px high @2x layer


def outlined(src, out, colour):
    """The check layer with an OUTLINE_PX outline in `colour` around its outer edge only.

    The knocked-out check stays transparent: the outline covers only pixels reachable from the
    image border without crossing an opaque pixel, so it never fills the check itself.
    """
    from PIL import Image  # only needed here; the rest of the script runs without Pillow

    check = Image.open(src).convert("RGBA")
    w, h = check.size
    alpha = check.getchannel("A").load()
    outside, todo = set(), [(x, y) for x in range(w) for y in (0, h - 1)]
    todo += [(x, y) for y in range(h) for x in (0, w - 1)]
    while todo:
        x, y = todo.pop()
        if (x, y) in outside or not (0 <= x < w and 0 <= y < h) or alpha[x, y] == 255:
            continue
        outside.add((x, y))
        todo += [(x + 1, y), (x - 1, y), (x, y + 1), (x, y - 1)]
    # The marker's core (at least half covered); the outline is solid up to OUTLINE_PX beyond its half-covered edge
    # with a one-pixel soft fringe, so its outermost opaque pixels are all body colour.
    core = [(x, y) for y in range(h) for x in range(w)
            if (x, y) not in outside or alpha[x, y] >= 128]
    ring = Image.new("RGBA", (w, h), (0, 0, 0, 0))
    for y in range(h):
        for x in range(w):
            if (x, y) not in outside:
                continue
            d = min(((x - cx) ** 2 + (y - cy) ** 2) ** 0.5 for cx, cy in core)
            cover = round(255 * min(1.0, max(0.0, OUTLINE_PX + 1.5 - d)))
            if cover:
                ring.putpixel((x, y), (*colour, cover))
    Image.alpha_composite(ring, check).save(out, optimize=True)


def tray_svg(group, frame, square=False):
    x, y, w, h = frame
    if square:
        side = max(w, h)
        x, y, w, h = x - (side - w) / 2, y - (side - h) / 2, side, side
    return (
        f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="{x:g} {y:g} {w:g} {h:g}" '
        f'width="{w:g}" height="{h:g}"><title>Gitoodo</title>{paths_xml(group)}</svg>\n'
    )


def render(svg, out, w=None, h=None):
    size = (["-w", str(w)] if w else []) + (["-h", str(h)] if h else [])
    subprocess.run(["rsvg-convert", *size, "-o", str(out), str(svg)], check=True)


ICNS = [  # (iconset name, px, small variant?)
    ("16x16", 16, True),
    ("16x16@2x", 32, True),
    ("32x32", 32, True),
    ("32x32@2x", 64, False),
    ("128x128", 128, False),
    ("128x128@2x", 256, False),
    ("256x256", 256, False),
    ("256x256@2x", 512, False),
    ("512x512", 512, False),
    ("512x512@2x", 1024, False),
]


def ico(pngs):
    """ICO container with PNG payloads (Windows Vista+), much smaller than BMP entries."""
    head = struct.pack("<HHH", 0, 1, len(pngs))
    offset = 6 + 16 * len(pngs)
    entries, data = b"", b""
    for px, png in pngs:
        side = px % 256  # 0 means 256
        entries += struct.pack("<BBBBHHII", side, side, 0, 0, 1, 32, len(png), offset + len(data))
        data += png
    return head + entries + data


def icon_set(big_svg, big_png, small, tray):
    subprocess.run(["npx", "tauri", "icon", str(big_png), "-o", str(ICONS)], check=True, cwd=ROOT)
    for extra in ("android", "ios"):  # mobile targets are not built
        shutil.rmtree(ICONS / extra, ignore_errors=True)
    render(small, ICONS / "32x32.png", 32, 32)
    with tempfile.TemporaryDirectory() as tmp:
        iconset = Path(tmp) / "icon.iconset"
        iconset.mkdir()
        for name, px, is_small in ICNS:
            render(small if is_small else big_svg, iconset / f"icon_{name}.png", px, px)
        subprocess.run(["iconutil", "-c", "icns", "-o", str(ICONS / "icon.icns"), str(iconset)], check=True)
        pngs = []
        for px in (16, 24, 32, 48, 64, 256):
            out = Path(tmp) / f"ico{px}.png"
            render(small if px <= 32 else big_svg, out, px, px)
            pngs.append((px, out.read_bytes()))
        (ICONS / "icon.ico").write_bytes(ico(pngs))
    TRAY.mkdir(exist_ok=True)
    render(tray, TRAY / "tray-template.png", h=16)
    render(tray, TRAY / "tray-template@2x.png", h=32)


def main():
    mark, word = split()
    frame = extent(mark)
    (BRAND / "gitoodo-mark.svg").write_text(standalone(mark, "Gitoodo"))
    (BRAND / "gitoodo-wordmark.svg").write_text(standalone(word, "Gitoodo"))
    icon = BRAND / "gitoodo-app-icon.svg"
    icon.write_text(app_icon(mark, frame))
    small = BRAND / "gitoodo-app-icon-small.svg"
    small.write_text(app_icon(simplified(mark), frame))
    silhouette = mono(simplified(mark))
    tray = BRAND / "gitoodo-tray.svg"
    tray.write_text(tray_svg(silhouette, frame))
    if "--png" in sys.argv or "--icons" in sys.argv:
        render(icon, BRAND / "gitoodo-app-icon.png", 1024, 1024)
    if "--icons" in sys.argv:
        icon_set(icon, BRAND / "gitoodo-app-icon.png", small, tray)
    if "--icons" in sys.argv or "--tray" in sys.argv:
        attention_icons(silhouette, frame)
    print("brand assets written to", BRAND.relative_to(ROOT))


if __name__ == "__main__":
    main()
