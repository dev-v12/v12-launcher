#!/usr/bin/env python3
"""Draws the V12 Launcher icon and writes it to assets/icon/.

    python3 scripts/make-icon.py

The mark is a two-tone V, white and the launcher's accent blue, on a dark rounded tile: the
same two tones as the wordmark in the window's header. Change the numbers below and run it
again; it needs nothing but Python 3 (and macOS's `iconutil` for the .icns).

Writes:
  icon-1024.png       the macOS-style icon at full size (for README and stores)
  icon-macos-256.png  the window icon on macOS
  icon-256.png        the window icon on Windows and Linux (fills more of the square)
  icon.ico            the Windows program icon (16 to 256 px)
  V12Launcher.icns    the macOS app icon (only when run on a Mac)
"""

import math
import pathlib
import shutil
import struct
import subprocess
import sys
import tempfile
import zlib

OUT = pathlib.Path(__file__).resolve().parent.parent / "assets" / "icon"

# The launcher's colours (apps/launcher/src/theme.rs).
TILE_TOP = (0x1F, 0x23, 0x2C)
TILE_BOTTOM = (0x0D, 0x0E, 0x11)
RIM = (0x2F, 0x35, 0x40)
INK = (0xF2, 0xF3, 0xF5)
ACCENT = (0x54, 0x68, 0xFF)

# Geometry on a 1024 × 1024 canvas.
CANVAS = 1024.0
# The tile's margin: Apple's grid for macOS (an 824 px body), and nearly full-bleed elsewhere.
MARGIN = {"macos": 100.0, "full": 24.0}
RADIUS_SHARE = 0.225  # corner radius, as a share of the tile's width
RIM_SHARE = 0.012  # the hairline rim, as a share of the tile's width
# The V: two strokes with round ends, as a share of the tile (0 = left/top, 1 = right/bottom).
V_LEFT_TOP = (0.255, 0.262)
V_RIGHT_TOP = (0.745, 0.262)
V_BOTTOM = (0.5, 0.738)
V_STROKE = 0.148  # stroke width, as a share of the tile's width


def rounded_box_distance(px, py, x0, y0, x1, y1, r):
    """Signed distance from a point to a rounded rectangle (negative inside)."""
    cx, cy = (x0 + x1) / 2, (y0 + y1) / 2
    qx = abs(px - cx) - ((x1 - x0) / 2 - r)
    qy = abs(py - cy) - ((y1 - y0) / 2 - r)
    outside = math.hypot(max(qx, 0.0), max(qy, 0.0))
    return outside + min(max(qx, qy), 0.0) - r


def stroke_distance(px, py, ax, ay, bx, by, half_width):
    """Signed distance from a point to a segment with round ends."""
    dx, dy = bx - ax, by - ay
    t = max(0.0, min(1.0, ((px - ax) * dx + (py - ay) * dy) / (dx * dx + dy * dy)))
    return math.hypot(px - (ax + t * dx), py - (ay + t * dy)) - half_width


def mix(a, b, t):
    return tuple(x + (y - x) * t for x, y in zip(a, b))


def draw(size, variant):
    """The icon at `size` × `size`, as RGBA rows."""
    m = MARGIN[variant]
    t0, t1 = m, CANVAS - m
    w = t1 - t0
    radius, rim = w * RADIUS_SHARE, w * RIM_SHARE

    def at(share):
        return t0 + share[0] * w, t0 + share[1] * w

    left, right, bottom = at(V_LEFT_TOP), at(V_RIGHT_TOP), at(V_BOTTOM)
    half = w * V_STROKE / 2
    scale = size / CANVAS  # canvas units → pixels

    def cover(distance):
        # Anti-aliasing: how much of a pixel a shape covers, from its distance in pixels.
        return max(0.0, min(1.0, 0.5 - distance * scale))

    rows = []
    for j in range(size):
        y = (j + 0.5) / scale
        row = bytearray()
        for i in range(size):
            x = (i + 0.5) / scale
            alpha = cover(rounded_box_distance(x, y, t0, t0, t1, t1, radius))
            if alpha == 0.0:
                row += b"\0\0\0\0"
                continue
            inner = cover(rounded_box_distance(x, y, t0 + rim, t0 + rim, t1 - rim, t1 - rim, radius - rim))
            fill = mix(TILE_TOP, TILE_BOTTOM, (y - t0) / w)
            color = mix(RIM, fill, inner)
            color = mix(color, INK, cover(stroke_distance(x, y, *left, *bottom, half)))
            color = mix(color, ACCENT, cover(stroke_distance(x, y, *right, *bottom, half)))
            row += bytes(round(max(0.0, min(255.0, c))) for c in color) + bytes([round(alpha * 255)])
        rows.append(bytes(row))
    return rows


def png(rows):
    size = len(rows)

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))

    header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)  # 8-bit RGBA
    raw = b"".join(b"\0" + row for row in rows)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def ico(images):
    """A Windows .ico holding PNG images (read by Windows Vista and later)."""
    head = struct.pack("<HHH", 0, 1, len(images))
    entries, body = b"", b""
    offset = len(head) + 16 * len(images)
    for size, data in images:
        dim = 0 if size >= 256 else size
        entries += struct.pack("<BBBBHHII", dim, dim, 0, 0, 1, 32, len(data), offset + len(body))
        body += data
    return head + entries + body


def main():
    OUT.mkdir(parents=True, exist_ok=True)
    cache = {}

    def image(size, variant):
        if (size, variant) not in cache:
            cache[(size, variant)] = png(draw(size, variant))
        return cache[(size, variant)]

    (OUT / "icon-1024.png").write_bytes(image(1024, "macos"))
    (OUT / "icon-macos-256.png").write_bytes(image(256, "macos"))
    (OUT / "icon-256.png").write_bytes(image(256, "full"))
    sizes = [16, 24, 32, 48, 64, 128, 256]
    (OUT / "icon.ico").write_bytes(ico([(s, image(s, "full")) for s in sizes]))

    if shutil.which("iconutil"):
        with tempfile.TemporaryDirectory() as tmp:
            iconset = pathlib.Path(tmp) / "V12Launcher.iconset"
            iconset.mkdir()
            for base in [16, 32, 128, 256, 512]:
                (iconset / f"icon_{base}x{base}.png").write_bytes(image(base, "macos"))
                (iconset / f"icon_{base}x{base}@2x.png").write_bytes(image(base * 2, "macos"))
            subprocess.run(
                ["iconutil", "-c", "icns", "-o", str(OUT / "V12Launcher.icns"), str(iconset)],
                check=True,
            )
    else:
        print("iconutil not found (it comes with macOS): V12Launcher.icns not updated", file=sys.stderr)

    for f in sorted(OUT.iterdir()):
        print(f"{f.relative_to(OUT.parent.parent)}  {f.stat().st_size // 1024 or 1} KB")


if __name__ == "__main__":
    main()
