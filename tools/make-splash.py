#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Generate the default 640x480 boot splash of aArkOS (splash.png).

Pixel art drawn at 320x240 and scaled 2x: vaporwave sunset over the Monte
Rosa massif, mirrored in a lake, "aArkOS" in chrome letters.

Usage: tools/make-splash.py [rootfs/splash.png [rootfs/rgui/aarkos-wallpaper.png]]

Replace rootfs/splash.png with any 640x480 image of your own; build.sh converts
it to the PPM format busybox fbsplash needs.
"""
import math
import sys
from PIL import Image, ImageDraw

W, H = 320, 240
out = sys.argv[1] if len(sys.argv) > 1 else "splash.png"

GLYPHS = {
    "a": [".....", ".....", ".###.", "....#", ".####", "#...#", ".####"],
    "A": [".###.", "#...#", "#...#", "#####", "#...#", "#...#", "#...#"],
    "r": [".....", ".....", "#.##.", "##..#", "#....", "#....", "#...."],
    "k": ["#....", "#....", "#...#", "#..#.", "###..", "#..#.", "#...#"],
    "O": [".###.", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."],
    "S": [".####", "#....", "#....", ".###.", "....#", "....#", "####."],
}
BAYER = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]]
NIGHT = (10, 20, 50)   # NIGHT of rootfs/theme/aarkos.theme
SKY = [NIGHT, (40, 30, 100), (120, 50, 150), (240, 110, 160), (255, 190, 150)]
CHROME = [(120, 255, 255), (230, 255, 255), (255, 255, 255), (255, 160, 230), (220, 60, 200)]
# Monte Rosa from the Italian side: Lyskamm's twin tops, the 4000ers,
# Dufourspitze (highest), Nordend. (relative x, relative height)
MONTE_ROSA = [(0.00, 0.05), (0.08, 0.30), (0.14, 0.42), (0.19, 0.62), (0.22, 0.58),
              (0.26, 0.66), (0.31, 0.55), (0.36, 0.63), (0.41, 0.72), (0.45, 0.68),
              (0.50, 0.82), (0.54, 0.78), (0.58, 1.00), (0.62, 0.90), (0.66, 0.95),
              (0.72, 0.70), (0.80, 0.55), (0.88, 0.35), (1.00, 0.05)]

img = Image.new("RGB", (W, H))
px = img.load()


def lerp(a, b, t):
    return tuple(round(p + (q - p) * t) for p, q in zip(a, b))


def put(pts, ox, oy, color):
    for x, y in pts:
        if 0 <= ox + x < W and 0 <= oy + y < H:
            px[ox + x, oy + y] = color(x, y) if callable(color) else color


def text_pixels(s, scale):
    pts, x0 = set(), 0
    for ch in s:
        for gy, row in enumerate(GLYPHS[ch]):
            for gx, c in enumerate(row):
                if c == "#":
                    pts |= {(x0 + gx * scale + dx, gy * scale + dy)
                            for dx in range(scale) for dy in range(scale)}
        x0 += 6 * scale
    return pts, x0 - scale, 7 * scale


def ring(pts):
    return {(x + dx, y + dy) for x, y in pts for dx in (-1, 0, 1) for dy in (-1, 0, 1)} - pts


# Sky: ordered dithering between the stops (each pixel is one of two
# neighbouring palette colours)
hz = 150
n = len(SKY) - 1
for y in range(hz):
    t = y / (hz - 1) * n
    i = min(int(t), n - 1)
    f = t - i
    for x in range(W):
        px[x, y] = SKY[i + 1] if f * 16 > BAYER[y % 4][x % 4] + 0.5 else SKY[i]

# Sun
cx, cy, r = W // 2 - 30, 105, 40
for y in range(cy - r, cy + r + 1):
    c = lerp((255, 230, 90), (255, 60, 150), (y - (cy - r)) / (2 * r))
    w = int(math.sqrt(max(0, r * r - (y - cy) ** 2)))
    for x in range(cx - w, cx + w + 1):
        if 0 <= x < W and 0 <= y < H:
            px[x, y] = c

# Monte Rosa: ridge, summits and valleys
x0, x1, top = -10, W + 10, 62
ridge = {}
for x in range(x0, x1 + 1):
    u = (x - x0) / (x1 - x0)
    for (a, ha), (b, hb) in zip(MONTE_ROSA, MONTE_ROSA[1:]):
        if a <= u <= b:
            h = ha + (hb - ha) * (u - a) / (b - a)
            break
    ridge[x] = round(hz - h * (hz - top))
P = [(round(x0 + a * (x1 - x0)), round(hz - h * (hz - top))) for a, h in MONTE_ROSA]
peaks = [P[i] for i in range(1, len(P) - 1) if P[i][1] < P[i - 1][1] and P[i][1] < P[i + 1][1]]
valleys = [P[0]] + [P[i] for i in range(1, len(P) - 1)
                    if P[i][1] > P[i - 1][1] and P[i][1] > P[i + 1][1]] + [P[-1]]

# Light from the left: every summit splits its slope with a crest line
# going down to the right (lit left of it, shadow right of it); snow above
# the snow line, with a zig-zag lower edge
snow_line = 110
rock_l, rock_d, snow_l, snow_d = (40, 50, 110), (24, 24, 70), (250, 230, 250), (170, 150, 220)
for x in sorted(ridge):
    if not 0 <= x < W:
        continue
    pk = None
    for (vx0, _), (vx1, _) in zip(valleys, valleys[1:]):
        if vx0 <= x <= vx1:
            cand = [p for p in peaks if vx0 <= p[0] <= vx1]
            pk = min(cand, key=lambda p: p[1]) if cand else None
            break
    y0 = ridge[x]
    snow_to = snow_line + abs((x % 8) - 4) + max(0, snow_line - y0) // 3
    for y in range(max(0, y0), min(hz, H)):
        lit = x < (pk[0] + (y - pk[1]) * 0.45 if pk else x + 1)
        if y < snow_to:
            px[x, y] = snow_l if lit else snow_d
        else:
            px[x, y] = rock_l if lit else rock_d
    if 0 <= y0 < H:
        px[x, y0] = snow_l if y0 < snow_to else rock_l

# Lake: the scene mirrored, darker, with horizontal ripples
for y in range(hz, H):
    sy = hz - (y - hz) - 1
    for x in range(W):
        if 0 <= sy:
            k = 0.55 if (y // 2) % 3 else 0.35
            r_, g_, b_ = px[min(W - 1, x + (2 if (y // 3) % 2 else 0)), sy]
            px[x, y] = (int(r_ * k), int(g_ * k), int(b_ * k + 20))
ImageDraw.Draw(img).line((0, hz, W, hz), fill=(255, 150, 220))

# RetroArch's menu (RGUI) wallpaper: the same scene without the title,
# pulled toward the theme's night blue (NIGHT in rootfs/theme/aarkos.theme)
# so that the menu text reads well on it and the menu colours match it.
# RGUI draws at 320x240 and does not scale wallpapers.
if len(sys.argv) > 2:
    wall = img.copy()
    q = wall.load()
    for y in range(H):
        k = 0.30 if y < 96 else 0.38    # share of the scene kept
        for x in range(W):
            q[x, y] = tuple(int(v * k + n * (1 - k)) for v, n in zip(q[x, y], NIGHT))
    wall.save(sys.argv[2])
    print(f"wrote {sys.argv[2]}")

# "aArkOS": chrome letters, dark edge, cyan drop shadow
pts, tw, th = text_pixels("aArkOS", 5)
ox, oy = (W - tw) // 2, 16
edge = (30, 0, 50)
put(ring(pts), ox, oy, edge)
put(pts, ox + 2, oy + 2, (60, 220, 255))
put(ring(pts) - {(x + 2, y + 2) for x, y in pts}, ox, oy, edge)
put(pts, ox, oy, lambda x, y: CHROME[min(len(CHROME) - 1, y * len(CHROME) // th)])

img.resize((W * 2, H * 2), Image.NEAREST).save(out)
print(f"wrote {out}")
