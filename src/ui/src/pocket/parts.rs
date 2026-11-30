// SPDX-License-Identifier: GPL-3.0-or-later
//! The parts every pocket screen is drawn with, as in docs/mockups/pocket
//! (tools/make-ui-mockups.py has the same functions, same measures). They
//! draw, they hold no state: the state and the keys are in [`super::page`].
//!
//! Colours: SNOW text, LAVENDER details, PEACH titles, GOLD numbers and
//! good news; the selected thing is the sunset (GOLD to PINK) with NIGHT
//! text.

use crate::draw::Canvas;
use crate::theme::*;

use super::art::{self, Face, Icon};
use super::paint::{shape, shine, Fill, Frame};
use super::W;

// --- text ---------------------------------------------------------------------

/// Text with its top-left corner at x,y and an optional 1-px shadow below;
/// returns the x after it
pub fn text(c: &mut Canvas, x: i32, y: i32, s: &str, col: u32, face: Face, shadow: Option<u32>) -> i32 {
    if let Some(sh) = shadow {
        art::text(c, x, y + 1, s, sh, face);
    }
    art::text(c, x, y, s, col, face)
}

/// Shadowed SNOW-style text: the usual text over panels and the wallpaper
pub fn label(c: &mut Canvas, x: i32, y: i32, s: &str, col: u32) -> i32 {
    text(c, x, y, s, col, Face::Regular, Some(SHADOW))
}

/// Text centred on `cx`
pub fn text_c(c: &mut Canvas, cx: i32, y: i32, s: &str, col: u32, face: Face, shadow: Option<u32>) {
    text(c, cx - art::width(face, s) / 2, y, s, col, face, shadow);
}

/// Text ending at `x1`
pub fn text_r(c: &mut Canvas, x1: i32, y: i32, s: &str, col: u32, face: Face, shadow: Option<u32>) {
    text(c, x1 - art::width(face, s), y, s, col, face, shadow);
}

// --- fills ----------------------------------------------------------------------

/// The selected thing: the sunset, gold to pink
pub fn sel_fill(y: i32, h: i32) -> Fill {
    Fill::gradient(y, h, &[GOLD, PEACH, PINK])
}

/// A tile: purple to indigo
pub fn tile_fill(y: i32, h: i32) -> Fill {
    Fill::gradient(y, h, &[PURPLE, INDIGO, INDIGO])
}

/// A small sliding thing (scroll thumb, switch on): gold to pink
pub fn hot_fill(y: i32, h: i32) -> Fill {
    Fill::gradient(y, h, &[GOLD, PINK])
}

/// The colours of what is on a part: (text, details)
pub fn ink(sel: bool) -> (u32, u32) {
    if sel {
        (NIGHT, INDIGO)
    } else {
        (SNOW, LAVENDER)
    }
}

/// The shadow of text: none on the selected (light) parts
pub fn ink_shadow(sel: bool) -> Option<u32> {
    (!sel).then_some(SHADOW)
}

// --- panels and tiles -------------------------------------------------------------

/// A colour 24/20/30 lighter: the dots of a tinted panel
fn lighter(a: u32) -> u32 {
    let ch = |s: u32, d: u32| ((a >> s & 255) + d).min(255);
    ch(16, 24) << 16 | ch(8, 20) << 8 | ch(0, 30)
}

/// The big information panel (the "top screen"): `accent` (the colour of
/// what is selected) fading into the night, a SNOW border, dots
pub fn panel(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, accent: u32) {
    Frame::new(Fill::gradient(y, h - 4, &[accent, accent, NIGHT]), SNOW).gloss(PURPLE).draw(c, x, y, w, h);
    let mid = y + h / 2;
    let dot = lighter(accent);
    super::paint::dots(c, x, y, w, h, |yy| if yy > mid { LAKE } else { dot });
}

/// A plain NIGHT box with dots (lists, dialogs)
pub fn well(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, border: u32) {
    Frame::new(NIGHT, border).dots(LAKE).draw(c, x, y, w, h);
}

/// What goes on a tile
#[derive(Clone, Default)]
pub struct TileText<'a> {
    pub label: Option<&'a str>,
    pub sub: Option<&'a str>,
}

