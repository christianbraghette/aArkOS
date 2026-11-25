#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Draft splash options for the R36S (firmware + system). 320x240 pixel art,
scaled 2x (nearest) to 640x480."""
import math
import os
import random
import sys
from PIL import Image, ImageDraw

OUT = sys.argv[1]
os.makedirs(OUT, exist_ok=True)
W, H = 320, 240

GLYPHS = {
    "A": [".###.", "#...#", "#...#", "#####", "#...#", "#...#", "#...#"],
    "a": [".....", ".....", ".###.", "....#", ".####", "#...#", ".####"],
    "r": [".....", ".....", "#.##.", "##..#", "#....", "#....", "#...."],
    "k": ["#....", "#....", "#...#", "#..#.", "###..", "#..#.", "#...#"],
    "O": [".###.", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."],
    "S": [".####", "#....", "#....", ".###.", "....#", "....#", "####."],
    "R": ["####.", "#...#", "#...#", "####.", "#.#..", "#..#.", "#...#"],
    "3": ["####.", "....#", "....#", ".###.", "....#", "....#", "####."],
    "6": [".###.", "#....", "#....", "####.", "#...#", "#...#", ".###."],
    " ": [".....", ".....", ".....", ".....", ".....", ".....", "....."],
}

BAYER = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]]


def text_mask(s, scale, gap=1):
    """Set of (x, y) pixels of s at scale, and its size."""
    pts = set()
    x0 = 0
    for ch in s:
        g = GLYPHS[ch]
        for gy, row in enumerate(g):
            for gx, c in enumerate(row):
                if c == "#":
                    for dy in range(scale):
                        for dx in range(scale):
                            pts.add((x0 + gx * scale + dx, gy * scale + dy))
        x0 += (5 + gap) * scale
    return pts, x0 - gap * scale, 7 * scale


def put(img, pts, ox, oy, color):
    px = img.load()
    for x, y in pts:
        if 0 <= ox + x < W and 0 <= oy + y < H:
            px[ox + x, oy + y] = color(x, y) if callable(color) else color


def outline(pts, r=1):
    out = set()
    for x, y in pts:
        for dx in range(-r, r + 1):
            for dy in range(-r, r + 1):
                if (x + dx, y + dy) not in pts:
                    out.add((x + dx, y + dy))
    return out


def lerp(a, b, t):
    return tuple(round(p + (q - p) * t) for p, q in zip(a, b))


def dither_grad(img, y0, y1, stops):
    """Vertical gradient between palette stops, ordered dithering (pixel art:
    each pixel is one of two neighbouring stop colours)."""
    px = img.load()
    n = len(stops) - 1
    for y in range(y0, y1):
        t = (y - y0) / max(1, y1 - y0 - 1) * n
        i = min(int(t), n - 1)
        f = t - i
        for x in range(W):
            px[x, y] = stops[i + 1] if f * 16 > BAYER[y % 4][x % 4] + 0.5 else stops[i]


def save(img, name):
    img.resize((W * 2, H * 2), Image.NEAREST).save(os.path.join(OUT, name + ".png"))


def centered(s, scale, y, img, color, shadow=None, edge=None, sx=1, sy=1):
    pts, tw, th = text_mask(s, scale)
    ox = (W - tw) // 2
    if edge:
        put(img, outline(pts), ox, y, edge)
    if shadow:
        put(img, pts, ox + sx * scale // 2 + 1, y + sy * scale // 2 + 1, shadow)
    put(img, pts, ox, y, color)
    return ox, tw, th


# ---------------------------------------------------------------- devices
def device(img, ox, oy, s, body, line, screen, accent):
    """Pixel-art R36S: vertical handheld, screen on top, d-pad, ABXY, two
    sticks, SELECT/START. s = pixel size of one 'cell'."""
    d = ImageDraw.Draw(img)

    def R(x0, y0, x1, y1, f):
        d.rectangle((ox + x0 * s, oy + y0 * s, ox + x1 * s - 1, oy + y1 * s - 1), fill=f)

    R(1, 0, 23, 36, body)
    R(0, 1, 24, 35, body)           # rounded corners
    R(2, 2, 22, 17, line)           # bezel
    R(3, 3, 21, 16, screen)         # screen
    # d-pad
    R(3, 21, 5, 28, line); R(1, 23, 8, 26, line)
    R(4, 22, 5, 27, accent); R(2, 24, 7, 25, accent)
    # ABXY
    for bx, by in ((19, 21), (16, 24), (22, 24), (19, 27)):
        R(bx, by, bx + 2, by + 2, accent)
    # sticks
    R(6, 30, 10, 34, line); R(7, 31, 9, 33, accent)
    R(14, 30, 18, 34, line); R(15, 31, 17, 33, accent)
    # select / start
    R(10, 19, 12, 20, line); R(13, 19, 15, 20, line)


# ---------------------------------------------------------- firmware: F1..F5
def f1():
    img = Image.new("RGB", (W, H))
    centered("R36S", 9, (H - 63) // 2, img, (240, 240, 240), shadow=(60, 60, 70))
    save(img, "F1-block")


def f2():
    img = Image.new("RGB", (W, H))
    s = 3
    device(img, (W - 25 * s) // 2, 40, s, (70, 74, 84), (20, 22, 26), (10, 10, 12), (140, 146, 160))
    centered("R36S", 3, 40 + 37 * s + 14, img, (230, 230, 230))
    save(img, "F2-device")


def f3():
    img = Image.new("RGB", (W, H))
    pts, tw, th = text_mask("R36S", 9)
    ox, oy = (W - tw) // 2, (H - th) // 2
    put(img, outline(pts, 1), ox, oy, (40, 120, 255))
    put(img, outline(outline(pts, 1), 1) - pts, ox, oy, (10, 30, 80))
    save(img, "F3-outline-blue")


def f4():
    img = Image.new("RGB", (W, H))
    pts, tw, th = text_mask("R36S", 9)
    ox, oy = (W - tw) // 2, (H - th) // 2
    bands = [(255, 60, 150), (255, 100, 110), (255, 150, 70), (255, 210, 60),
             (90, 230, 200), (60, 160, 255), (130, 90, 255)]

    # retro 80s: one colour per glyph row, thin dark gap under each
    put(img, {p for p in pts if p[1] % 9 != 8}, ox, oy, lambda x, y: bands[y // 9])
    save(img, "F4-stripes")


def f5():
    img = Image.new("RGB", (W, H))
    s = 2
    dw = 25 * s
    pts, tw, th = text_mask("R36S", 6)
    total = dw + 16 + tw
    x0 = (W - total) // 2
    device(img, x0, (H - 37 * s) // 2, s, (200, 200, 205), (0, 0, 0), (30, 60, 140), (0, 0, 0))
    put(img, pts, x0 + dw + 16, (H - th) // 2, (220, 220, 225))
    d = ImageDraw.Draw(img)
    d.line((x0 + dw + 16, (H + th) // 2 + 6, x0 + total - 1, (H + th) // 2 + 6), fill=(40, 120, 255))
    save(img, "F5-icon-and-name")


# ------------------------------------------------------ vaporwave helpers
SKY = [(18, 6, 40), (52, 14, 84), (110, 24, 120), (190, 40, 130), (250, 90, 120), (255, 160, 110)]
NIGHT = [(2, 2, 12), (10, 6, 34), (30, 10, 64), (60, 16, 90)]


def sun(img, cx, cy, r, top=(255, 230, 90), bottom=(255, 60, 150), stripes=True):
    px = img.load()
    for y in range(cy - r, cy + r + 1):
        t = (y - (cy - r)) / (2 * r)
        # gaps: none at the top, thicker towards the bottom
        if stripes and t > 0.3:
            k = int((t - 0.3) * 16)
            period = 7
            if (y - cy) % period < 1 + k // 2:
                continue
        c = lerp(top, bottom, t)
        w = int(math.sqrt(max(0, r * r - (y - cy) ** 2)))
        for x in range(cx - w, cx + w + 1):
            if 0 <= x < W and 0 <= y < H:
                px[x, y] = c


def grid(img, y0, color, bg=(10, 2, 24), vlines=14):
    d = ImageDraw.Draw(img)
    d.rectangle((0, y0, W, H), fill=bg)
    # horizontals: perspective spacing
    for i in range(1, 30):
        y = y0 + int((i ** 2) * 0.55)
        if y >= H:
            break
        d.line((0, y, W, y), fill=color)
    d.line((0, y0, W, y0), fill=color)
    cx = W // 2
    for i in range(-vlines, vlines + 1):
        d.line((cx + i * 6, y0, cx + i * 60, H), fill=color)


def monte_rosa(span_x0, span_x1, base, top, pts=None):
    """Height profile of a broad massif with several summits (Lyskamm's twin
    tops, the cluster of 4000ers, Dufourspitze the highest, Nordend), as
    seen from the Italian side. Returns ridge y per x."""
    # (relative x, relative height)
    pts = pts or [(0.00, 0.05), (0.08, 0.30), (0.14, 0.42), (0.19, 0.62), (0.22, 0.58),
           (0.26, 0.66), (0.31, 0.55), (0.36, 0.63), (0.41, 0.72), (0.45, 0.68),
           (0.50, 0.82), (0.54, 0.78), (0.58, 1.00), (0.62, 0.90), (0.66, 0.95),
           (0.72, 0.70), (0.80, 0.55), (0.88, 0.35), (1.00, 0.05)]
    ridge = {}
    for x in range(span_x0, span_x1 + 1):
        u = (x - span_x0) / (span_x1 - span_x0)
        for (a, ha), (b, hb) in zip(pts, pts[1:]):
            if a <= u <= b:
                h = ha + (hb - ha) * (u - a) / (b - a)
                break
        ridge[x] = round(base - h * (base - top))
    # peaks and valleys in pixels: (x, y)
    P = [(round(span_x0 + a * (span_x1 - span_x0)), round(base - h * (base - top))) for a, h in pts]
    peaks = [P[i] for i in range(1, len(P) - 1) if P[i][1] < P[i - 1][1] and P[i][1] < P[i + 1][1]]
    valleys = [P[0]] + [P[i] for i in range(1, len(P) - 1)
                        if P[i][1] > P[i - 1][1] and P[i][1] > P[i + 1][1]] + [P[-1]]
    return ridge, (peaks, valleys)


def draw_massif(img, ridge, base, snow_line, rock_l, rock_d, snow_l, snow_d, pv):
    """Pixel-art mountains, light from the left: every summit splits its
    slope with a crest line going down to the right; left of it lit, right
    of it in shadow. Snow above snow_line, with a zig-zag lower edge."""
    peaks, valleys = pv
    px = img.load()
    for x in sorted(ridge):
        if not 0 <= x < W:
            continue
        # the summit this column belongs to: between the valleys around it
        pk = None
        for (vx0, _), (vx1, _) in zip(valleys, valleys[1:]):
            if vx0 <= x <= vx1:
                cand = [p for p in peaks if vx0 <= p[0] <= vx1]
                pk = min(cand, key=lambda p: p[1]) if cand else None
                break
        y0 = ridge[x]
        zig = abs((x % 8) - 4)                       # 0..4 triangle wave
        snow_to = snow_line + zig + max(0, snow_line - y0) // 3
        for y in range(max(0, y0), min(base, H)):
            crest = pk[0] + (y - pk[1]) * 0.45 if pk else x + 1
            lit = x < crest
            if y < snow_to:
                c = snow_l if lit else snow_d
            else:
                c = rock_l if lit else rock_d
            px[x, y] = c
        if 0 <= y0 < H:
            px[x, y0] = snow_l if y0 < snow_to else rock_l   # bright rim


# --------------------------------------------------------- system: S1..S5
CHROME = [(120, 255, 255), (230, 255, 255), (255, 255, 255), (255, 160, 230), (220, 60, 200)]


def chrome(th):
    def col(x, y):
        return CHROME[min(len(CHROME) - 1, y * len(CHROME) // th)]
    return col


def logo(img, y, scale=6, edge=(30, 0, 50), shadow=(255, 40, 160)):
    pts, tw, th = text_mask("aArkOS", scale)
    ox = (W - tw) // 2
    put(img, outline(pts, 1), ox, y, edge)
    put(img, pts, ox + 2, y + 2, shadow)
    put(img, outline(pts, 1) - {(x + 2, yy + 2) for x, yy in pts}, ox, y, edge)
    put(img, pts, ox, y, chrome(th))


def s1():
    img = Image.new("RGB", (W, H))
    hz = 150
    dither_grad(img, 0, hz, SKY)
    sun(img, W // 2, hz - 34, 52)
    grid(img, hz, (255, 50, 200))
    logo(img, 22)
    save(img, "S1-sunset-grid")


def s2():
    img = Image.new("RGB", (W, H))
    hz = 168
    dither_grad(img, 0, hz, SKY)
    sun(img, W // 2 + 20, 100, 46)
    ridge, pv = monte_rosa(-10, W + 10, hz, 70)
    draw_massif(img, ridge, hz, 120, (70, 30, 110), (40, 14, 70), (255, 220, 250), (190, 140, 230), pv)
    grid(img, hz, (255, 50, 200), vlines=16)
    logo(img, 14, 5)
    save(img, "S2-monte-rosa-sunset")


def s3():
    img = Image.new("RGB", (W, H))
    hz = 165
    dither_grad(img, 0, hz, NIGHT)
    rnd = random.Random(3)
    px = img.load()
    for _ in range(90):
        x, y = rnd.randrange(W), rnd.randrange(hz - 40)
        px[x, y] = rnd.choice([(255, 255, 255), (150, 220, 255), (255, 150, 230)])
    ridge, pv = monte_rosa(0, W - 1, hz, 72)
    d = ImageDraw.Draw(img)
    d.polygon([(x, ridge[x]) for x in sorted(ridge)] + [(W - 1, hz), (0, hz)], fill=(8, 4, 24))
    # wireframe: ridge line + contour lines
    for k in range(1, 6):
        pts = [(x, ridge[x] + (hz - ridge[x]) * k // 6) for x in sorted(ridge)]
        d.line(pts, fill=(120, 30, 160))
    d.line([(x, ridge[x]) for x in sorted(ridge)], fill=(80, 255, 255))
    grid(img, hz, (80, 255, 255), bg=(4, 2, 14))
    pts, tw, th = text_mask("aArkOS", 6)
    ox = (W - tw) // 2
    put(img, pts, ox - 2, 20, (80, 255, 255))
    put(img, pts, ox + 2, 20, (255, 40, 180))
    put(img, pts, ox, 20, (255, 255, 255))
    save(img, "S3-monte-rosa-night-wireframe")


def s4():
    img = Image.new("RGB", (W, H))
    # small emblem: striped sun behind a 3-peak mountain, framed
    cx, cy = W // 2, 82
    sun(img, cx, cy, 30)
    ridge, pv = monte_rosa(cx - 40, cx + 40, cy + 30, cy - 10)
    draw_massif(img, ridge, cy + 30, cy + 2, (90, 40, 140), (50, 20, 90), (255, 230, 255), (200, 150, 240), pv)
    d = ImageDraw.Draw(img)
    d.line((cx - 44, cy + 30, cx + 44, cy + 30), fill=(255, 50, 200))
    pts, tw, th = text_mask("aArkOS", 5)
    ox, oy = (W - tw) // 2, 140
    put(img, pts, ox - 1, oy, (40, 220, 255))
    put(img, pts, ox + 1, oy, (255, 40, 170))
    put(img, pts, ox, oy, (250, 250, 255))
    # scanlines
    px = img.load()
    for y in range(1, H, 2):
        for x in range(W):
            r, g, b = px[x, y]
            px[x, y] = (r * 3 // 4, g * 3 // 4, b * 3 // 4)
    save(img, "S4-minimal-emblem")


def s5():
    img = Image.new("RGB", (W, H))
    hz = 150
    dither_grad(img, 0, hz, [(10, 20, 50), (40, 30, 100), (120, 50, 150), (240, 110, 160), (255, 190, 150)])
    sun(img, W // 2 - 30, 105, 40, stripes=False)
    ridge, pv = monte_rosa(-10, W + 10, hz, 62)
    draw_massif(img, ridge, hz, 110, (40, 50, 110), (24, 24, 70), (250, 230, 250), (170, 150, 220), pv)
    # lake: mirrored, darker, with horizontal ripples
    px = img.load()
    for y in range(hz, H):
        sy = hz - (y - hz) - 1
        for x in range(W):
            if 0 <= sy:
                r, g, b = px[x, sy]
                k = 0.55 if (y // 2) % 3 else 0.35
                xx = x + (2 if (y // 3) % 2 else 0)
                r, g, b = px[min(W - 1, xx), sy]
                px[x, y] = (int(r * k), int(g * k), int(b * k + 20))
    d = ImageDraw.Draw(img)
    d.line((0, hz, W, hz), fill=(255, 150, 220))
    logo(img, 16, 5, shadow=(60, 220, 255))
    save(img, "S5-monte-rosa-lake")




# ================================================================ round 2
GLYPHS.update({
    "G": [".####", "#....", "#....", "#.###", "#...#", "#...#", ".###."],
    "M": ["#...#", "##.##", "#.#.#", "#.#.#", "#...#", "#...#", "#...#"],
    "E": ["#####", "#....", "#....", "####.", "#....", "#....", "#####"],
    "C": [".####", "#....", "#....", "#....", "#....", "#....", ".####"],
    "N": ["#...#", "##..#", "#.#.#", "#..##", "#...#", "#...#", "#...#"],
    "L": ["#....", "#....", "#....", "#....", "#....", "#....", "#####"],
})

# A mountain like the one of Alpine Linux' logo: a big summit and a lower
# one on its right, straight faces
ALPINE = [(0.00, 0.00), (0.40, 1.00), (0.57, 0.52), (0.71, 0.74), (1.00, 0.00)]
BANDS = [(255, 60, 150), (255, 100, 110), (255, 150, 70), (255, 210, 60),
         (90, 230, 200), (60, 160, 255), (130, 90, 255)]


def rainbow(img, s, scale, ox, oy):
    pts, tw, th = text_mask(s, scale)
    put(img, {p for p in pts if p[1] % scale != scale - 1 or scale < 3}, ox, oy,
        lambda x, y: BANDS[y // scale])
    return tw, th


def game_console(name, scale=6, small=4, align="middle", word=(240, 240, 240),
                 shadow=(60, 60, 70)):
    """GAME over CONSOLE (F1 style); R36S (F4 style) in the space right of
    GAME, which is 3 letters shorter than CONSOLE."""
    img = Image.new("RGB", (W, H))
    g, gw, gh = text_mask("GAME", scale)
    c, cw, ch = text_mask("CONSOLE", scale)
    r, rw, rh = text_mask("R36S", small)
    lead = 3 * scale                               # gap between the lines
    total_h = gh + lead + ch
    ox, oy = (W - cw) // 2, (H - total_h) // 2
    for pts, y in ((g, oy), (c, oy + gh + lead)):
        put(img, pts, ox + scale // 2 + 1, y + scale // 2 + 1, shadow)
        put(img, pts, ox, y, word)
    # R36S right-aligned with CONSOLE, in the room next to GAME
    rx = ox + cw - rw
    ry = {"top": oy, "middle": oy + (gh - rh) // 2, "bottom": oy + gh - rh}[align]
    rainbow(img, "R36S", small, rx, ry)
    save(img, name)


def mountain_scene(name, sky, sun_at, mtn, snow, rock, grid_col=None, lake=False,
                   stars=False, wire=None, text="chrome", text_y=14, text_scale=5,
                   hz=168, top=64, x0=-20, x1=W + 20):
    img = Image.new("RGB", (W, H))
    dither_grad(img, 0, hz, sky)
    px = img.load()
    if stars:
        rnd = random.Random(3)
        for _ in range(90):
            x, y = rnd.randrange(W), rnd.randrange(hz - 50)
            px[x, y] = rnd.choice([(255, 255, 255), (150, 220, 255), (255, 150, 230)])
    if sun_at:
        sun(img, *sun_at)
    ridge, pv = monte_rosa(x0, x1, hz, top, ALPINE)
    if wire:
        d = ImageDraw.Draw(img)
        d.polygon([(x, ridge[x]) for x in sorted(ridge)] + [(x1, hz), (x0, hz)], fill=(8, 4, 24))
        for k in range(1, 7):
            d.line([(x, ridge[x] + (hz - ridge[x]) * k // 7) for x in sorted(ridge)], fill=wire[1])
        # crest lines of the two summits
        for (pxk, pyk) in pv[0]:
            d.line((pxk, pyk, pxk + (hz - pyk) * 0.45, hz), fill=wire[1])
        d.line([(x, ridge[x]) for x in sorted(ridge)], fill=wire[0])
    else:
        draw_massif(img, ridge, hz, hz - (hz - top) * 2 // 3, rock[0], rock[1], snow[0], snow[1], pv)
    if lake:
        for y in range(hz, H):
            sy = hz - (y - hz) - 1
            for x in range(W):
                k = 0.55 if (y // 2) % 3 else 0.35
                xx = x + (2 if (y // 3) % 2 else 0)
                r, g, b = px[min(W - 1, xx), max(0, sy)]
                px[x, y] = (int(r * k), int(g * k), int(b * k + 20))
        ImageDraw.Draw(img).line((0, hz, W, hz), fill=(255, 150, 220))
    elif grid_col:
        grid(img, hz, grid_col, bg=(10, 2, 24) if not wire else (4, 2, 14), vlines=16)
    if text == "chrome":
        logo(img, text_y, text_scale)
    elif text == "split":
        pts, tw, th = text_mask("aArkOS", text_scale)
        ox = (W - tw) // 2
        put(img, pts, ox - 2, text_y, (80, 255, 255))
        put(img, pts, ox + 2, text_y, (255, 40, 180))
        put(img, pts, ox, text_y, (255, 255, 255))
    save(img, name)


def emblem(name, badge=False):
    img = Image.new("RGB", (W, H))
    cx, cy = W // 2, 84
    d = ImageDraw.Draw(img)
    if badge:
        # rounded badge in Alpine-ish blue, vaporwave rim
        d.rounded_rectangle((cx - 46, cy - 40, cx + 46, cy + 40), 14, fill=(13, 89, 127), outline=(255, 60, 190))
        sun(img, cx + 6, cy - 2, 24)
        ridge, pv = monte_rosa(cx - 40, cx + 40, cy + 30, cy - 18, ALPINE)
        draw_massif(img, ridge, cy + 31, cy - 2, (40, 120, 170), (20, 70, 110), (255, 255, 255), (190, 220, 240), pv)
    else:
        sun(img, cx + 6, cy - 4, 30)
        ridge, pv = monte_rosa(cx - 46, cx + 46, cy + 30, cy - 20, ALPINE)
        draw_massif(img, ridge, cy + 30, cy, (90, 40, 140), (50, 20, 90), (255, 230, 255), (200, 150, 240), pv)
        d.line((cx - 50, cy + 30, cx + 50, cy + 30), fill=(255, 50, 200))
    pts, tw, th = text_mask("aArkOS", 5)
    ox, oy = (W - tw) // 2, 146
    put(img, pts, ox - 1, oy, (40, 220, 255))
    put(img, pts, ox + 1, oy, (255, 40, 170))
    put(img, pts, ox, oy, (250, 250, 255))
    px = img.load()
    for y in range(1, H, 2):
        for x in range(W):
            r, g, b = px[x, y]
            px[x, y] = (r * 3 // 4, g * 3 // 4, b * 3 // 4)
    save(img, name)


LAKE_SKY = [(10, 20, 50), (40, 30, 100), (120, 50, 150), (240, 110, 160), (255, 190, 150)]
ALPINE_SKY = [(4, 20, 44), (13, 60, 110), (60, 70, 150), (170, 70, 160), (255, 110, 150)]

game_console("G1-game-console-middle", align="middle")
game_console("G2-game-console-bottom", align="bottom")
game_console("G3-game-console-top", align="top")
game_console("G4-game-console-big", scale=6, small=4, align="bottom", word=(255, 255, 255), shadow=(40, 120, 255))

mountain_scene("A1-alpine-sunset", SKY, (W // 2 - 20, 92, 46), None,
               ((255, 220, 250), (190, 140, 230)), ((70, 30, 110), (40, 14, 70)), grid_col=(255, 50, 200))
mountain_scene("A2-alpine-night-wireframe", NIGHT, None, None, None, None, grid_col=(80, 255, 255),
               stars=True, wire=((80, 255, 255), (120, 30, 160)), text="split", text_y=20, text_scale=6, hz=165, top=70)
emblem("A3-alpine-minimal-emblem")
mountain_scene("A4-alpine-lake", LAKE_SKY, (W // 2 + 40, 100, 38), None,
               ((250, 230, 250), (170, 150, 220)), ((40, 50, 110), (24, 24, 70)), lake=True, hz=150, top=58)
mountain_scene("A5-alpine-blue-sunset", ALPINE_SKY, (W // 2 - 20, 96, 44), None,
               ((255, 255, 255), (180, 210, 240)), ((20, 90, 140), (10, 50, 90)), grid_col=(255, 60, 190))
emblem("A6-alpine-badge", badge=True)

for prefix in ("G", "A"):
    files = sorted(f for f in os.listdir(OUT) if f.startswith(prefix) and f.endswith(".png"))
    sheet = Image.new("RGB", (3 * 330 + 10, 2 * 265 + 10), (40, 40, 40))
    d = ImageDraw.Draw(sheet)
    for i, f in enumerate(files):
        im = Image.open(os.path.join(OUT, f)).resize((320, 240), Image.NEAREST)
        x, y = 10 + (i % 3) * 330, 10 + (i // 3) * 265
        sheet.paste(im, (x, y))
        d.text((x, y + 243), f[:-4], fill=(230, 230, 230))
    sheet.save(os.path.join(OUT, f"_sheet-{prefix}.png"))
print("ok")
