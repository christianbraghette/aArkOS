#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Christian Braghette
"""The aArkOS pixel font as TrueType fonts, for the Pegasus theme.

Usage: tools/make-pixel-font.py <art dir> <out dir>

<art dir> holds font-regular.txt, font-bold.txt and font-small.txt, written
by aarkos-pegasus-art (src/pegasus-art) from the font of the UI kit
(src/ui/art/font.txt, Bold made the way the kit makes it). Each face becomes
its own family, so that QML picks it by name:

    aArkOS Pixel, aArkOS Pixel Bold, aArkOS Pixel Small

A font pixel is a square of 100 units, 1000 units to the em: at
font.pixelSize 20 one font pixel is 2x2 screen pixels, as in the kit. The
ascent is the baseline row, so the top of a Text item is the top of the
glyph rows (art::text draws from the top row too).

Needs fontTools (Debian/Ubuntu: python3-fonttools).
"""
import os
import sys

from fontTools.fontBuilder import FontBuilder
from fontTools.pens.ttGlyphPen import TTGlyphPen

UNIT = 100
FACES = [
    ("regular", "aArkOS Pixel"),
    ("bold", "aArkOS Pixel Bold"),
    ("small", "aArkOS Pixel Small"),
]


def read_face(path):
    with open(path) as f:
        head = f.readline().split()
        rows, base = int(head[1]), int(head[3])
        glyphs = []
        for line in f:
            cp, adv, bits = line.split()
            glyphs.append((int(cp, 16), int(adv), bits.split("/")))
    return rows, base, glyphs


def outline(rows, base):
    """A TrueType glyph: one rectangle per run of ink in each row"""
    pen = TTGlyphPen(None)
    for r, row in enumerate(rows):
        top, bottom = (base - r) * UNIT, (base - r - 1) * UNIT
        x = 0
        while x < len(row):
            if row[x] != "#":
                x += 1
                continue
            x0 = x
            while x < len(row) and row[x] == "#":
                x += 1
            # clockwise: the outer contour of a TrueType glyph
            pen.moveTo((x0 * UNIT, top))
            pen.lineTo((x * UNIT, top))
            pen.lineTo((x * UNIT, bottom))
            pen.lineTo((x0 * UNIT, bottom))
            pen.closePath()
    return pen.glyph()


def build(src, family, dst):
    rows, base, glyphs = read_face(src)
    ascent, descent = base * UNIT, (rows - base) * UNIT
    names = [".notdef"] + ["uni%04X" % cp for cp, _, _ in glyphs]
    fb = FontBuilder(1000, isTTF=True)
    fb.setupGlyphOrder(names)
    fb.setupCharacterMap({cp: "uni%04X" % cp for cp, _, _ in glyphs})
    outlines = {".notdef": TTGlyphPen(None).glyph()}
    metrics = {".notdef": (3 * UNIT, 0)}
    for cp, adv, bits in glyphs:
        g = outline(bits, base)
        outlines["uni%04X" % cp] = g
        lsb = min((row.find("#") for row in bits if "#" in row), default=0) * UNIT
        metrics["uni%04X" % cp] = (adv * UNIT, lsb)
    fb.setupGlyf(outlines)
    fb.setupHorizontalMetrics(metrics)
    fb.setupHorizontalHeader(ascent=ascent, descent=-descent, lineGap=0)
    fb.setupNameTable({"familyName": family, "styleName": "Regular"})
    fb.setupOS2(
        version=4,
        sTypoAscender=ascent,
        sTypoDescender=-descent,
        sTypoLineGap=0,
        usWinAscent=ascent,
        usWinDescent=descent,
        fsSelection=0x40 | 0x80,  # REGULAR, USE_TYPO_METRICS
    )
    fb.setupPost()
    fb.save(dst)


def main():
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    src, out = sys.argv[1], sys.argv[2]
    os.makedirs(out, exist_ok=True)
    for face, family in FACES:
        dst = os.path.join(out, "aarkos-pixel-%s.ttf" % face)
        build(os.path.join(src, "font-%s.txt" % face), family, dst)
        print(dst)


if __name__ == "__main__":
    main()
