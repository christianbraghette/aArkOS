#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""A4 with a more realistic mountain (pixel art, 320x240 -> 640x480)."""
import math, os, random, sys
sys.argv = [sys.argv[0], sys.argv[1]]
OUT = sys.argv[1]
_src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "splash_opts.py")).read()
_src = _src.split("# ================================================================ round 2")[0]
exec(compile(_src, "splash_opts", "exec"))
from PIL import Image, ImageDraw


def hash2(ix, iy, seed):
    n = (ix * 374761393 + iy * 668265263 + seed * 1442695041) & 0xffffffff
    n = ((n ^ (n >> 13)) * 1274126177) & 0xffffffff
    return ((n ^ (n >> 16)) & 0xffff) / 65535.0


def vnoise(x, y, seed):
    ix, iy = math.floor(x), math.floor(y)
    fx, fy = x - ix, y - iy
    fx, fy = fx * fx * (3 - 2 * fx), fy * fy * (3 - 2 * fy)
    a, b = hash2(ix, iy, seed), hash2(ix + 1, iy, seed)
    c, d = hash2(ix, iy + 1, seed), hash2(ix + 1, iy + 1, seed)
    return (a + (b - a) * fx) * (1 - fy) + (c + (d - c) * fx) * fy


def fbm(x, y, seed, oct=4):
    s, amp, f, norm = 0.0, 1.0, 1.0, 0.0
    for o in range(oct):
        s += amp * vnoise(x * f, y * f, seed + o * 17)
        norm += amp
        amp *= 0.5
        f *= 2.0
    return s / norm


def ridged(x, y, seed, oct=4):
    s, amp, f, norm = 0.0, 1.0, 1.0, 0.0
    for o in range(oct):
        n = 1 - abs(2 * vnoise(x * f, y * f, seed + o * 31) - 1)
        s += amp * n * n
        norm += amp
        amp *= 0.5
        f *= 2.0
    return s / norm


def profile(pts, x0, x1, base, top, rough, seed):
    """Ridge y per x: piecewise-linear summits + fractal roughness that is
    larger on the high parts."""
    ridge = {}
    for x in range(x0, x1 + 1):
        u = (x - x0) / (x1 - x0)
        for (a, ha), (b, hb) in zip(pts, pts[1:]):
            if a <= u <= b:
                h = ha + (hb - ha) * (u - a) / (b - a)
                break
        n = fbm(x * 0.045, 0.5, seed, 5) - 0.5
        ridge[x] = round(base - h * (base - top) + n * rough * (0.4 + h))
    P = [(round(x0 + a * (x1 - x0)), round(base - h * (base - top))) for a, h in pts]
    peaks = [P[i] for i in range(1, len(P) - 1) if P[i][1] < P[i - 1][1] and P[i][1] < P[i + 1][1]]
    return ridge, peaks


def realistic_mountain(img, ridge, peaks, base, top, pal, seed=1, snow_level=0.48):
    """pal: 4 snow tones and 4 rock tones, light to dark."""
    snow, rock = pal
    px = img.load()
    for x in sorted(ridge):
        if not 0 <= x < W:
            continue
        pk = min(peaks, key=lambda p: abs(p[0] - x) + p[1] * 0.6)
        for y in range(max(0, ridge[x]), min(base, H)):
            alt = (base - y) / (base - top)                       # 0 bottom .. 1 top
            # main faces: lit left of the crest going down from the summit
            crest = pk[0] + (y - pk[1]) * (0.35 + 0.25 * fbm(y * 0.05, 3.3, seed))
            light = 0.68 if x < crest else 0.30
            # couloirs and spurs running down the slope (stretched noise)
            gx, gy = x * 0.09 + (y - base) * 0.03, y * 0.022
            r0 = ridged(gx, gy, seed)
            rl = ridged(gx - 0.09, gy, seed)
            rr = ridged(gx + 0.09, gy, seed)
            light += (rl - rr) * 2.2 + (r0 - 0.5) * 0.25
            light += (fbm(x * 0.3, y * 0.3, seed + 9) - 0.5) * 0.25     # texture
            light = min(0.999, max(0.0, light))
            # snow: above the snow line, more in the couloirs, less on
            # steep rock spurs; thin snow fingers below it
            s = alt + (0.5 - r0) * 0.35 + (fbm(x * 0.06, y * 0.06, seed + 5) - 0.5) * 0.3
            tones = snow if s > snow_level else rock
            # 4 tones, ordered dithering between neighbours
            v = (1 - light) * 3
            i = int(v)
            f = v - i
            if i < 3 and f * 16 > BAYER[y % 4][x % 4] + 0.5:
                i += 1
            px[x, y] = tones[min(3, i)]


