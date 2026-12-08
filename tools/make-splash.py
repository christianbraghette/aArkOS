#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Generate the default 640x480 system splash of aArkOS (splash.png).

Pixel art drawn at 320x240 and scaled 2x. The splash is a small emblem, a
striped vaporwave sun behind the Monte Rosa massif, with "aArkOS" under
it and room below that for the system's messages (logical y 185-225:
r36s-sysmenu's "Powering off…", Pegasus's loading screen). The second
file, RetroArch's menu wallpaper, is a scene: the sunset over the massif
over the vaporwave wireframe floor of Home's background, darkened (Home
draws it as its background).

Usage: tools/make-splash.py [rootfs/splash.png [rootfs/rgui/aarkos-wallpaper.png]]

Replace rootfs/splash.png with any 640x480 image of your own; build.sh converts
it to the PPM format busybox fbsplash needs. Keep the bottom free: the
messages are drawn there.
"""
import math
import sys
from PIL import Image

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

def sun(px, cx, cy, r, stripes=False):
    """a sun, yellow into pink; striped: gaps from 30% down, thicker
    toward the bottom"""
    for y in range(cy - r, cy + r + 1):
        t = (y - (cy - r)) / (2 * r)
        if stripes and t > 0.3 and (y - cy) % 7 < 1 + int((t - 0.3) * 16) // 2:
            continue
        c = lerp((255, 230, 90), (255, 60, 150), t)
        w = int(math.sqrt(max(0, r * r - (y - cy) ** 2)))
        for x in range(cx - w, cx + w + 1):
            if 0 <= x < W and 0 <= y < H:
                px[x, y] = c


def massif(px, x0, x1, base, top, snow_line, rock_l, rock_d, snow_l, snow_d):
    """Monte Rosa between x0 and x1, from base up to top. Light from the
    left: every summit splits its slope with a crest line going down to the
    right (lit left of it, shadow right of it); snow above the snow line,
    with a zig-zag lower edge"""
    ridge = {}
    for x in range(x0, x1 + 1):
        u = (x - x0) / (x1 - x0)
        for (a, ha), (b, hb) in zip(MONTE_ROSA, MONTE_ROSA[1:]):
            if a <= u <= b:
                h = ha + (hb - ha) * (u - a) / (b - a)
                break
        ridge[x] = round(base - h * (base - top))
    P = [(round(x0 + a * (x1 - x0)), round(base - h * (base - top))) for a, h in MONTE_ROSA]
    peaks = [P[i] for i in range(1, len(P) - 1) if P[i][1] < P[i - 1][1] and P[i][1] < P[i + 1][1]]
    valleys = [P[0]] + [P[i] for i in range(1, len(P) - 1)
                        if P[i][1] > P[i - 1][1] and P[i][1] > P[i + 1][1]] + [P[-1]]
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
        for y in range(max(0, y0), min(base, H)):
            lit = x < (pk[0] + (y - pk[1]) * 0.45 if pk else x + 1)
            if y < snow_to:
                px[x, y] = snow_l if lit else snow_d
            else:
                px[x, y] = rock_l if lit else rock_d
        if 0 <= y0 < H:
            px[x, y0] = snow_l if y0 < snow_to else rock_l


# The scene of the wallpaper: the sunset over the massif
sun(px, W // 2 - 30, 105, 40)
massif(px, -10, W + 10, hz, 62, 110, (40, 50, 110), (24, 24, 70), (250, 230, 250), (170, 150, 220))

# The floor: the vaporwave grid of Home's background (src/ui/src/pocket/
# paint.rs floor(), the same colours and measures) over the lake, and the
# same snowflakes (snow()), so that the splash, Home and RetroArch's menu
# share one scene. Colours of rootfs/theme/aarkos.theme.
INDIGO, PURPLE = (0x28, 0x1e, 0x64), (0x78, 0x32, 0x96)
PINK, PINK_LIP = (0xff, 0x96, 0xdc), (0xc8, 0x50, 0x9a)
SNOW, LAVENDER = (0xfa, 0xe6, 0xfa), (0xaa, 0x96, 0xdc)


def line_pts(x0, y0, x1, y1):
    """the pixels of a line (Bresenham), as Home's floor() draws them"""
    dx, dy = abs(x1 - x0), -abs(y1 - y0)
    sx, sy = (1 if x0 < x1 else -1), (1 if y0 < y1 else -1)
    err = dx + dy
    while True:
        yield x0, y0
        if x0 == x1 and y0 == y1:
            return
        e2 = 2 * err
        if e2 >= dy:
            err += dy
            x0 += sx
        if e2 <= dx:
            err += dx
            y0 += sy