/// A tile: icon at `icon_y` (default 4 from the top), a label 27 below the
/// icon top and a small sub-label 38 below; the selected one is the sunset
#[allow(clippy::too_many_arguments)]
pub fn tile(
    c: &mut Canvas,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    icon: Option<&Icon>,
    t: TileText,
    sel: bool,
    icon_y: Option<i32>,
) {
    if sel {
        Frame::new(sel_fill(y, h - 4), SNOW).lip(PINK_LIP).radius(2).gloss(SNOW).draw(c, x, y, w, h);
        c.fill(x + 3, y + 3, 2, 1, SNOW);
        c.fill(x + 3, y + 4, 1, 2, SNOW);
    } else {
        Frame::new(tile_fill(y, h - 4), LAVENDER).lip(INDIGO_LIP).radius(2).gloss(LAVENDER).draw(c, x, y, w, h);
    }
    let (fg, dim) = ink(sel);
    let iy = icon_y.unwrap_or(y + 4);
    if let Some(i) = icon {
        art::icon(c, x + (w - 24) / 2, iy, i);
    }
    if let Some(l) = t.label {
        let face = if sel { Face::Bold } else { Face::Regular };
        text_c(c, x + w / 2, iy + 27, &art::fit(l, w - 6, Face::Regular), fg, face, None);
    }
    if let Some(s) = t.sub {
        text_c(c, x + w / 2, iy + 38, &art::fit(s, w - 6, Face::Small), dim, Face::Small, None);
    }
}

// --- buttons --------------------------------------------------------------------

/// A button: its name in a SNOW key cap; returns the width
pub fn badge(c: &mut Canvas, x: i32, y: i32, key: &str) -> i32 {
    let tw = art::width(Face::Small, key);
    let w = (tw + 6).max(9);
    shape(c, x, y + 1, w, 9, 2, SHADOW);
    shape(c, x, y, w, 9, 2, SNOW);
    art::text(c, x + (w - tw + 1) / 2, y + 2, key, NIGHT, Face::Small);
    w
}

pub fn pill_width(key: &str, label: &str) -> i32 {
    (art::width(Face::Small, key) + 6).max(9) + 4 + art::width(Face::Regular, label) + 10
}

/// A button hint in its own little frame, "[A] Open", left edge at x;
/// returns the width
pub fn pill(c: &mut Canvas, x: i32, y: i32, key: &str, label: &str) -> i32 {
    let w = pill_width(key, label);
    Frame::new(Fill::gradient(y, 11, &[INDIGO, NIGHT]), LAVENDER).radius(2).gloss(PURPLE).draw(c, x, y, w, 15);
    let bw = badge(c, x + 4, y + 2, key);
    art::text(c, x + 4 + bw + 4, y + 2, label, SNOW, Face::Regular);
    w
}

/// Where a hint goes on the bottom row
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Centre,
    Right,
}

/// A button hint for the bottom row of a screen
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    pub key: String,
    pub label: String,
    pub side: Side,
}

impl Hint {
    pub fn new(key: &str, label: &str, side: Side) -> Hint {
        Hint { key: key.into(), label: label.into(), side }
    }
}

/// Row of the hints at the bottom of the screen
pub const HINTS_Y: i32 = 223;

/// The hints along the bottom: Left ones from the left edge, Right ones
/// from the right edge, Centre ones in the middle
pub fn hints(c: &mut Canvas, list: &[Hint]) {
    let mut lx = 8;
    let mut rx = W - 8;
    for h in list.iter().filter(|h| h.side == Side::Left) {
        lx += pill(c, lx, HINTS_Y, &h.key, &h.label) + 4;
    }
    for h in list.iter().filter(|h| h.side == Side::Right) {
        rx -= pill_width(&h.key, &h.label);
        pill(c, rx, HINTS_Y, &h.key, &h.label);
        rx -= 4;
    }
    let centre: Vec<&Hint> = list.iter().filter(|h| h.side == Side::Centre).collect();
    let total: i32 = centre.iter().map(|h| pill_width(&h.key, &h.label) + 4).sum::<i32>() - 4;
    let mut x = (W - total) / 2;
    for h in centre {
        x += pill(c, x, HINTS_Y, &h.key, &h.label) + 4;
    }
}

// --- the top row ------------------------------------------------------------------

