#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
"""Mockups of the aArkOS "pocket" look (handheld-menu style, pixel art).

Design reference, not shipped. Every screen is drawn at 320x240 with the
aArkOS pixel font and icons (src/ui/art/font.txt, icons.txt) and the theme
colours (rootfs/theme/aarkos.theme), then scaled 2x to the 640x480 panel.
The drawing functions here are the components the Rust UI kit (src/ui)
will have, with the same names and measures.

Usage: tools/make-ui-mockups.py [out dir]   (default docs/mockups/pocket)
"""
import os
import sys
from PIL import Image

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = sys.argv[1] if len(sys.argv) > 1 else os.path.join(ROOT, "docs/mockups/pocket")
W, H = 320, 240


# --- theme ---------------------------------------------------------------------

def load_theme():
    t = {}
    for line in open(os.path.join(ROOT, "rootfs/theme/aarkos.theme")):
        line = line.split("#")[0].strip()
        if "=" in line:
            k, v = (s.strip() for s in line.split("=", 1))
            if k[:1].isupper() and v.startswith("0x"):
                t[k] = int(v, 16)
    return t


T = load_theme()
NIGHT, INDIGO, PURPLE, LAKE = T["NIGHT"], T["INDIGO"], T["PURPLE"], T["LAKE"]
SNOW, LAVENDER, PINK, PEACH = T["SNOW"], T["LAVENDER"], T["PINK"], T["PEACH"]
GOLD, SUNSET, SHADOW = T["GOLD"], T["SUNSET"], T["SHADOW"]
DEEP, PINK_LIP, INDIGO_LIP = T["DEEP"], T["PINK_LIP"], T["INDIGO_LIP"]


def rgb(c):
    return (c >> 16 & 255, c >> 8 & 255, c & 255)


# --- font and icons ------------------------------------------------------------

def load_font():
    faces, face = {}, None
    for line in open(os.path.join(ROOT, "src/ui/art/font.txt"), encoding="utf-8"):
        line = line.rstrip("\n")
        if not line or line.startswith("# ") or line == "#":
            continue
        tok, _, rest = line.partition(" ")
        if tok == "face":
            name, rows, base = rest.split()
            face = faces[name] = {"rows": int(rows), "base": int(base), "g": {}}
            continue
        ch = {"space": " ", "hash": "#"}.get(tok, tok)
        rows = rest.split("/")
        w = len(rows[0])
        if any(len(r) != w for r in rows) or len(rows) > face["rows"]:
            sys.exit(f"font.txt: glyph {tok!r}: rows differ in width or too many")
        rows += ["." * w] * (face["rows"] - len(rows))
        face["g"][ch] = rows
    return faces


def load_icons():
    pal, icons, cur = {".": None}, {}, None
    for line in open(os.path.join(ROOT, "src/ui/art/icons.txt"), encoding="utf-8"):
        line = line.rstrip("\n")
        if line.startswith("colour "):
            _, k, v = line.split()
            pal[k] = int(v, 16) if v.startswith("0x") else T[v]
        elif line.startswith("icon "):
            cur = icons[line.split()[1]] = []
        elif cur is not None and line and not line.startswith("#"):
            assert len(line) == 24, f"icon row of {len(line)}: {line}"
            cur.append(line)
    for n, rows in icons.items():
        assert len(rows) == 24, f"icon {n}: {len(rows)} rows"
    return pal, icons


FONT = load_font()


def glyph(g, ch):
    """the glyph of ch; the small face has capitals only"""
    return g.get(ch) or g.get(ch.upper()) or g.get("?") or g[" "]


def glyph_shape(face, ch, bold):
    """(rows, doubled): bold takes font.txt's hand-drawn letter, or doubles
    every pixel of the regular one to the right (as ui::pocket::art)"""
    if bold and ch in FONT["bold"]["g"]:
        return FONT["bold"]["g"][ch], False
    return glyph(FONT[face]["g"], ch), bold


def glyph_advance(face, ch, bold):
    rows, doubled = glyph_shape(face, ch, bold)
    return len(rows[0]) + 1 + (1 if doubled else 0)
PAL, ICONS = load_icons()


# --- canvas ------------------------------------------------------------------

