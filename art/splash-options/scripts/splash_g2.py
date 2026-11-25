#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""GAME / CONSOLE + R36S in the style of F3 (outlined letters)."""
import os, sys
OUT = sys.argv[1]
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "splash_opts.py")).read()
src = src.split('\ngame_console("G1-')[0]
exec(compile(src, "splash_opts", "exec"))

BLUE, DEEP = (40, 120, 255), (10, 30, 80)


def outlined(img, pts, ox, oy, col, deep):
    ring = outline(pts, 1)
    put(img, ring, ox, oy, col)
    if deep:
        put(img, outline(pts | ring, 1), ox, oy, deep)


def game_console_outline(name, align, r36s="fill"):
    img = Image.new("RGB", (W, H))
    scale, small = 6, 4
    g, gw, gh = text_mask("GAME", scale)
    c, cw, ch = text_mask("CONSOLE", scale)
    r, rw, rh = text_mask("R36S", small)
    lead = 3 * scale
    ox, oy = (W - cw) // 2, (H - (gh + lead + ch)) // 2
    outlined(img, g, ox, oy, BLUE, DEEP)
    outlined(img, c, ox, oy + gh + lead, BLUE, DEEP)
    rx = ox + cw - rw
    ry = {"middle": oy + (gh - rh) // 2, "bottom": oy + gh - rh}[align]
    if r36s == "fill":
        rainbow(img, "R36S", small, rx, ry)
    else:   # rainbow outline, like the words
        put(img, outline(r, 1), rx, ry, lambda x, y: BANDS[max(0, min(6, y // small))])
    save(img, name)


game_console_outline("G5-outline-middle", "middle")
game_console_outline("G6-outline-bottom", "bottom")
game_console_outline("G7-outline-middle-r36s-outline", "middle", "outline")
game_console_outline("G8-outline-bottom-r36s-outline", "bottom", "outline")

keep = {"S2", "S3", "S4", "S5", "G1", "G4", "G5", "G6", "G7", "G8"}
for f in os.listdir(OUT):
    if f.split("-")[0] not in keep:
        os.remove(os.path.join(OUT, f))
for prefix in ("G", "S"):
    files = sorted(f for f in os.listdir(OUT) if f.startswith(prefix) and f.endswith(".png"))
    cols = 3
    rows = (len(files) + cols - 1) // cols
    sheet = Image.new("RGB", (cols * 330 + 10, rows * 265 + 10), (40, 40, 40))
    d = ImageDraw.Draw(sheet)
    for i, f in enumerate(files):
        im = Image.open(os.path.join(OUT, f)).resize((320, 240), Image.NEAREST)
        x, y = 10 + (i % cols) * 330, 10 + (i // cols) * 265
        sheet.paste(im, (x, y))
        d.text((x, y + 243), f[:-4], fill=(230, 230, 230))
    sheet.save(os.path.join(OUT, f"_sheet-{prefix}.png"))
print(sorted(os.listdir(OUT)))