/// The battery icon and percentage; returns the x after them
pub fn battery(c: &mut Canvas, x: i32, y: i32, pct: i32, charging: bool) -> i32 {
    c.fill(x, y + 1, 13, 7, LAVENDER);
    c.fill(x + 13, y + 3, 1, 3, LAVENDER);
    c.fill(x + 1, y + 2, 11, 5, NIGHT);
    let col = if charging {
        GOLD
    } else if pct <= 15 {
        SUNSET
    } else {
        SNOW
    };
    c.fill(x + 2, y + 3, (9 * pct.clamp(0, 100) / 100).max(1), 3, col);
    label(c, x + 17, y, &format!("{pct}%"), SNOW)
}

/// What the top row shows
#[derive(Clone, Debug, Default)]
pub struct Status {
    /// None: no battery (a PC)
    pub battery: Option<(i32, bool)>,
    pub clock: String,
}

/// The top row: battery, the place we are in a tab, the clock
pub fn status_bar(c: &mut Canvas, title: &str, st: &Status) {
    if let Some((pct, charging)) = st.battery {
        battery(c, 8, 3, pct, charging);
    }
    let title = &art::fit(title, 180, Face::Bold);
    let tw = art::width(Face::Bold, title);
    let bx = (W - tw) / 2 - 7;
    shape(c, bx - 1, 1, tw + 16, 14, 3, SHADOW);
    shape(c, bx - 1, 0, tw + 16, 14, 3, SNOW);
    shape(c, bx, 0, tw + 14, 13, 2, Fill::gradient(0, 13, &[PURPLE, INDIGO]));
    art::text(c, bx + 7, 2, title, SHADOW, Face::Bold);
    art::text(c, bx + 7, 1, title, PEACH, Face::Bold);
    text_r(c, W - 8, 3, &st.clock, SNOW, Face::Regular, Some(SHADOW));
}

// --- pointers and bars --------------------------------------------------------------

/// The name of the selected thing in a box pointing down at it
pub fn bubble(c: &mut Canvas, cx: i32, y: i32, w: i32, h: i32, title: &str, sub: Option<&str>) {
    let x = cx - w / 2;
    Frame::new(NIGHT, SNOW).draw(c, x, y, w, h);
    for i in 0..5 {
        c.fill(cx - 5 + i, y + h - 1 + i, 11 - 2 * i, 1, SNOW);
        if i < 4 {
            c.fill(cx - 4 + i, y + h - 2 + i, 9 - 2 * i, 1, if i < 2 { DEEP } else { NIGHT });
        }
    }
    text_c(c, cx, y + 4, &art::fit(title, w - 8, Face::Bold), SNOW, Face::Bold, None);
    if let Some(s) = sub {
        text_c(c, cx, y + 15, s, LAVENDER, Face::Small, None);
    }
}

/// A horizontal scroll bar with "03/12" at its right end
pub fn hscroll(c: &mut Canvas, x: i32, y: i32, w: i32, pos: usize, n: usize) {
    let t = format!("{:02}/{:02}", pos + 1, n);
    let bw = w - art::width(Face::Regular, &t) - 8;
    shape(c, x, y, bw, 5, 2, SHADOW);
    shape(c, x + 1, y + 1, bw - 2, 3, 1, LAKE);
    let (pos, n) = (pos as i32, n as i32);
    let tw = (bw / n.max(1)).max(10);
    let tx = x + (bw - tw) * pos / (n - 1).max(1);
    shape(c, tx, y, tw, 5, 2, hot_fill(y, 5));
    text_r(c, x + w, y - 2, &t, LAVENDER, Face::Regular, Some(SHADOW));
}

/// A vertical scroll bar: `visible` of `n` rows from `top`
pub fn vscroll(c: &mut Canvas, x: i32, y: i32, h: i32, top: usize, visible: usize, n: usize) {
    shape(c, x, y, 5, h, 2, SHADOW);
    shape(c, x + 1, y + 1, 3, h - 2, 1, LAKE);
    let (top, visible, n) = (top as i32, visible as i32, n as i32);
    let th = (h * visible / n.max(1)).max(8);
    let ty = y + (h - th) * top / (n - visible).max(1);
    shape(c, x, ty, 5, th, 2, hot_fill(ty, th));
}

// --- controls ------------------------------------------------------------------------

