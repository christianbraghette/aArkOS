#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""A4 (lake) with a detailed two-summit mountain in the S-series style."""
import os, sys
OUT = sys.argv[1]
src = open(os.path.join(os.path.dirname(os.path.abspath(__file__)), "splash_opts.py")).read()
src = src.split("\nLAKE_SKY = [(10, 20, 50)")[0]
src = src.replace("hz - (hz - top) * 2 // 3", "hz - int((hz - top) * SNOWF)")
SNOWF = 0.42
exec(compile(src, "splash_opts", "exec"))

# Two dominant summits (Alpine Linux' logo) with shoulders, fore-summits
# and secondary ridges
DETAIL = [(0.00, 0.02), (0.07, 0.10), (0.11, 0.17), (0.14, 0.15), (0.19, 0.30),
          (0.22, 0.27), (0.27, 0.48), (0.30, 0.45), (0.34, 0.66), (0.37, 0.63),
          (0.42, 1.00), (0.46, 0.84), (0.48, 0.87), (0.53, 0.62), (0.57, 0.50),
          (0.61, 0.58), (0.64, 0.55), (0.70, 0.77), (0.74, 0.66), (0.77, 0.68),
          (0.83, 0.42), (0.87, 0.44), (0.92, 0.20), (0.96, 0.12), (1.00, 0.02)]
LAKE_SKY = [(10, 20, 50), (40, 30, 100), (120, 50, 150), (240, 110, 160), (255, 190, 150)]
SNOW = ((250, 230, 250), (170, 150, 220))
ROCK = ((40, 50, 110), (24, 24, 70))

ALPINE = DETAIL
mountain_scene("D1-alpine-lake-detailed", LAKE_SKY, (W // 2 + 40, 100, 38), None, SNOW, ROCK,
               lake=True, hz=150, top=58)
mountain_scene("D2-alpine-lake-detailed-sun-centre", LAKE_SKY, (W // 2 + 12, 96, 44), None, SNOW, ROCK,
               lake=True, hz=150, top=58)
mountain_scene("D3-alpine-lake-detailed-wide", LAKE_SKY, (W // 2 + 46, 104, 34), None, SNOW, ROCK,
               lake=True, hz=154, top=64, x0=-60, x1=W + 60)
mountain_scene("D4-alpine-lake-detailed-pink", LAKE_SKY, (W // 2 + 40, 100, 38), None,
               ((255, 225, 245), (200, 140, 215)), ((70, 40, 120), (40, 20, 80)),
               lake=True, hz=150, top=58)

files = sorted(f for f in os.listdir(OUT) if f.startswith("D") and f.endswith(".png"))
sheet = Image.new("RGB", (2 * 650 + 10, 2 * 505 + 10), (40, 40, 40))
dd = ImageDraw.Draw(sheet)
for i, f in enumerate(files):
    x, y = 10 + (i % 2) * 650, 10 + (i // 2) * 505
    sheet.paste(Image.open(os.path.join(OUT, f)), (x, y))
    dd.text((x, y + 483), f[:-4], fill=(230, 230, 230))
sheet.save(os.path.join(OUT, "_sheet-D.png"))
print("ok")