def fade(horizon, y):
    """the colour of the floor's lines at row y: PURPLE at the horizon into
    PINK_LIP, then PINK at the bottom (paint.rs fade(), the same rounding)"""
    t = (y - horizon) / (H - horizon)
    a, b, f = (PURPLE, PINK_LIP, t / 0.45) if t < 0.45 else (PINK_LIP, PINK, (t - 0.45) / 0.55)
    f = min(max(f, 0.0), 1.0)
    return tuple(int(p + (q - p) * f + 0.5) for p, q in zip(a, b))


def floor(px, horizon):
    """the vaporwave floor (Home's: src/ui/src/pocket/paint.rs floor()): a
    perspective wireframe from the horizon down, horizontal lines closer
    together toward it, 33 lines fanning out from under it; PINK lines
    fading smoothly into PURPLE toward the horizon (fade()), over INDIGO
    into NIGHT"""
    fh = H - horizon
    stops = [INDIGO, NIGHT, NIGHT]
    for y in range(horizon, H):
        t = min(max((y - horizon) / max(fh - 1, 1), 0.0), 1.0) * 2
        i = min(int(t), 1)
        f = t - i
        for x in range(W):
            px[x, y] = stops[i + 1] if f * 16 > BAYER[y & 3][x & 3] + 0.5 else stops[i]

    def col(y):
        return fade(horizon, y)
    for i in range(1, 30):
        y = horizon + int(i * i * 0.55)
        if y >= H:
            break
        for x in range(W):
            px[x, y] = col(y)
    for x in range(W):
        px[x, horizon] = col(horizon)
    cx = W // 2
    for i in range(-16, 17):
        for x, y in line_pts(cx + i * 6, horizon, cx + i * 60, H):
            if 0 <= x < W and 0 <= y < H:
                px[x, y] = col(y)


def snow(px):
    seed = 7
    for _ in range(70):
        seed = (seed * 1103515245 + 12345) & 0x7fffffff
        x, y = seed % W, (seed >> 9) % H
        px[x, y] = SNOW if seed & 0x100 else LAVENDER
        if seed & 0x600 == 0 and x + 1 < W:
            px[x + 1, y] = SNOW


# RetroArch's menu (RGUI) wallpaper: Home's background without its veil
# (Home adds it): the scene pulled toward the theme's night blue so that
# the menu text reads well on it, then the floor and the snow. RGUI draws
# at 320x240 and does not scale wallpapers.
if len(sys.argv) > 2:
    wall = img.copy()
    q = wall.load()
    k = 0.38    # share of the scene kept, the same everywhere
    for y in range(hz):
        for x in range(W):
            q[x, y] = tuple(int(v * k + n * (1 - k)) for v, n in zip(q[x, y], NIGHT))
    floor(q, hz)
    snow(q)
    wall.save(sys.argv[2])
    print(f"wrote {sys.argv[2]}")

# The splash: the emblem on black, a striped sun behind the massif on a
# pink horizon line, "aArkOS" in white with a cyan and a pink fringe, then
# scanlines (every other row darker)
img = Image.new("RGB", (W, H))
px = img.load()
cx, cy = W // 2, 82
sun(px, cx, cy, 30, stripes=True)
massif(px, cx - 40, cx + 40, cy + 30, cy - 10, cy + 2,
       (90, 40, 140), (50, 20, 90), (255, 230, 255), (200, 150, 240))
for x in range(cx - 44, cx + 45):
    px[x, cy + 30] = (255, 50, 200)
pts, tw, th = text_pixels("aArkOS", 5)
ox, oy = (W - tw) // 2, 140
put(pts, ox - 1, oy, (40, 220, 255))
put(pts, ox + 1, oy, (255, 40, 170))
put(pts, ox, oy, (250, 250, 255))
for y in range(1, H, 2):
    for x in range(W):
        px[x, y] = tuple(v * 3 // 4 for v in px[x, y])

img.resize((W * 2, H * 2), Image.NEAREST).save(out)
print(f"wrote {out}")