/// A level as `n` blocks (GBA style), PINK to GOLD; returns the x after it
pub fn segments(c: &mut Canvas, x: i32, y: i32, pct: i32, n: i32, sel: bool) -> i32 {
    let on = (pct * n + 50) / 100;
    const RAMP: [u32; 5] = [PINK, PINK, PEACH, PEACH, GOLD];
    for i in 0..n {
        let bx = x + i * 6;
        c.fill(bx, y + 1, 5, 7, SHADOW);
        let lit = if sel { NIGHT } else { RAMP[(i * 5 / n) as usize] };
        let off = if sel { PINK_LIP } else { LAKE };
        c.fill(bx, y, 5, 7, if i < on { lit } else { off });
        if i < on {
            c.fill(bx, y, 5, 1, if sel { INDIGO } else { SNOW });
            c.fill(bx, y + 6, 5, 1, if sel { NIGHT } else { PINK_LIP });
        }
    }
    x + n * 6 - 1
}

/// A switch, 18x9: knob on the right and the sunset when on
pub fn toggle(c: &mut Canvas, x: i32, y: i32, on: bool, sel: bool) -> i32 {
    let track: Fill = match (on, sel) {
        (true, false) => hot_fill(y, 9),
        (true, true) => NIGHT.into(),
        (false, true) => PINK_LIP.into(),
        (false, false) => LAKE.into(),
    };
    shape(c, x, y + 1, 18, 9, 3, SHADOW);
    shape(c, x, y, 18, 9, 3, track);
    let kx = if on { x + 10 } else { x + 1 };
    shape(c, kx, y + 1, 7, 7, 2, if on { SNOW } else { LAVENDER });
    x + 18
}

/// "‹ value ›" ending at x1
pub fn choice(c: &mut Canvas, x1: i32, y: i32, value: &str, sel: bool) {
    let (fg, dim) = ink(sel);
    let mut x = x1 - art::width(Face::Regular, "›");
    art::text(c, x, y, "›", dim, Face::Regular);
    x -= art::width(Face::Regular, value) + 5;
    art::text(c, x, y, value, fg, Face::Regular);
    art::text(c, x - 5 - art::width(Face::Regular, "‹"), y, "‹", dim, Face::Regular);
}

