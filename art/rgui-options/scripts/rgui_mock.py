#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""RGUI mockups (320x240 -> 640x480) in the palette of the aArkOS splashes."""
import math, os, random, sys
from PIL import Image, ImageDraw, ImageFont

OUT = sys.argv[1]
os.makedirs(OUT, exist_ok=True)
W, H = 320, 240
MONO = ImageFont.truetype("/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf", 9)
BAYER = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]]

# the S5 splash, drawn by tools/make-splash.py
SPLASH = os.path.join(os.path.dirname(__file__), "s5.png")


def hexc(h):
    return tuple(int(h[i:i + 2], 16) for i in (1, 3, 5))


def dim(c, k):
    return tuple(int(v * k) for v in c)


def wallpaper_lake(k=0.5):
    """S5 without the title, the sky above the mountains flattened."""
    s5 = Image.open(SPLASH).convert("RGB").resize((W, H), Image.NEAREST)
    px = s5.load()
    for y in range(0, 58):                  # remove the logo: repaint the sky rows
        for x in range(W):
            px[x, y] = px[x, 58 + (y % 4)]
    img = Image.new("RGB", (W, H))
    q = img.load()
    for y in range(H):
        f = k if y > 95 else k * 0.8
        for x in range(W):
            q[x, y] = dim(px[x, y], f)
    return img