def far_range(img, base, top, color, seed):
    ridge, _ = profile([(0, 0.3), (0.15, 0.6), (0.3, 0.45), (0.5, 0.8), (0.7, 0.5), (0.85, 0.7), (1, 0.35)],
                       -10, W + 10, base, top, 14, seed)
    px = img.load()
    for x in range(W):
        for y in range(max(0, ridge[x]), base):
            px[x, y] = color


def trees(img, shore, color, seed, density=0.55):
    d = ImageDraw.Draw(img)
    rnd = random.Random(seed)
    d.rectangle((0, shore - 3, W, shore), fill=color)
    x = -4
    while x < W + 4:
        h = rnd.randint(6, 15)
        w = h // 3 + 1
        y0 = shore - 2 - h
        for k in range(h):
            half = int(w * k / h)
            d.line((x - half, y0 + k, x + half, y0 + k), fill=color)
        x += rnd.randint(3, 6) if rnd.random() < density else rnd.randint(7, 14)


def lake(img, hz, tint=20):
    px = img.load()
    for y in range(hz, H):
        sy = hz - (y - hz) - 1
        k = 0.55 if (y // 2) % 3 else 0.38
        shift = 2 if (y // 3) % 2 else 0
        for x in range(W):
            r, g, b = px[min(W - 1, x + shift), max(0, sy)]
            px[x, y] = (int(r * k), int(g * k), min(255, int(b * k + tint)))
    ImageDraw.Draw(img).line((0, hz, W, hz), fill=(255, 150, 220))


SNOW_PINK = [(255, 240, 250), (225, 205, 240), (170, 150, 215), (110, 95, 170)]
ROCK_NIGHT = [(90, 80, 150), (60, 50, 115), (38, 30, 82), (22, 16, 52)]
SNOW_GOLD = [(255, 245, 225), (250, 200, 200), (190, 140, 200), (120, 90, 160)]
ROCK_WARM = [(120, 70, 130), (85, 45, 105), (55, 26, 78), (30, 14, 50)]


def scene(name, sky, sun_at, snow, rock, far, tree_col, seed=1, top=62, snow_level=0.48,
          with_trees=True, hz=150):
    img = Image.new("RGB", (W, H))
    dither_grad(img, 0, hz, sky)
    sun(img, *sun_at)
    far_range(img, hz, hz - 55, far, seed + 40)
    ridge, peaks = profile(ALPINE, -25, W + 25, hz, top, 16, seed)
    realistic_mountain(img, ridge, peaks, hz, top, (snow, rock), seed, snow_level)
    if with_trees:
        trees(img, hz, tree_col, seed)
    lake(img, hz)
    logo(img, 14, 5, shadow=(60, 220, 255))
    save(img, name)


ALPINE = [(0.00, 0.00), (0.40, 1.00), (0.57, 0.52), (0.71, 0.74), (1.00, 0.00)]
LAKE_SKY = [(10, 20, 50), (40, 30, 100), (120, 50, 150), (240, 110, 160), (255, 190, 150)]
WARM_SKY = [(24, 10, 50), (70, 20, 100), (160, 50, 140), (250, 110, 130), (255, 190, 120)]

scene("R1-real-lake", LAKE_SKY, (W // 2 + 42, 98, 36), SNOW_PINK, ROCK_NIGHT, (70, 60, 130), (12, 8, 30))
scene("R2-real-lake-more-snow", LAKE_SKY, (W // 2 + 42, 98, 36), SNOW_PINK, ROCK_NIGHT, (70, 60, 130),
      (12, 8, 30), seed=4, snow_level=0.36)
scene("R3-real-lake-warm", WARM_SKY, (W // 2 + 40, 104, 44), SNOW_GOLD, ROCK_WARM, (120, 60, 130),
      (20, 6, 30), seed=2)
scene("R4-real-lake-no-trees", LAKE_SKY, (W // 2 + 42, 98, 36), SNOW_PINK, ROCK_NIGHT, (70, 60, 130),
      (12, 8, 30), seed=7, with_trees=False)

files = sorted(f for f in os.listdir(OUT) if f.startswith("R") and f.endswith(".png"))
sheet = Image.new("RGB", (2 * 650 + 10, 2 * 505 + 10), (40, 40, 40))
dd = ImageDraw.Draw(sheet)
for i, f in enumerate(files):
    im = Image.open(os.path.join(OUT, f))
    x, y = 10 + (i % 2) * 650, 10 + (i // 2) * 505
    sheet.paste(im, (x, y))
    dd.text((x, y + 483), f[:-4], fill=(230, 230, 230))
sheet.save(os.path.join(OUT, "_sheet-R.png"))
print("ok")