class Canvas:
    def __init__(self, w=W, h=H):
        self.img = Image.new("RGB", (w, h), rgb(NIGHT))
        self.px = self.img.load()
        self.w, self.h = w, h

    def put(self, x, y, c):
        if 0 <= x < self.w and 0 <= y < self.h:
            self.px[x, y] = rgb(c)

    def fill(self, x, y, w, h, c):
        for yy in range(max(0, y), min(self.h, y + h)):
            for xx in range(max(0, x), min(self.w, x + w)):
                self.px[xx, yy] = rgb(c)

    def blend(self, x, y, w, h, c, a):
        r2, g2, b2 = rgb(c)
        for yy in range(max(0, y), min(self.h, y + h)):
            for xx in range(max(0, x), min(self.w, x + w)):
                r, g, b = self.px[xx, yy]
                self.px[xx, yy] = (r + (r2 - r) * a // 255, g + (g2 - g) * a // 255,
                                   b + (b2 - b) * a // 255)

    # -- text
    def text_width(self, s, face="regular", bold=False):
        if not s:
            return 0
        return sum(glyph_advance(face, ch, bold) for ch in s) - 1

    def text(self, x, y, s, c, face="regular", bold=False, shadow=None):
        """top-left at x,y; returns the x after the text"""
        if shadow is not None:
            self.text(x, y + 1, s, shadow, face, bold)
        for ch in s:
            rows, doubled = glyph_shape(face, ch, bold)
            for j, row in enumerate(rows):
                for i, p in enumerate(row):
                    if p == "#":
                        self.put(x + i, y + j, c)
                        if doubled:
                            self.put(x + i + 1, y + j, c)
            x += glyph_advance(face, ch, bold)
        return x - 1

    def text_c(self, cx, y, s, c, face="regular", bold=False, shadow=None):
        self.text(cx - self.text_width(s, face, bold) // 2, y, s, c, face, bold, shadow)

    def text_r(self, x1, y, s, c, face="regular", bold=False, shadow=None):
        self.text(x1 - self.text_width(s, face, bold), y, s, c, face, bold, shadow)

    def fit(self, s, max_w, face="regular", bold=False):
        if self.text_width(s, face, bold) <= max_w:
            return s
        while s and self.text_width(s + "…", face, bold) > max_w:
            s = s[:-1]
        return s.rstrip() + "…"

    # -- icons
    def icon(self, x, y, name, scale=1):
        for j, row in enumerate(ICONS[name]):
            for i, k in enumerate(row):
                c = PAL[k]
                if c is not None:
                    self.fill(x + i * scale, y + j * scale, scale, scale, c)

    def save(self, path):
        self.img.resize((self.w * 2, self.h * 2), Image.NEAREST).save(path)


# --- components ----------------------------------------------------------------

# rows cut from each corner, by radius
CORNERS = {0: [], 1: [1], 2: [2, 1], 3: [3, 1, 1], 4: [4, 2, 1, 1]}


def shape(c, x, y, w, h, r, col):
    """a box with pixel-rounded corners"""
    cut = CORNERS[r]
    for j in range(h):
        inset = cut[j] if j < len(cut) else cut[h - 1 - j] if h - 1 - j < len(cut) else 0
        if callable(col):
            for xx in range(x + inset, x + w - inset):
                c.put(xx, y + j, col(xx, y + j))
        else:
            c.fill(x + inset, y + j, w - 2 * inset, 1, col)


BAYER = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]]


def gradient(y0, h, stops):
    """A vertical gradient over rows y0..y0+h through the theme colours in
    `stops`, ordered-dithered between neighbours (no new colours: pixel
    art, like the splash sky)"""
    n = len(stops) - 1

    def col(x, y):
        t = min(max((y - y0) / max(h - 1, 1), 0), 1) * n
        i = min(int(t), n - 1)
        f = t - i
        return stops[i + 1] if f * 16 > BAYER[y & 3][x & 3] + 0.5 else stops[i]
    return col


def frame(c, x, y, w, h, fill=NIGHT, border=LAVENDER, lip=DEEP, r=3, shadow=True, dots=None,
          gloss=None):
    """The box everything sits in: a 1-px border, a 2-px lip at the bottom
    (it looks pressed out of the screen), a hard drop shadow; `gloss` = the
    colour of a 1-px highlight under the top edge (shiny plastic)"""
    if shadow:
        shape(c, x, y + 2, w, h, r, SHADOW)
    shape(c, x, y, w, h, r, border)
    shape(c, x + 1, y + 1, w - 2, h - 2, max(r - 1, 0), lip if lip is not None else fill)
    shape(c, x + 1, y + 1, w - 2, h - 4 if lip is not None else h - 2, max(r - 1, 0), fill)
    if gloss is not None:
        c.fill(x + r + 1, y + 1, w - 2 * r - 2, 1, gloss)
    if dots is not None:
        for yy in range(y + 4, y + h - 5, 4):
            for xx in range(x + 4, x + w - 4, 4):
                c.put(xx, yy, dots)


