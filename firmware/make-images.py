#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Images for the R36S firmware (640x480, written as PPM for fbsplash).
All pixel art at 320x240, scaled 2x.

  splash.ppm         boot splash: "GAME CONSOLE" + "R36S"
  charge.ppm         charging screen background: "R36S", the battery
                     outline, "CHARGING"; the segments and the percentage
                     are drawn on top by "r36s-input battery" (same
                     geometry and colours as here: keep in sync)
  charge-full.ppm    same, "FULL"
  charge-error.ppm   same in red, "NOT CHARGING" (charger plugged in, the
                     battery does not charge)

Usage: make-images.py <outdir>
"""
import os
import sys
from PIL import Image

W, H = 640, 480
out = sys.argv[1] if len(sys.argv) > 1 else "."
os.makedirs(out, exist_ok=True)

# Colours of the splash: letter outlines and their dark edge; the same in
# red for the charge error
BLUE, EDGE = (40, 120, 255), (10, 30, 80)
RED, RED_EDGE = (240, 70, 90), (60, 10, 20)

# Charge screen geometry, logical pixels (320x240); keep in sync with
# r36s-input.c. The battery body: its blue outline is 2 px wide, from
# BX0..BX1 x BY0..BY1 (exclusive), with a dark edge outside and inside it;
# the segments sit one pixel inside that inner edge.
BX0, BY0, BX1, BY1 = 102, 70, 218, 134
NX0, NY0, NX1, NY1 = 218, 92, 224, 112        # the terminal (nub)
LABEL_Y = 192                                 # top of CHARGING / FULL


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
    "H": ["#...#", "#...#", "#...#", "#####", "#...#", "#...#", "#...#"],
    "I": ["#####", "..#..", "..#..", "..#..", "..#..", "..#..", "#####"],
    "U": ["#...#", "#...#", "#...#", "#...#", "#...#", "#...#", ".###."],
    "F": ["#####", "#....", "#....", "####.", "#....", "#....", "#...."],
    "T": ["#####", "..#..", "..#..", "..#..", "..#..", "..#..", "..#.."],
    " ": [".....", ".....", ".....", ".....", ".....", ".....", "....."],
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


def rect(x0, y0, x1, y1):
    """The pixels of the rectangle x0..x1 x y0..y1 (exclusive)"""
    return {(x, y) for x in range(x0, x1) for y in range(y0, y1)}


def charge(label, color, line=BLUE, edge=EDGE):
    """The charge screen background, the style of the splash: "R36S" in
    rainbow stripes; the battery as an outline (blue, red on errors) with a
    dark edge on both sides (the segments go inside); the label in the
    pixel font"""
    lw, lh = W // 2, H // 2
    img = Image.new("RGB", (lw, lh))
    px = img.load()

    def put(pts, color, ox=0, oy=0):
        for x, y in pts:
            if 0 <= ox + x < lw and 0 <= oy + y < lh:
                px[ox + x, oy + y] = color(x, y) if callable(color) else color

    small = 4
    r36s, rw, rh = text_pixels("R36S", small)
    put({p for p in r36s if p[1] % small != small - 1}, lambda x, y: RAINBOW[y // small],
        (lw - rw) // 2, 22)
    # body and nub: 2 px outlines, the nub's left side is the body's wall
    body = rect(BX0, BY0, BX1, BY1) - rect(BX0 + 2, BY0 + 2, BX1 - 2, BY1 - 2)
    nub = rect(NX0, NY0, NX1, NY1) - rect(NX0, NY0 + 2, NX1 - 2, NY1 - 2)
    outline = body | nub
    put(ring(outline), edge)
    put(outline, line)
    lab, lab_w, _ = text_pixels(label, 2)
    put(lab, color, (lw - lab_w) // 2, LABEL_Y)
    return img.resize((W, H), Image.NEAREST)


splash().save(os.path.join(out, "splash.ppm"), "PPM")
charge("CHARGING", (130, 200, 255)).save(os.path.join(out, "charge.ppm"), "PPM")
charge("FULL", (90, 220, 120)).save(os.path.join(out, "charge-full.ppm"), "PPM")
charge("NOT CHARGING", RED, RED, RED_EDGE).save(os.path.join(out, "charge-error.ppm"), "PPM")
# Preview PNGs (not used on the device)
for name in ("splash", "charge", "charge-full", "charge-error"):
    Image.open(os.path.join(out, name + ".ppm")).save(os.path.join(out, name + ".png"))
print("images written to", out)
