// SPDX-License-Identifier: GPL-3.0-or-later
//! The pieces every aArkOS screen is drawn with, as in the mockups
//! (docs/mockups, src/ui/examples/mockups.rs):
//!
//!   header   battery on the left, title in the middle (peach), clock on the
//!            right, a purple rule below (y = 50)
//!   rows     the selected one is a pink pill with dark text (MinUI)
//!   footer   a purple rule (40 px from the bottom), button hints on the
//!            right as snow badges, information on the left
//!   panel    a rounded night-blue box with a purple border (quick menu,
//!            power menu, volume pop-up)
//!
//! Text has the theme's drop shadow, so it reads over the wallpaper.

use crate::draw::Canvas;
use crate::image::load_png;
use crate::pixelfont::Typeface;
use crate::status::{self, Battery};
use crate::style::Style;
use crate::theme::*;

/// The wallpaper (RetroArch's, 320x240 pixel art), drawn 2x
pub const WALLPAPER: &str = "/usr/share/r36s/rgui/aarkos-wallpaper.png";
pub const MARGIN: i32 = 20;
/// header rule
pub const HEADER_RULE: i32 = 50;
/// first row under the header
pub const TOP: i32 = 66;
/// height of a row; rows are ROW_STEP apart
pub const ROW: i32 = 32;
pub const ROW_STEP: i32 = 36;
/// pill rows (panels, game menu)
pub const PILL: i32 = 34;
/// footer rule, from the bottom of the screen
pub const FOOTER: i32 = 40;

/// The wallpaper scaled to `w` x `h` once (AARKOS_WALLPAPER: another file);
/// None if it can't be read (the screen is then plain NIGHT)
pub fn load_wallpaper(w: i32, h: i32) -> Option<Canvas> {
    let path = std::env::var("AARKOS_WALLPAPER").unwrap_or_else(|_| WALLPAPER.to_string());
    let img = load_png(&path).ok()?;
    let mut c = Canvas::new(w, h);
    c.blit_scaled(&img, 0, 0, w, h);
    Some(c)
}

/// The wallpaper (or plain NIGHT) over the whole canvas
pub fn background(c: &mut Canvas, wallpaper: Option<&Canvas>) {
    match wallpaper {
        Some(b) if b.w == c.w && b.h == c.h => c.px.copy_from_slice(&b.px),
        Some(b) => c.blit_scaled(b, 0, 0, c.w, c.h),
        None => c.clear(NIGHT),
    }
}

/// Darken what is on the canvas toward NIGHT (behind menus); `a` = 0-255
pub fn veil(c: &mut Canvas, a: u32) {
    let (w, h) = (c.w, c.h);
    c.fill_blend(0, 0, w, h, NIGHT, a);
}

/// Text with the drop shadow; returns the pen position after it
pub fn text(c: &mut Canvas, f: &mut dyn Typeface, x: i32, y: i32, col: u32, s: &str) -> i32 {
    c.draw_text(f, x + 1, y + 1, SHADOW, s);
    c.draw_text(f, x, y, col, s)
}

/// Shadowed text ending at `x1`
pub fn text_r(c: &mut Canvas, f: &mut dyn Typeface, x1: i32, y: i32, col: u32, s: &str) {
    let w = f.width(s);
    text(c, f, x1 - w, y, col, s);
}

/// Shadowed text centred on `cx`
pub fn text_c(c: &mut Canvas, f: &mut dyn Typeface, cx: i32, y: i32, col: u32, s: &str) {
    let w = f.width(s);
    text(c, f, cx - w / 2, y, col, s);
}

/// `s` cut with an ellipsis to fit `max` pixels
pub fn fit(f: &mut dyn Typeface, s: &str, max: i32) -> String {
    if f.width(s) <= max {
        return s.to_string();
    }
    let ell = f.width("…");
    let mut out = String::new();
    for ch in s.chars() {
        out.push(ch);
        if f.width(&out) + ell > max {
            out.pop();
            break;
        }
    }
    out.trim_end().to_string() + "…"
}

/// `s` cut at the start with an ellipsis to fit `max` pixels (paths: the
/// end matters)
pub fn fit_left(f: &mut dyn Typeface, s: &str, max: i32) -> String {
    if f.width(s) <= max {
        return s.to_string();
    }
    let ell = f.width("…");
    let mut rev: Vec<char> = Vec::new();
    for ch in s.chars().rev() {
        rev.push(ch);
        let cur: String = rev.iter().rev().collect();
        if f.width(&cur) + ell > max {
            rev.pop();
            break;
        }
    }
    "…".to_string() + rev.iter().rev().collect::<String>().trim_start()
}