/// What a list row shows on its right
#[derive(Clone, Debug, PartialEq)]
pub enum Value<'a> {
    None,
    Text(&'a str),
    /// "›": opens a page (with a value before it)
    Arrow(Option<&'a str>),
    /// "‹ value ›"
    Choice(&'a str),
    Toggle(bool),
    /// blocks and "80%"
    Level(i32),
    /// a dot (favourite, has saves)
    Mark,
}

pub const ROW_H: i32 = 16;

/// A list row; the selected one is a sunset frame
pub fn row(c: &mut Canvas, x: i32, y: i32, w: i32, label_: &str, v: &Value, sel: bool) {
    if sel {
        Frame::new(sel_fill(y, 12), SNOW).lip(PINK_LIP).radius(2).gloss(SNOW).draw(c, x, y, w, ROW_H);
    }
    let (fg, dim) = ink(sel);
    let sh = ink_shadow(sel);
    let room = match v {
        Value::None => 10,
        Value::Text(t) => art::width(Face::Regular, t) + 10,
        Value::Arrow(_) => 20,
        Value::Mark => 10,
        Value::Choice(_) => 70,
        Value::Toggle(_) => 26,
        Value::Level(_) => 100,
    };
    let face = if sel { Face::Bold } else { Face::Regular };
    text(c, x + 7, y + 3, &art::fit(label_, w - 14 - room, face), fg, face, sh);
    let x1 = x + w - 7;
    match v {
        Value::None => {}
        Value::Text(t) => text_r(c, x1, y + 3, t, dim, Face::Regular, sh),
        Value::Arrow(t) => {
            text_r(c, x1, y + 3, "›", dim, Face::Regular, sh);
            if let Some(t) = t {
                text_r(c, x1 - 9, y + 3, t, dim, Face::Regular, sh);
            }
        }
        Value::Choice(t) => choice(c, x1, y + 3, t, sel),
        Value::Toggle(on) => {
            toggle(c, x1 - 18, y + 3, *on, sel);
        }
        Value::Level(pct) => {
            text_r(c, x1, y + 3, &format!("{pct}%"), dim, Face::Regular, sh);
            segments(c, x1 - art::width(Face::Regular, "100%") - 66, y + 4, *pct, 10, sel);
        }
        Value::Mark => {
            c.fill(x1 - 3, y + 6, 3, 3, dim);
        }
    }
}

// --- the home row -----------------------------------------------------------------------

/// The home row: tiles on a shelf, the selected one taller, raised, the
/// sunset, with `action` on its lip and sparkles; the others run off both
/// edges. `y` = top of the unselected tiles - 4.
pub fn carousel(c: &mut Canvas, icons: &[Icon], sel: usize, y: i32, action: &str) {
    shape(c, 6, y + 13, W - 12, 20, 3, SHADOW);
    shape(c, 6, y + 11, W - 12, 20, 3, PURPLE);
    shape(c, 7, y + 12, W - 14, 17, 2, Fill::gradient(y + 12, 17, &[INDIGO, LAKE, NIGHT]));
    c.fill(10, y + 12, W - 20, 1, LAVENDER);
    let cx = W / 2;
    const STEP: i32 = 46;
    for k in -4i32..=4 {
        let i = sel as i32 + k;
        if k == 0 || i < 0 || i >= icons.len() as i32 {
            continue;
        }
        let x = cx + k * STEP + if k > 0 { 8 } else { -8 } - 16;
        tile(c, x, y + 4, 32, 32, Some(&icons[i as usize]), TileText::default(), false, None);
    }
    let Some(icon) = icons.get(sel) else { return };
    let x = cx - 22;
    shape(c, x + 1, y - 1, 44, 54, 3, SHADOW); // raised: a deeper shadow
    Frame::new(sel_fill(y - 6, 38), SNOW).lip(PINK_LIP).gloss(SNOW).draw(c, x, y - 6, 44, 54);
    shape(c, x + 1, y + 33, 42, 13, 2, Fill::gradient(y + 33, 13, &[SUNSET, PINK_LIP]));
    c.fill(x + 3, y + 33, 38, 1, PINK);
    c.fill(x + 4, y - 3, 3, 1, SNOW);
    c.fill(x + 4, y - 2, 1, 2, SNOW);
    art::icon(c, x + 10, y + 3, icon);
    text_c(c, cx, y + 37, action, SNOW, Face::Small, Some(SHADOW));
    shine(c, x - 4, y - 2, GOLD);
    shine(c, x + 50, y + 6, SNOW);
    c.put(x + 47, y - 6, PEACH, 255);
    c.put(x - 6, y + 12, PINK, 255);
}

/// A number in bold over its small label
pub fn stat(c: &mut Canvas, cx: i32, y: i32, value: &str, label_: &str) {
    text_c(c, cx, y, value, SNOW, Face::Bold, Some(SHADOW));
    text_c(c, cx, y + 12, label_, LAVENDER, Face::Small, None);
}

/// A row of 5-px dots, the `cur` one PINK (save slots, pages)
pub fn dots_row(c: &mut Canvas, x: i32, y: i32, n: usize, cur: usize) {
    for i in 0..n {
        let dx = x + i as i32 * 10;
        shape(c, dx, y + 1, 7, 7, 2, SHADOW);
        shape(c, dx, y, 7, 7, 2, if i == cur { PINK } else { LAKE });
    }
}

/// A message at the bottom of the screen, framed in `col` (GOLD: good
/// news, SUNSET: an error)
pub fn toast(c: &mut Canvas, msg: &str, col: u32) {
    let w = (art::width(Face::Bold, msg) + 24).max(120);
    Frame::new(NIGHT, col).draw(c, (W - w) / 2, 204, w, 22);
    text_c(c, W / 2, 210, msg, col, Face::Bold, None);
}

/// The pop-up of the volume and brightness keys
pub fn osd(c: &mut Canvas, name: &str, pct: i32) {
    let (pw, ph) = (150, 26);
    let x = (W - pw) / 2;
    Frame::new(NIGHT, SNOW).draw(c, x, 8, pw, ph);
    art::text(c, x + 8, 15, name, SNOW, Face::Bold);
    segments(c, x + 54, 15, pct, 10, false);
    text_r(c, x + pw - 8, 15, &format!("{pct}%"), LAVENDER, Face::Regular, None);
}