def panel(c, x, y, w, h, accent=INDIGO):
    """the big information panel ("top screen"): the colour of what is
    selected fading into the night"""
    frame(c, x, y, w, h, gradient(y, h - 4, [accent, accent, NIGHT]), SNOW, DEEP, 3, True,
          None, PURPLE)
    for yy in range(y + 4, y + h - 5, 4):
        for xx in range(x + 4, x + w - 4, 4):
            c.put(xx, yy, LAKE if yy > y + h // 2 else accent_dot(accent))


def accent_dot(a):
    r, g, b = rgb(a)
    return min(255, r + 24) << 16 | min(255, g + 20) << 8 | min(255, b + 30)


def shine(c, x, y, col=SNOW):
    """a 5-px sparkle"""
    c.put(x, y, col)
    for d in (1,):
        c.put(x - d, y, col)
        c.put(x + d, y, col)
        c.put(x, y - d, col)
        c.put(x, y + d, col)
    c.put(x, y - 2, col)
    c.put(x, y + 2, col)
    c.put(x - 2, y, col)
    c.put(x + 2, y, col)


def sel_fill(y, h):
    """the selected thing: the sunset, gold to pink"""
    return gradient(y, h, [GOLD, PEACH, PINK])


def tile_fill(y, h):
    return gradient(y, h, [PURPLE, INDIGO, INDIGO])


def tile(c, x, y, w, h, icon=None, label=None, sub=None, sel=False, icon_y=None):
    if sel:
        frame(c, x, y, w, h, sel_fill(y, h - 4), SNOW, PINK_LIP, 2, gloss=SNOW)
        c.fill(x + 3, y + 3, 2, 1, SNOW)
        c.fill(x + 3, y + 4, 1, 2, SNOW)
    else:
        frame(c, x, y, w, h, tile_fill(y, h - 4), LAVENDER, INDIGO_LIP, 2, gloss=LAVENDER)
    fg, dim = (NIGHT, INDIGO) if sel else (SNOW, LAVENDER)
    iy = y + 4 if icon_y is None else icon_y
    if icon:
        c.icon(x + (w - 24) // 2, iy, icon)
    if label:
        c.text_c(x + w // 2, iy + 27, c.fit(label, w - 6), fg, bold=sel)
    if sub:
        c.text_c(x + w // 2, iy + 38, c.fit(sub, w - 6, "small"), dim, "small")


def badge(c, x, y, key, dark=False):
    """a button: the letter in a SNOW key cap; returns its width"""
    tw = c.text_width(key, "small")
    w = max(tw + 6, 9)
    shape(c, x, y + 1, w, 9, 2, SHADOW)
    shape(c, x, y, w, 9, 2, NIGHT if dark else SNOW)
    c.text(x + (w - tw + 1) // 2, y + 2, key, SNOW if dark else NIGHT, "small")
    return w


def pill(c, x, y, key, label, right=False):
    """a button hint in its own little frame, e.g. [A] Open; x is the left
    edge (or the right one with right=True); returns the width"""
    w = max(c.text_width(key, "small") + 6, 9) + 4 + c.text_width(label) + 10
    if right:
        x -= w
    frame(c, x, y, w, 15, gradient(y, 11, [INDIGO, NIGHT]), LAVENDER, DEEP, 2, gloss=PURPLE)
    bw = badge(c, x + 4, y + 2, key)
    c.text(x + 4 + bw + 4, y + 2, label, SNOW)
    return w


def battery(c, x, y, pct, charging=False):
    c.fill(x, y + 1, 13, 7, LAVENDER)
    c.fill(x + 13, y + 3, 1, 3, LAVENDER)
    c.fill(x + 1, y + 2, 11, 5, NIGHT)
    col = GOLD if charging else SUNSET if pct <= 15 else SNOW
    c.fill(x + 2, y + 3, max(1, 9 * pct // 100), 3, col)
    return c.text(x + 17, y, f"{pct}%", SNOW, shadow=SHADOW)


def status_bar(c, title="aArkOS", pct=82, clock="21:47"):
    """battery, the place we are in a dark tab, the clock"""
    battery(c, 8, 3, pct)
    tw = c.text_width(title, bold=True)
    bx = (W - tw) // 2 - 7
    shape(c, bx - 1, 1, tw + 16, 14, 3, SHADOW)
    shape(c, bx - 1, 0, tw + 16, 14, 3, SNOW)
    shape(c, bx, 0, tw + 14, 13, 2, gradient(0, 13, [PURPLE, INDIGO]))
    c.text(bx + 7, 2, title, SHADOW, bold=True)
    c.text(bx + 7, 1, title, PEACH, bold=True)
    c.text_r(W - 8, 3, clock, SNOW, shadow=SHADOW)


def bubble(c, cx, y, w, h, title, sub=None):
    """the name of the selected thing, pointing down at it"""
    x = cx - w // 2
    frame(c, x, y, w, h, NIGHT, SNOW, DEEP, 3)
    for i in range(5):  # the pointer, over the shadow
        c.fill(cx - 5 + i, y + h - 1 + i, 11 - 2 * i, 1, SNOW)
        if i < 4:
            c.fill(cx - 4 + i, y + h - 2 + i, 9 - 2 * i, 1, DEEP if i < 2 else NIGHT)
    c.text_c(cx, y + 4, title, SNOW, bold=True)
    if sub:
        c.text_c(cx, y + 15, sub, LAVENDER, "small")


def hscroll(c, x, y, w, pos, n, label=True):
    """a horizontal scroll bar with "03/12" on its right"""
    t = f"{pos + 1:02d}/{n:02d}"
    tw = c.text_width(t)
    bw = w - tw - 8
    shape(c, x, y, bw, 5, 2, SHADOW)
    shape(c, x + 1, y + 1, bw - 2, 3, 1, LAKE)
    tw2 = max(10, bw * 1 // max(n, 1))
    tx = x + (bw - tw2) * pos // max(n - 1, 1)
    shape(c, tx, y, tw2, 5, 2, gradient(y, 5, [GOLD, PINK]))
    if label:
        c.text_r(x + w, y - 2, t, LAVENDER, shadow=SHADOW)


def vscroll(c, x, y, h, top, visible, n):
    shape(c, x, y, 5, h, 2, SHADOW)
    shape(c, x + 1, y + 1, 3, h - 2, 1, LAKE)
    th = max(8, h * visible // max(n, 1))
    ty = y + (h - th) * top // max(n - visible, 1)
    shape(c, x, ty, 5, th, 2, gradient(ty, th, [GOLD, PINK]))


def segments(c, x, y, pct, n=10, sel=False):
    """a level as blocks (GBA style); returns the x after it"""
    on = (pct * n + 50) // 100
    ramp = [PINK, PINK, PEACH, PEACH, GOLD]
    for i in range(n):
        bx = x + i * 6
        c.fill(bx, y + 1, 5, 7, SHADOW)
        lit = (NIGHT if sel else ramp[i * len(ramp) // n])
        c.fill(bx, y, 5, 7, lit if i < on else (PINK_LIP if sel else LAKE))
        if i < on:
            c.fill(bx, y, 5, 1, INDIGO if sel else SNOW)
            c.fill(bx, y + 6, 5, 1, NIGHT if sel else PINK_LIP)
    return x + n * 6 - 1


def toggle(c, x, y, on, sel=False):
    """a switch: knob on the right and PINK when on"""
    track = (NIGHT if sel else PINK) if on else (PINK_LIP if sel else LAKE)
    shape(c, x, y + 1, 18, 9, 3, SHADOW)
    if on and not sel:
        track = gradient(y, 9, [GOLD, PINK])
    shape(c, x, y, 18, 9, 3, track)
    kx = x + 10 if on else x + 1
    shape(c, kx, y + 1, 7, 7, 2, SNOW if on else LAVENDER)
    return x + 18


def choice(c, x1, y, value, sel=False):
    """< value > ending at x1"""
    fg, dim = (NIGHT, INDIGO) if sel else (SNOW, LAVENDER)
    x = x1 - c.text_width("›")
    c.text(x, y, "›", dim)
    x -= c.text_width(value) + 5
    c.text(x, y, value, fg)
    c.text(x - 5 - c.text_width("‹"), y, "‹", dim)


def row(c, x, y, w, label, value=None, sel=False, kind="text", detail=None):
    """a list row, 16 high; the selected one is a PINK frame"""
    if sel:
        frame(c, x, y, w, 16, sel_fill(y, 12), SNOW, PINK_LIP, 2, gloss=SNOW)
    fg, dim = (NIGHT, INDIGO) if sel else (SNOW, LAVENDER)
    sh = None if sel else SHADOW
    room = {"text": c.text_width(str(value or "")) + 10, "arrow": 20, "mark": 10,
            "choice": 70, "toggle": 26, "level": 100}[kind]
    c.text(x + 7, y + 3, c.fit(label, w - 14 - room, bold=sel), fg, bold=sel, shadow=sh)
    x1 = x + w - 7
    if kind == "text" and value:
        c.text_r(x1, y + 3, value, dim, shadow=sh)
    elif kind == "arrow":
        c.text_r(x1, y + 3, "›", dim, shadow=sh)
        if value:
            c.text_r(x1 - 9, y + 3, value, dim, shadow=sh)
    elif kind == "choice":
        choice(c, x1, y + 3, value, sel)
    elif kind == "toggle":
        toggle(c, x1 - 18, y + 3, value, sel)
    elif kind == "level":
        t = f"{value}%"
        c.text_r(x1, y + 3, t, dim, shadow=sh)
        segments(c, x1 - c.text_width("100%") - 66, y + 4, value, sel=sel)
    elif kind == "mark":
        c.put(x1 - 2, y + 7, dim)
        c.fill(x1 - 3, y + 6, 3, 3, dim)


def fade(horizon, y):
    """the colour of the floor's lines at row y: PURPLE at the horizon into
    PINK_LIP, then PINK at the bottom (paint.rs fade(), the same rounding)"""
    t = (y - horizon) / (H - horizon)
    a, b, f = (PURPLE, PINK_LIP, t / 0.45) if t < 0.45 else (PINK_LIP, PINK, (t - 0.45) / 0.55)
    f = min(max(f, 0.0), 1.0)
    ch = lambda v, s: v >> s & 255
    return sum(int(ch(a, s) + (ch(b, s) - ch(a, s)) * f + 0.5) << s for s in (16, 8, 0))


def grid_floor(c, horizon):
    """the vaporwave floor (src/ui/src/pocket/paint.rs floor(), the same as
    the splash's): a perspective wireframe from the horizon down, PINK lines
    fading smoothly into PURPLE toward the horizon, over the night"""
    shape(c, 0, horizon, W, H - horizon, 0, gradient(horizon, H - horizon, [INDIGO, NIGHT, NIGHT]))

    def col(y):
        return fade(horizon, y)
    for i in range(1, 30):
        y = horizon + int(i * i * 0.55)
        if y >= H:
            break
        c.fill(0, y, W, 1, col(y))
    c.fill(0, horizon, W, 1, col(horizon))
    cx = W // 2
    for i in range(-16, 17):
        # Bresenham, as paint.rs line()
        x0, y0, x1, y1 = cx + i * 6, horizon, cx + i * 60, H
        dx, dy = abs(x1 - x0), -abs(y1 - y0)
        sx, sy = (1 if x0 < x1 else -1), (1 if y0 < y1 else -1)
        err = dx + dy
        while True:
            c.put(x0, y0, col(y0))
            if x0 == x1 and y0 == y1:
                break
            e2 = 2 * err
            if e2 >= dy:
                err += dy
                x0 += sx
            if e2 <= dx:
                err += dx
                y0 += sy


def background(c, veil=60, floor=150):
    """the wallpaper, lightly veiled, with falling snow (as in RetroArch's
    menu theme); `floor`: the vaporwave grid from that row down"""
    wp = Image.open(os.path.join(ROOT, "rootfs/rgui/aarkos-wallpaper.png")).convert("RGB")
    c.img.paste(wp.resize((W, H)))
    c.px = c.img.load()
    c.blend(0, 0, W, H, NIGHT, veil)
    if floor:
        grid_floor(c, floor)
    seed = 7
    for _ in range(70):
        seed = (seed * 1103515245 + 12345) & 0x7fffffff
        x, y = seed % W, (seed >> 9) % H
        c.put(x, y, SNOW if seed & 0x100 else LAVENDER)
        if seed & 0x600 == 0:
            c.put(x + 1, y, SNOW)


def game_frame():
    """an original pixel platformer scene behind the in-game screens"""
    c = Canvas()
    for y in range(H):
        t = y * 255 // H
        c.fill(0, y, W, 1, (0x4a + t // 5) << 16 | (0x8c + t // 7) << 8 | 0xf0)
    for cx, cy in ((40, 40), (180, 28), (270, 60)):
        for dx, dy, w in ((0, 4, 30), (6, 0, 16), (18, 2, 10)):
            c.fill(cx + dx, cy + dy, w, 6, 0xffffff)
    for hx, hw in ((-20, 120), (120, 90), (230, 130)):
        for j in range(40):
            k = hw * (40 - j) // 80
            c.fill(hx + hw // 2 - k, 160 + j, 2 * k, 1, 0x3c9c50)
    c.fill(0, 200, W, 40, 0x8c5028)
    for x in range(0, W, 16):
        c.fill(x, 200, 15, 5, 0x5cc85c)
        c.fill(x, 210, 1, 30, 0x6c3c1c)
    for bx in (120, 136, 152):
        c.fill(bx, 140, 15, 15, 0xf0a030)
        c.fill(bx + 1, 141, 13, 2, 0xffe080)
    c.fill(60, 182, 10, 18, 0x2850c8)
    c.fill(60, 176, 10, 7, 0xffd0a0)
    c.fill(58, 174, 14, 3, 0xe03030)
    return c


def cover(c, x, y, w, h, seed, icon):
    """a made-up box art: gradient, a sun, the system icon"""
    cols = [(0x281e64, 0xf06ea0), (0x0a3c50, 0x78c8f0), (0x3c1450, 0xffbe96),
            (0x143c28, 0x9bbc0f)][seed % 4]
    a, b = cols
    for j in range(h):
        t = j * 255 // max(h - 1, 1)
        mix = tuple(((a >> s & 255) * (255 - t) + (b >> s & 255) * t) // 255 for s in (16, 8, 0))
        c.fill(x, y + j, w, 1, mix[0] << 16 | mix[1] << 8 | mix[2])
    r = w // 5
    for j in range(-r, r + 1):
        k = int((r * r - j * j) ** 0.5)
        c.fill(x + w * 2 // 3 - k, y + h // 3 + j, 2 * k, 1, 0xffe0a0)
    c.fill(x, y + h * 3 // 4, w, h - h * 3 // 4, 0x0a1432)
    if icon and w >= 40:
        c.icon(x + 4, y + h - 28, icon)


def framed_cover(c, x, y, w, h, seed, icon=None):
    shape(c, x - 1, y + 1, w + 2, h + 2, 1, SHADOW)
    shape(c, x - 1, y - 1, w + 2, h + 2, 1, SNOW)
    cover(c, x, y, w, h, seed, icon)


def stat(c, cx, y, value, label):
    c.text_c(cx, y, value, SNOW, bold=True, shadow=SHADOW)
    c.text_c(cx, y + 12, label, LAVENDER, "small")


# --- screens -------------------------------------------------------------------

# each system tints the top panel with its colour (deep enough for SNOW text)
ACCENT = {"favourites": 0x96285a, "recent": 0x8c2840, "gba": 0x5a3cb4, "snes": 0x4a4a96,
          "megadrive": 0x3c3c5a, "psx": 0x2a4a8c, "gb": 0x3c7034, "gbc": 0x7a32a0,
          "nes": 0x8c2832, "arcade": 0x82287a, "tools": 0x8c3c1e}

SYSTEMS = [("favourites", "Favourites", "Your starred games", 6),
           ("recent", "Recently played", "Last 20 games", 9),
           ("gba", "Game Boy Advance", "Nintendo", 12),
           ("snes", "Super Nintendo", "Nintendo", 48),
           ("megadrive", "Mega Drive", "Sega", 7),
           ("psx", "PlayStation", "Sony", 3),
           ("gb", "Game Boy", "Nintendo", 22),
           ("gbc", "Game Boy Color", "Nintendo", 15),
           ("nes", "NES", "Nintendo", 30),
           ("arcade", "Arcade", "FBNeo", 64),
           ("tools", "Tools", "Programs on the card", 4)]


def carousel(c, items, sel, y):
    """The home row: tiles on a shelf, the selected one bigger and PINK,
    with "OPEN" on its lip; neighbours run off both edges"""
    shape(c, 6, y + 13, W - 12, 20, 3, SHADOW)
    shape(c, 6, y + 11, W - 12, 20, 3, PURPLE)
    shape(c, 7, y + 12, W - 14, 17, 2, gradient(y + 12, 17, [INDIGO, LAKE, NIGHT]))
    c.fill(10, y + 12, W - 20, 1, LAVENDER)
    cx = W // 2
    step = 46
    for k in range(-4, 5):
        i = sel + k
        if k == 0 or not 0 <= i < len(items):
            continue
        x = cx + k * step + (8 if k > 0 else -8) - 16
        tile(c, x, y + 4, 32, 32, items[i][0])
    # the selected tile: icon at 1x in a taller frame, a lip with the action
    x = cx - 22
    shape(c, x + 1, y - 1, 44, 54, 3, SHADOW)  # raised: a deeper shadow
    frame(c, x, y - 6, 44, 54, sel_fill(y - 6, 38), SNOW, PINK_LIP, 3, gloss=SNOW)
    shape(c, x + 1, y + 33, 42, 13, 2, gradient(y + 33, 13, [SUNSET, PINK_LIP]))
    c.fill(x + 3, y + 33, 38, 1, PINK)
    c.fill(x + 4, y - 3, 3, 1, SNOW)
    c.fill(x + 4, y - 2, 1, 2, SNOW)
    c.icon(x + 10, y + 3, items[sel][0])
    c.text_c(cx, y + 38, "OPEN", SHADOW, "small")
    c.text_c(cx, y + 37, "OPEN", SNOW, "small")
    # sparkles around it (they twinkle on the device)
    shine(c, x - 4, y - 2, GOLD)
    shine(c, x + 50, y + 6, SNOW)
    c.put(x + 47, y - 6, PEACH)
    c.put(x - 6, y + 12, PINK)


def home(c, sel=2):
    background(c)
    status_bar(c)
    key, name, maker, n = SYSTEMS[sel]
    panel(c, 8, 17, W - 16, 84, ACCENT.get(key, INDIGO))
    # the system: icon in a tile and its numbers, then the last game
    tile(c, 18, 25, 36, 34, key, icon_y=30)
    c.text(64, 26, maker.upper(), LAVENDER, "small")
    c.text(64, 34, name, PEACH, bold=True, shadow=SHADOW)
    c.text(64, 46, f"{n} games   5 played   8h 15m", GOLD, shadow=SHADOW)
    frame(c, 18, 65, W - 36, 28, INDIGO, LAVENDER, INDIGO_LIP, 2)
    framed_cover(c, 22, 68, 20, 20, 1)
    c.text(48, 69, "LAST PLAYED", LAVENDER, "small")
    c.text(48, 77, "Metroid Fusion", SNOW, bold=True)
    c.text_r(W - 24, 77, "today 21:40", LAVENDER)
    # L / R: previous and next system
    by = 107
    badge(c, 8, by, "L")
    c.text(21, by, SYSTEMS[sel - 1][1], LAVENDER, shadow=SHADOW)
    c.text_r(W - 21, by, SYSTEMS[sel + 1][1], LAVENDER, shadow=SHADOW)
    badge(c, W - 17, by, "R")
    bubble(c, W // 2, 119, 150, 26, name, f"{n} GAMES")
    carousel(c, SYSTEMS, sel, 160)
    hscroll(c, 10, 214, W - 20, sel, len(SYSTEMS))


def home_hints(c):
    pill(c, 8, 223, "X", "Resume")
    pill(c, W - 8, 223, "A", "Open", right=True)
    pill(c, W // 2 - 40, 223, "START", "Settings")


GAMES = ["Advance Wars", "Golden Sun", "Kirby - Nightmare in Dream Land",
         "Mario Kart - Super Circuit", "Metroid Fusion", "Pokemon - Emerald Version",
         "Wario Land 4", "Zelda - The Minish Cap"]


def game_list(c, sel=4):
    background(c)
    status_bar(c, "Game Boy Advance")
    panel(c, 8, 17, W - 16, 98, ACCENT["gba"])
    framed_cover(c, 18, 26, 64, 64, 1, "gba")
    x = 94
    c.text(x, 27, "GAME BOY ADVANCE", LAVENDER, "small")
    c.text(x, 36, GAMES[sel], PEACH, bold=True, shadow=SHADOW)
    c.text(x, 49, "Played 3h 20m", GOLD, shadow=SHADOW)
    c.text(x, 63, "Last played  today 21:40", SNOW, shadow=SHADOW)
    c.text(x, 75, "Saves  3 slots, newest slot 3", SNOW, shadow=SHADOW)
    c.text(18, 98, "metroid_fusion.gba   8.0 MB", LAVENDER, "small")
    # the list
    lx, ly, lw = 8, 121, W - 16
    frame(c, lx, ly, lw, 96, NIGHT, LAVENDER, DEEP, 3, True, LAKE)
    top = 2
    for k in range(5):
        i = top + k
        mark = i in (4, 6)
        row(c, lx + 4, ly + 5 + k * 17, lw - 18, GAMES[i], None, i == sel,
            "mark" if mark else "text")
    vscroll(c, lx + lw - 11, ly + 6, 84, top, 5, len(GAMES))
    pill(c, 8, 223, "B", "Back")
    pill(c, W // 2 - 36, 223, "Y", "Favourite")
    pill(c, W - 8, 223, "A", "Play", right=True)


SETTINGS = [("display", "Display", "brightness, font", "4 settings",
             "Brightness, Screen off after, Dim before screen off, Font."),
            ("sound", "Sound", "volume, speaker", "3 settings",
             "Volume, Headphones, Menu sounds."),
            ("system", "System", "speed, sleep", "5 settings",
             "Performance, Sleep after, Power key, Date and time, Overlay."),
            ("emulation", "Emulation", "RetroArch", "2 settings",
             "RetroArch settings, Reset RetroArch settings."),
            ("network", "Network", "Wi-Fi", "2 settings",
             "Wi-Fi network, Wi-Fi on or off."),
            ("about", "About", "aArkOS 8cb823d", "7 details",
             "Version, Kernel, Games card, Battery, Memory, Temperature.")]


def wrap(c, text, w, face="regular"):
    lines, cur = [], ""
    for word in text.split():
        t = (cur + " " + word).strip()
        if c.text_width(t, face) > w and cur:
            lines.append(cur)
            cur = word
        else:
            cur = t
    return lines + [cur] if cur else lines


def settings(c, sel=0):
    background(c)
    status_bar(c, "Settings")
    key, name, sub, count, desc = SETTINGS[sel]
    panel(c, 8, 17, W - 16, 84)
    tile(c, 18, 26, 34, 34, key, icon_y=31)
    c.text(62, 27, "SETTINGS", LAVENDER, "small")
    c.text(62, 36, name, PEACH, bold=True, shadow=SHADOW)
    c.text(62, 48, count, GOLD, shadow=SHADOW)
    for j, line in enumerate(wrap(c, desc, W - 52)):
        c.text(18, 68 + j * 11, line, SNOW, shadow=SHADOW)
    # the groups: 3 x 2 tiles
    gx, gy, tw, th = 8, 108, 98, 51
    for i, (k, n, s, _, _) in enumerate(SETTINGS):
        x = gx + (i % 3) * (tw + 5)
        y = gy + (i // 3) * (th + 6)
        tile(c, x, y, tw, th, k, n, s.upper(), i == sel)
    pill(c, 8, 223, "B", "Close")
    pill(c, W - 8, 223, "A", "Open", right=True)


def settings_display(c, sel=0):
    background(c)
    status_bar(c, "Display")
    panel(c, 8, 17, W - 16, 56)
    tile(c, 18, 26, 34, 34, "display", icon_y=31)
    c.text(62, 26, "BRIGHTNESS", LAVENDER, "small")
    for j, line in enumerate(wrap(c, "How bright the screen is. FN + volume keys "
                                     "change it from anywhere, even in a game.", W - 84)):
        c.text(62, 35 + j * 11, line, SNOW, shadow=SHADOW)
    lx, ly, lw = 8, 80, W - 16
    frame(c, lx, ly, lw, 137, NIGHT, LAVENDER, DEEP, 3, True, LAKE)
    rows = [("Brightness", 80, "level"), ("Screen off after", "5 min", "choice"),
            ("Dim before screen off", True, "toggle"), ("Font", "Pixel", "choice"),
            ("Performance overlay", "Off", "choice"), ("Colour", "Warm", "choice"),
            ("Screen test", None, "arrow")]
    for k, (label, v, kind) in enumerate(rows):
        row(c, lx + 4, ly + 5 + k * 18, lw - 8, label, v, k == sel, kind)
    pill(c, 8, 223, "B", "Back")
    pill(c, W - 8, 223, "<>", "Change", right=True)


GAME_MENU = [("resume", "Resume"), ("save", "Save"), ("load", "Load"),
             ("settings", "Options"), ("restart", "Restart"), ("quit", "Quit game")]


def game_menu(c, sel=1):
    g = game_frame()
    c.img.paste(g.img)
    c.px = c.img.load()
    c.blend(0, 0, W, H, NIGHT, 150)
    status_bar(c, "Metroid Fusion")
    panel(c, 8, 17, W - 16, 84)
    # the slot: thumbnail of the save, slot dots
    th = g.img.resize((80, 60), Image.BOX)
    shape(c, 17, 27, 82, 62, 1, SNOW)
    c.img.paste(th, (18, 28))
    c.px = c.img.load()
    x = 110
    c.text(x, 26, "SAVE SLOT", LAVENDER, "small")
    choice(c, x + 80, 35, "Slot 3")
    c.text(x, 50, "Saved today 21:40", SNOW, shadow=SHADOW)
    c.text(x, 62, "Playing for 42 min", GOLD, shadow=SHADOW)
    for i in range(5):
        col = PINK if i == 2 else LAKE
        shape(c, x + i * 10, 78, 7, 7, 2, SHADOW)
        shape(c, x + i * 10, 77, 7, 7, 2, col)
    # quick levels on the right
    c.text(214, 26, "VOLUME", LAVENDER, "small")
    segments(c, 214, 35, 60, n=14)
    c.text(214, 50, "BRIGHTNESS", LAVENDER, "small")
    segments(c, 214, 59, 80, n=14)
    gx, gy, tw, th2 = 8, 108, 98, 50
    for i, (k, n) in enumerate(GAME_MENU):
        x = gx + (i % 3) * (tw + 5)
        y = gy + (i // 3) * (th2 + 6)
        tile(c, x, y, tw, th2, k, n, None, i == sel, icon_y=y + 6)
    pill(c, 8, 223, "B", "Back to game")
    pill(c, W - 8, 223, "A", "Save in slot 3", right=True)


def power(c, sel=2):
    home(c)
    home_hints(c)
    c.blend(0, 0, W, H, NIGHT, 170)
    dw, dh = 236, 120
    dx, dy = (W - dw) // 2, (H - dh) // 2 - 6
    frame(c, dx, dy, dw, dh, NIGHT, SNOW, DEEP, 4, True, LAKE)
    c.text_c(W // 2, dy + 7, "Power", PEACH, bold=True, shadow=SHADOW)
    items = [("sleep", "Sleep"), ("restart", "Restart"), ("power", "Power off")]
    tw = 68
    for i, (k, n) in enumerate(items):
        tile(c, dx + 10 + i * (tw + 7), dy + 22, tw, 58, k, n, None, i == sel, icon_y=dy + 30)
    c.text_c(W // 2, dy + 89, "Hold POWER to open this menu anywhere", LAVENDER, "small")
    w = pill(c, 0, -100, "B", "Cancel")  # measure (drawn off screen)
    pill(c, W // 2 - w // 2, dy + dh - 21, "B", "Cancel")


def volume(c):
    g = game_frame()
    c.img.paste(g.img)
    c.px = c.img.load()
    pw, ph = 150, 26
    x = (W - pw) // 2
    frame(c, x, 8, pw, ph, NIGHT, SNOW, DEEP, 3)
    c.text(x + 8, 15, "Volume", SNOW, bold=True)
    segments(c, x + 54, 15, 60)
    c.text_r(x + pw - 8, 15, "60%", LAVENDER)
    # a toast at the bottom
    tw = 190
    frame(c, (W - tw) // 2, 204, tw, 22, NIGHT, GOLD, DEEP, 3)
    c.text_c(W // 2, 210, "Saved in slot 3", GOLD, bold=True)


def kit_sheet(c):
    """the parts of the kit on one page"""
    c.fill(0, 0, W, H, 0x101a3c)
    for yy in range(0, H, 4):
        for xx in range(0, W, 4):
            c.put(xx, yy, LAKE)
    c.text(6, 4, "aArkOS pocket kit", PEACH, bold=True, shadow=SHADOW)
    c.text(6, 17, "Regular: The quick brown fox jumps 0123456789", SNOW)
    c.text(6, 28, "Bold: Game Boy Advance 21:47 82%", SNOW, bold=True)
    c.text(6, 40, "SMALL: GAMES PLAYED TIME 0123456789", LAVENDER, "small")
    # icons
    names = [n for n in ICONS]
    per = 12
    for i, n in enumerate(names):
        x = 6 + (i % per) * 26
        y = 50 + (i // per) * 26
        c.icon(x, y, n)
    y = 50 + ((len(names) + per - 1) // per) * 26 + 2
    # controls
    tile(c, 6, y, 34, 34, "gba")
    tile(c, 44, y, 34, 34, "snes", sel=True)
    x = 84
    pill(c, x, y, "A", "Open")
    pill(c, x + 50, y, "SELECT", "Search")
    toggle(c, x, y + 20, True)
    toggle(c, x + 24, y + 20, False)
    segments(c, x + 48, y + 21, 70)
    row(c, 6, y + 40, 150, "A row", "value", False)
    row(c, 162, y + 40, 152, "Selected row", "5 min", True, "choice")


SCREENS = [("01-home", lambda c: (home(c), home_hints(c))),
           ("02-games", game_list),
           ("03-settings", settings),
           ("04-settings-display", settings_display),
           ("05-game-menu", game_menu),
           ("06-power", power),
           ("07-volume", volume),
           ("08-kit", kit_sheet)]


def main():
    os.makedirs(OUT, exist_ok=True)
    shots = []
    for name, fn in SCREENS:
        c = Canvas()
        fn(c)
        path = os.path.join(OUT, name + ".png")
        c.save(path)
        shots.append(c.img)
    # contact sheet: 4 x 2 at 1x
    sheet = Image.new("RGB", (4 * (W + 8) + 8, 2 * (H + 8) + 8), rgb(0x05081a))
    for i, im in enumerate(shots):
        sheet.paste(im, (8 + (i % 4) * (W + 8), 8 + (i // 4) * (H + 8)))
    sheet.save(os.path.join(OUT, "sheet.png"))
    print("wrote", OUT)


if __name__ == "__main__":
    main()