/// A title in PEACH, centred on `cx`, top at `y`. The pixel font has one
/// size: the title is drawn twice, one pixel apart, to look bold.
pub fn title(c: &mut Canvas, s: &mut Style, cx: i32, y: i32, t: &str) {
    let w = s.title.width(t);
    let x = cx - w / 2;
    if !s.pixel() {
        // DejaVu Bold is taller: a little higher
        text(c, &mut *s.title, x, y - 3, PEACH, t);
        return;
    }
    // shadows first, then the two copies of the text
    c.draw_text(&mut *s.title, x + 1, y + 2, SHADOW, t);
    c.draw_text(&mut *s.title, x + 2, y + 2, SHADOW, t);
    c.draw_text(&mut *s.title, x, y, PEACH, t);
    c.draw_text(&mut *s.title, x + 1, y, PEACH, t);
}

/// Battery icon and percentage at x,y; returns the x after them
pub fn battery(c: &mut Canvas, s: &mut Style, x: i32, y: i32, b: Battery) -> i32 {
    let low = b.percent <= 15 && !b.charging;
    let fill = if b.charging { GOLD } else if low { SUNSET } else { SNOW };
    c.rrect(x, y + 4, 28, 15, 3, LAVENDER);
    c.rrect(x + 2, y + 6, 24, 11, 2, NIGHT);
    c.fill(x + 28, y + 8, 3, 7, LAVENDER);
    if b.percent > 0 {
        c.fill(x + 3, y + 7, 22 * b.percent.min(100) / 100, 9, fill);
    }
    let col = if low { SUNSET } else { SNOW };
    text(c, &mut *s.item, x + 38, y, col, &format!("{}%", b.percent))
}

/// The header with the real battery and clock
pub fn header(c: &mut Canvas, s: &mut Style, t: &str) {
    header_with(c, s, t, status::battery(), &status::clock());
}

/// The header with given battery and clock (previews, mockups)
pub fn header_with(c: &mut Canvas, s: &mut Style, t: &str, bat: Option<Battery>, clock: &str) {
    let w = c.w;
    let y = 14;
    text_r(c, &mut *s.item, w - MARGIN, y, SNOW, clock);
    let right = w - MARGIN - s.item.width(clock) - 16;
    let left = match bat {
        Some(b) => battery(c, s, MARGIN, y, b) + 16,
        None => MARGIN,
    };
    // centred on the screen when it fits, else between battery and clock
    let t = fit_left(&mut *s.title, t, right - left);
    let tw = s.title.width(&t);
    let x = ((w - tw) / 2).clamp(left, (right - tw).max(left));
    title(c, s, x + tw / 2, y, &t);
    c.fill(MARGIN - 4, HEADER_RULE, w - 2 * (MARGIN - 4), 2, PURPLE);
}

/// A button hint, "(A) play": a snow badge with the button, then the label.
/// Returns the x for the next hint.
pub fn hint(c: &mut Canvas, s: &mut Style, x: i32, y: i32, key: &str, label: &str) -> i32 {
    let tw = s.tiny.width(key);
    let kw = tw.max(14) + 10;
    c.rrect(x, y, kw, 22, 11, SNOW);
    c.draw_text(&mut *s.tiny, x + (kw - tw) / 2, y + (22 - s.lh_tiny) / 2, NIGHT, key);
    text(c, &mut *s.small, x + kw + 6, y + (22 - s.lh_small) / 2, SNOW, label) + 18
}

/// Width of a row of hints
pub fn hints_width(s: &mut Style, hints: &[(&str, &str)]) -> i32 {
    let mut total = 0;
    for (k, l) in hints {
        total += s.tiny.width(k).max(14) + 10 + 6 + s.small.width(l) + 18;
    }
    total - 18
}

/// A row of hints starting at x
pub fn hints(c: &mut Canvas, s: &mut Style, x: i32, y: i32, list: &[(&str, &str)]) {
    let mut x = x;
    for (k, l) in list {
        x = hint(c, s, x, y, k, l);
    }
}

/// The footer: a purple rule, `left` (information, or an error in `left_col`)
/// on the left, the hints on the right
pub fn footer(c: &mut Canvas, s: &mut Style, left: &str, left_col: u32, list: &[(&str, &str)]) {
    let (w, h) = (c.w, c.h);
    c.fill(MARGIN - 4, h - FOOTER, w - 2 * (MARGIN - 4), 2, PURPLE);
    let y = h - FOOTER + 9;
    let hw = hints_width(s, list);
    if !left.is_empty() {
        let room = w - 2 * MARGIN - if list.is_empty() { 0 } else { hw + 16 };
        let l = fit(&mut *s.small, left, room);
        text(c, &mut *s.small, MARGIN, y + (22 - s.lh_small) / 2, left_col, &l);
    }
    hints(c, s, w - MARGIN - hw, y, list);
}

