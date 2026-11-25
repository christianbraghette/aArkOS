#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Images for the R36S firmware (640x480, written as PPM for fbsplash).

  splash.ppm         boot splash: "GAME CONSOLE" + "R36S" (pixel art)
  charge.ppm         charging screen background: battery outline; the
                     segments and the percentage are drawn on top by
                     "r36s-input battery" (same geometry as BX0..BY1 here)
  charge-full.ppm    same, "battery full" label

Usage: make-images.py <outdir>
"""
import os
import sys
from PIL import Image, ImageDraw, ImageFilter, ImageFont

W, H = 640, 480
BOLD = "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf"
REG = "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"
out = sys.argv[1] if len(sys.argv) > 1 else "."
os.makedirs(out, exist_ok=True)

# Battery geometry: keep in sync with BX0..BY1 in r36s-input.c
BX0, BY0, BX1, BY1 = 200, 160, 440, 290      # body outline


def background():
    img = Image.new("RGB", (W, H))
    px = img.load()
    top, bottom = (14, 30, 52), (4, 8, 16)
    for y in range(H):
        t = y / (H - 1)
        c = tuple(round(a + (b - a) * t) for a, b in zip(top, bottom))
        for x in range(W):
            px[x, y] = c
    glow = Image.new("L", (W, H), 0)
    ImageDraw.Draw(glow).ellipse((150, 60, 490, 360), fill=70)
    glow = glow.filter(ImageFilter.GaussianBlur(60))
    img.paste(Image.new("RGB", (W, H), (40, 110, 170)), (0, 0), glow)
    return img


# Pixel font (5x7) of the splash
GLYPHS = {
    "G": [".####", "#....", "#....", "#.###", "#...#", "#...#", ".###."],
    "A": [".###.", "#...#", "#...#", "#####", "#...#", "#...#", "#...#"],
    "M": ["#...#", "##.##", "#.#.#", "#.#.#", "#...#", "#...#", "#...#"],
    "E": ["#####", "#....", "#....", "####.", "#....", "#....", "#####"],
    "C": [".####", "#....", "#....", "#....", "#....", "#....", ".####"],
    "O": [".###.", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."],
    "N": ["#...#", "##..#", "#.#.#", "#..##", "#...#", "#...#", "#...#"],
    "S": [".####", "#....", "#....", ".###.", "....#", "....#", "####."],
    "L": ["#....", "#....", "#....", "#....", "#....", "#....", "#####"],
    "R": ["####.", "#...#", "#...#", "####.", "#.#..", "#..#.", "#...#"],
    "3": ["####.", "....#", "....#", ".###.", "....#", "....#", "####."],
    "6": [".###.", "#....", "#....", "####.", "#...#", "#...#", ".###."],
}
RAINBOW = [(255, 60, 150), (255, 100, 110), (255, 150, 70), (255, 210, 60),
           (90, 230, 200), (60, 160, 255), (130, 90, 255)]


def text_pixels(s, scale):
    """Pixels of s in the pixel font at scale (1 px letter spacing)."""
    pts = set()
    for i, ch in enumerate(s):
        for gy, row in enumerate(GLYPHS[ch]):
            for gx, c in enumerate(row):
                if c == "#":
                    pts |= {(i * 6 * scale + gx * scale + dx, gy * scale + dy)
                            for dx in range(scale) for dy in range(scale)}
    return pts, (6 * len(s) - 1) * scale, 7 * scale


def ring(pts):
    """The pixels just outside pts (8-neighbourhood)."""
    return {(x + dx, y + dy) for x, y in pts for dx in (-1, 0, 1) for dy in (-1, 0, 1)} - pts


def splash():
    """Pixel art at 320x240, scaled 2x: GAME over CONSOLE as blue outlines,
    "R36S" in rainbow stripes in the room right of GAME, on its baseline."""
    lw, lh = W // 2, H // 2
    img = Image.new("RGB", (lw, lh))
    px = img.load()

    def put(pts, ox, oy, color):
        for x, y in pts:
            if 0 <= ox + x < lw and 0 <= oy + y < lh:
                px[ox + x, oy + y] = color(x, y) if callable(color) else color

    scale, small = 6, 4
    game, _, gh = text_pixels("GAME", scale)
    console, cw, ch = text_pixels("CONSOLE", scale)
    r36s, rw, rh = text_pixels("R36S", small)
    lead = 3 * scale
    ox, oy = (lw - cw) // 2, (lh - (gh + lead + ch)) // 2
    for pts, y in ((game, oy), (console, oy + gh + lead)):
        inner = ring(pts)
        put(ring(pts | inner), ox, y, (10, 30, 80))
        put(inner, ox, y, (40, 120, 255))
    # one colour per glyph row, a dark gap under each
    put({p for p in r36s if p[1] % small != small - 1}, ox + cw - rw, oy + gh - rh,
        lambda x, y: RAINBOW[y // small])
    return img.resize((W, H), Image.NEAREST)


def charge(label, color):
    img = background()
    d = ImageDraw.Draw(img)
    d.text((W // 2, 80), "R36S", font=ImageFont.truetype(BOLD, 44),
           fill=(240, 246, 252), anchor="mm")
    d.rounded_rectangle((BX0, BY0, BX1, BY1), radius=12, outline=(200, 220, 240), width=5)
    d.rounded_rectangle((BX1 + 2, BY0 + 38, BX1 + 20, BY1 - 38), radius=4, fill=(200, 220, 240))
    d.text((W // 2, 420), label, font=ImageFont.truetype(REG, 30), fill=color, anchor="mm")
    return img


splash().save(os.path.join(out, "splash.ppm"), "PPM")
charge("Charging", (130, 200, 255)).save(os.path.join(out, "charge.ppm"), "PPM")
charge("Fully charged", (120, 230, 140)).save(os.path.join(out, "charge-full.ppm"), "PPM")
# Preview PNGs (not used on the device)
for name in ("splash", "charge", "charge-full"):
    Image.open(os.path.join(out, name + ".ppm")).save(os.path.join(out, name + ".png"))
print("images written to", out)