def wallpaper_grid(bg, line):
    img = Image.new("RGB", (W, H), bg)
    d = ImageDraw.Draw(img)
    hz = 170
    for i in range(1, 30):
        y = hz + int((i ** 2) * 0.5)
        if y >= H:
            break
        d.line((0, y, W, y), fill=line)
    d.line((0, hz, W, hz), fill=line)
    for i in range(-16, 17):
        d.line((W // 2 + i * 6, hz, W // 2 + i * 60, H), fill=line)
    # dim ridge silhouette of the Monte Rosa on the horizon
    pts = [(0.00, 0.05), (0.08, 0.30), (0.14, 0.42), (0.19, 0.62), (0.22, 0.58), (0.26, 0.66),
           (0.31, 0.55), (0.36, 0.63), (0.41, 0.72), (0.45, 0.68), (0.50, 0.82), (0.54, 0.78),
           (0.58, 1.00), (0.62, 0.90), (0.66, 0.95), (0.72, 0.70), (0.80, 0.55), (0.88, 0.35), (1.00, 0.05)]
    poly = [(a * W, hz - h * 40) for a, h in pts] + [(W, hz), (0, hz)]
    d.polygon(poly, fill=dim(line, 0.25))
    d.line([(a * W, hz - h * 40) for a, h in pts], fill=dim(line, 0.6))
    return img


def wallpaper_pattern(dark, light):
    """RGUI's own background: dark/light pixel pattern (no image)."""
    img = Image.new("RGB", (W, H), dark)
    px = img.load()
    for y in range(H):
        for x in range(W):
            if (x + y) % 4 == 0:
                px[x, y] = light
    return img


def text(d, xy, s, col, shadow=None):
    if shadow:
        d.text((xy[0] + 1, xy[1] + 1), s, font=MONO, fill=shadow)
    d.text(xy, s, font=MONO, fill=col)


def particles(img, col, kind, seed=1):
    px = img.load()
    rnd = random.Random(seed)
    for _ in range(70):
        x, y = rnd.randrange(W), rnd.randrange(H)
        if kind == "snow":
            px[x, y] = col
            if rnd.random() < 0.3 and x + 1 < W:
                px[x + 1, y] = col
        else:
            px[x, y] = col if rnd.random() < 0.6 else dim(col, 0.5)


def thumb(img, x0, y0, w, h, pal):
    """Placeholder box art: a little pixel scene."""
    d = ImageDraw.Draw(img)
    d.rectangle((x0, y0, x0 + w, y0 + h), fill=pal[0], outline=pal[3])
    d.rectangle((x0 + 4, y0 + 4, x0 + w - 4, y0 + 18), fill=pal[1])
    d.text((x0 + 8, y0 + 6), "SUPER", font=MONO, fill=pal[2])
    for i in range(6):
        d.rectangle((x0 + 6 + i * 9, y0 + h - 20 - (i % 3) * 8, x0 + 12 + i * 9, y0 + h - 6), fill=pal[3])
    d.ellipse((x0 + w // 2 - 10, y0 + 28, x0 + w // 2 + 10, y0 + 48), fill=pal[2])


MAIN = [("Load Content", ""), ("Playlists", ""), ("Favorites", ""), ("History", ""),
        ("Settings", ""), ("Tools", ""), ("Information", ""), ("Quit", "")]
GAMES = [("Chrono Trigger", ""), ("Donkey Kong Country", ""), ("F-Zero", ""),
         ("Mega Man X", ""), ("Secret of Mana", ""), ("Super Mario World", ""),
         ("Super Metroid", ""), ("Zelda - A Link to the Past", "")]
SETTINGS = [("Menu Swap OK & Cancel", "OFF"), ("Show Clock", "ON"), ("Show Battery", "ON"),
            ("Particle Effect", "Snow"), ("Thumbnails", "Boxart"), ("Brightness", "70%"),
            ("Performance", "Balanced"), ("Shutdown", "")]


def screen(name, wall, pal, title, rows, sel, footer, part=None, thumbs=False):
    img = wall.copy()
    if part:
        particles(img, pal["particle"], part)
    d = ImageDraw.Draw(img)
    # border lines under the title and above the footer
    d.line((6, 18, W - 7, 18), fill=pal["border_l"])
    d.line((6, 19, W - 7, 19), fill=pal["border_d"])
    d.line((6, H - 20, W - 7, H - 20), fill=pal["border_l"])
    d.line((6, H - 19, W - 7, H - 19), fill=pal["border_d"])
    sh = pal["shadow"]
    tw = d.textlength(title, font=MONO)
    text(d, ((W - tw) // 2, 5), title, pal["title"], sh)
    text(d, (8, 5), "87%", pal["normal"], sh)
    text(d, (W - 8 - d.textlength("21:47", font=MONO), 5), "21:47", pal["normal"], sh)
    right = W - 8 if not thumbs else 200
    for i, (label, value) in enumerate(rows):
        y = 26 + i * 12
        col = pal["hover"] if i == sel else pal["normal"]
        text(d, (8, y), (">" if i == sel else " ") + " " + label, col, sh)
        if value:
            text(d, (right - d.textlength(value, font=MONO), y), value, col, sh)
    text(d, (8, H - 15), footer, pal["normal"], sh)
    if thumbs:
        thumb(img, 214, 30, 96, 120, [pal["bg_d"], pal["hover"], pal["title"], pal["border_l"]])
    img.resize((W * 2, H * 2), Image.NEAREST).save(os.path.join(OUT, name + ".png"))


PALETTES = {
    "M1-night-lake": dict(bg_d=hexc("#0A1432"), bg_l=hexc("#281E64"), normal=hexc("#FAE6FA"),
                          hover=hexc("#FF96DC"), title=hexc("#78FFFF"), border_l=hexc("#3C78FF"),
                          border_d=hexc("#0A1E50"), shadow=hexc("#1E0032"), particle=hexc("#FAE6FA")),
    "M2-neon-grid": dict(bg_d=hexc("#0A0218"), bg_l=hexc("#1E0A3C"), normal=hexc("#E6F0FF"),
                         hover=hexc("#50FFFF"), title=hexc("#FF3CB4"), border_l=hexc("#FF32C8"),
                         border_d=hexc("#3C0A50"), shadow=hexc("#000000"), particle=hexc("#96DCFF")),
    "M3-pattern": dict(bg_d=hexc("#0A1432"), bg_l=hexc("#1E2860"), normal=hexc("#FAE6FA"),
                       hover=hexc("#FFD25A"), title=hexc("#FF96DC"), border_l=hexc("#3C78FF"),
                       border_d=hexc("#0A1E50"), shadow=hexc("#050A1E"), particle=hexc("#FAE6FA")),
}
walls = {
    "M1-night-lake": (wallpaper_lake(0.3), "snow"),
    "M2-neon-grid": (wallpaper_grid(hexc("#0A0218"), hexc("#B4289C")), "stars"),
    "M3-pattern": (wallpaper_pattern(hexc("#0A1432"), hexc("#1E2860")), None),
}
for name, pal in PALETTES.items():
    wall, part = walls[name]
    screen(name + "-a-main", wall, pal, "aArkOS", MAIN, 1, "RetroArch 1.22.2", part)
    screen(name + "-b-games", wall, pal, "Super Nintendo", GAMES, 5, "8 games  -  snes9x", part, thumbs=True)
    screen(name + "-c-settings", wall, pal, "Quick Settings", SETTINGS, 3, "A: change   B: back", part)

files = sorted(f for f in os.listdir(OUT) if f.startswith("M") and f.endswith(".png"))
sheet = Image.new("RGB", (3 * 330 + 10, 3 * 265 + 10), (40, 40, 40))
dd = ImageDraw.Draw(sheet)
for i, f in enumerate(files):
    im = Image.open(os.path.join(OUT, f)).resize((320, 240), Image.NEAREST)
    x, y = 10 + (i % 3) * 330, 10 + (i // 3) * 265
    sheet.paste(im, (x, y))
    dd.text((x, y + 243), f[:-4], fill=(230, 230, 230))
sheet.save(os.path.join(OUT, "_sheet-M.png"))
print("ok")