/// What a row shows on its right
pub enum Value<'a> {
    None,
    /// a value (LAVENDER), e.g. "< 5 min >" or a count
    Text(&'a str),
    /// "›": opens a page
    Arrow,
    /// a value and "›"
    TextArrow(&'a str),
    /// a slider, percent
    Slider(i32),
    /// a slider and its percentage
    Level(i32),
}

/// A row of a list at x..x+w, `h` high; the selected one is a pink pill
#[allow(clippy::too_many_arguments)]
pub fn row(c: &mut Canvas, s: &mut Style, x: i32, y: i32, w: i32, h: i32, label: &str, v: Value, sel: bool) {
    let (fg, dim) = if sel { (NIGHT, INDIGO) } else { (SNOW, LAVENDER) };
    if sel {
        c.rrect(x, y, w, h, h / 2, PINK);
    }
    let draw = |c: &mut Canvas, f: &mut dyn Typeface, x: i32, y: i32, col: u32, t: &str| {
        if sel {
            c.draw_text(f, x, y, col, t)
        } else {
            text(c, f, x, y, col, t)
        }
    };
    let ty = y + (h - s.lh_item) / 2;
    let sy = y + (h - s.lh_small) / 2 + 1;
    let mut x1 = x + w - 16;
    let (val, arrow) = match v {
        Value::None => (None, false),
        Value::Text(t) => (Some(t), false),
        Value::Arrow => (None, true),
        Value::TextArrow(t) => (Some(t), true),
        Value::Slider(pct) => {
            let sw = 96;
            slider(c, x1 - sw, y + h / 2 - 4, sw, pct, sel);
            x1 -= sw + 16;
            (None, false)
        }
        Value::Level(pct) => {
            let t = format!("{pct}%");
            let tw = s.small.width(&t);
            draw(c, &mut *s.small, x1 - tw, sy, dim, &t);
            x1 -= s.small.width("100%") + 14;
            let sw = 200;
            slider(c, x1 - sw, y + h / 2 - 4, sw, pct, sel);
            x1 -= sw + 16;
            (None, false)
        }
    };
    if arrow {
        let aw = s.item.width("›");
        draw(c, &mut *s.item, x1 - aw, ty, dim, "›");
        x1 -= aw + 12;
    }
    if let Some(t) = val {
        let t = fit(&mut *s.small, t, w / 2);
        let tw = s.small.width(&t);
        draw(c, &mut *s.small, x1 - tw, sy, dim, &t);
        x1 -= tw + 16;
    }
    let label = fit(&mut *s.item, label, x1 - (x + 16));
    draw(c, &mut *s.item, x + 16, ty, fg, &label);
}

/// A slider: track and fill, 8 px high
pub fn slider(c: &mut Canvas, x: i32, y: i32, w: i32, pct: i32, sel: bool) {
    c.rrect(x, y, w, 8, 4, if sel { INDIGO } else { LAKE });
    let f = w * pct.clamp(0, 100) / 100;
    if f > 0 {
        c.rrect(x, y, f.max(8), 8, 4, if sel { NIGHT } else { PINK });
    }
}

/// A rounded panel with the purple border, radius `r`
pub fn panel(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, r: i32) {
    c.rrect(x - 2, y - 2, w + 4, h + 4, r + 2, PURPLE);
    c.rrect(x, y, w, h, r, NIGHT);
}

/// A separator line inside a panel or list
pub fn separator(c: &mut Canvas, x: i32, y: i32, w: i32) {
    c.fill(x, y, w, 2, LAKE);
}

/// An entry with its label centred (power menu); the selected one is a pink
/// pill
#[allow(clippy::too_many_arguments)]
pub fn choice(c: &mut Canvas, s: &mut Style, x: i32, y: i32, w: i32, h: i32, label: &str, sel: bool) {
    let ty = y + (h - s.lh_item) / 2;
    if sel {
        c.rrect(x, y, w, h, h / 2, PINK);
        let tw = s.item.width(label);
        c.draw_text(&mut *s.item, x + (w - tw) / 2, ty, NIGHT, label);
    } else {
        text_c(c, &mut *s.item, x + w / 2, ty, SNOW, label);
    }
}

/// A row of hints centred on `cx` (inside panels)
pub fn hints_c(c: &mut Canvas, s: &mut Style, cx: i32, y: i32, list: &[(&str, &str)]) {
    let w = hints_width(s, list);
    hints(c, s, cx - w / 2, y, list);
}

/// The pop-up of the volume keys: a pill panel at the top of the screen
/// with the label, a slider and the percentage
pub fn osd(c: &mut Canvas, s: &mut Style, label: &str, pct: i32) {
    let (pw, ph) = (320, 46);
    let (px, py) = ((c.w - pw) / 2, 16);
    panel(c, px, py, pw, ph, ph / 2);
    text(c, &mut *s.item, px + 20, py + (ph - s.lh_item) / 2, SNOW, label);
    let t = format!("{pct}%");
    let tw = s.small.width(&t);
    let sy = py + (ph - s.lh_small) / 2 + 1;
    text(c, &mut *s.small, px + pw - 20 - tw, sy, LAVENDER, &t);
    let sx = px + 20 + s.item.width(label) + 16;
    let sw = px + pw - 20 - s.small.width("100%") - 14 - sx;
    slider(c, sx, py + ph / 2 - 4, sw, pct, false);
}
