// SPDX-License-Identifier: GPL-3.0-or-later
//! The screen (640x480), in the look of RetroArch's aArkOS RGUI theme (M1):
//! the night lake wallpaper behind everything, text with a drop shadow,
//! neon rules, the selected entry in pink with a ">" in front.
//!
//!   header  battery, where we are ("aArkOS" on the main list), clock
//!   list    LIST_ROWS rows, a scroll bar
//!   footer  button hints and the position in the list

use ui::draw::Canvas;
use ui::font::{Font, BOLD, REGULAR};
use ui::palette as pal;
use ui::status;

/// The RGUI wallpaper (320x240 pixel art, drawn 2x); AARKOS_WALLPAPER
/// points elsewhere (previews on a PC)
const WALLPAPER: &str = "/usr/share/r36s/rgui/aarkos-wallpaper.png";
/// Text shadow: rgui_shadow_color of the theme (rootfs/rgui/aarkos.cfg)
const SHADOW: u32 = 0x1e0032;

use crate::lists::{Action, Mark, Nav, LIST_ROWS};
use crate::persist::Launch;

const ROW: i32 = 34;
const HEADER_RULE: i32 = 50;
const LIST_TOP: i32 = 58;
/// footer rule, from the bottom of the screen (442 on the 480 lines of the R36S)
const FOOTER_FROM_BOTTOM: i32 = 38;
const MARGIN: i32 = 20;

/// Fonts and wallpaper
pub struct Fonts {
    title: Font,
    item: Font,
    small: Font,
    /// None when the file is missing or unreadable: plain night sky
    wallpaper: Option<Canvas>,
}

impl Fonts {
    pub fn load() -> std::io::Result<Fonts> {
        let regular = ui::font::load_file(REGULAR)?;
        let bold = ui::font::load_file(BOLD)?;
        let path = std::env::var("AARKOS_WALLPAPER").unwrap_or_else(|_| WALLPAPER.to_string());
        // scaled once to the screen: each redraw is then a copy
        let wallpaper = ui::image::load_png(&path).ok().map(|img| {
            let mut c = Canvas::new(640, 480);
            c.blit_scaled(&img, 0, 0, 640, 480);
            c
        });
        Ok(Fonts {
            title: Font::new(&bold, 24.0)?,
            item: Font::new(&regular, 20.0)?,
            small: Font::new(&regular, 15.0)?,
            wallpaper,
        })
    }
}

/// `s` cut with an ellipsis to fit `max` pixels
fn fit(f: &mut Font, s: &str, max: i32) -> String {
    if f.width(s) <= max {
        return s.to_string();
    }
    let ell = f.width("…");
    let mut w = 0;
    let mut out = String::new();
    for ch in s.chars() {
        let cw = f.width(ch.encode_utf8(&mut [0; 4]));
        if w + cw + ell > max {
            break;
        }
        w += cw;
        out.push(ch);
    }
    out.trim_end().to_string() + "…"
}

/// `s` cut at the start with an ellipsis to fit `max` pixels (paths:
/// the end matters)
fn fit_left(f: &mut Font, s: &str, max: i32) -> String {
    if f.width(s) <= max {
        return s.to_string();
    }
    let ell = f.width("…");
    let mut w = 0;
    let mut rev = Vec::new();
    for ch in s.chars().rev() {
        let cw = f.width(ch.encode_utf8(&mut [0; 4]));
        if w + cw + ell > max {
            break;
        }
        w += cw;
        rev.push(ch);
    }
    "…".to_string() + rev.iter().rev().collect::<String>().trim_start()
}

/// Text with the theme's drop shadow (RGUI "menu_rgui_shadows"): readable
/// over the wallpaper
fn stext(c: &mut Canvas, f: &mut Font, x: i32, y: i32, col: u32, s: &str) -> i32 {
    c.text(f, x + 1, y + 1, SHADOW, s);
    c.text(f, x, y, col, s)
}

fn stext_right(c: &mut Canvas, f: &mut Font, x1: i32, y: i32, col: u32, s: &str) {
    let w = f.width(s);
    stext(c, f, x1 - w, y, col, s);
}

/// The wallpaper (or the plain night sky without it)
fn background(c: &mut Canvas, bg: Option<&Canvas>) {
    match bg {
        Some(b) if b.w == c.w && b.h == c.h => c.px.copy_from_slice(&b.px),
        Some(b) => c.blit_scaled(b, 0, 0, c.w, c.h),
        None => c.clear(pal::PANEL),
    }
}

/// Header as in RetroArch's RGUI theme: battery on the left, where we are
/// in the middle (cyan), clock on the right, a neon rule below
fn header(c: &mut Canvas, f: &mut Fonts, title: &str) {
    let w = c.w;
    let clock = status::clock();
    stext_right(c, &mut f.item, w - MARGIN, 14, pal::TEXT, &clock);
    let right = w - MARGIN - f.item.width(&clock) - 16;
    let mut left = MARGIN;
    if let Some(b) = status::battery() {
        let low = b.percent <= 15 && !b.charging;
        let col = if b.charging { pal::TITLE } else if low { pal::BAD } else { pal::TEXT };
        c.rrect(left, 18, 28, 15, 3, pal::DIM);
        c.rrect(left + 2, 20, 24, 11, 2, pal::PANEL);
        c.fill(left + 28, 22, 3, 7, pal::DIM);
        if b.percent > 0 {
            c.fill(left + 3, 21, 22 * b.percent.min(100) / 100, 9, col);
        }
        left = stext(c, &mut f.item, left + 38, 14, if low { pal::BAD } else { pal::TEXT }, &format!("{}%", b.percent)) + 16;
    }
    // centred on the screen when it fits, else between battery and clock
    let room = right - left;
    let t = fit_left(&mut f.title, title, room);
    let tw = f.title.width(&t);
    let x = ((w - tw) / 2).clamp(left, (right - tw).max(left));
    stext(c, &mut f.title, x, 11, pal::TITLE, &t);
    c.fill(MARGIN - 4, HEADER_RULE, w - 2 * (MARGIN - 4), 2, pal::BORDER);
}

/// Draw the screen; `error` replaces the button hints
pub fn draw(c: &mut Canvas, nav: &Nav, f: &mut Fonts, error: Option<&str>) {
    let w = c.w;
    background(c, f.wallpaper.as_ref());

    // header: where we are ("aArkOS" on the main list)
    let path: Vec<&str> = nav.stack.iter().skip(1).map(|p| p.title.as_str()).collect();
    let title = if path.is_empty() { "aArkOS".to_string() } else { path.join(" › ") };
    header(c, f, &title);

    let page = nav.page();
    let mut y = LIST_TOP;

    // message above the entries
    for (i, line) in page.note.iter().enumerate() {
        let col = if i == 0 { pal::WARN } else { pal::TEXT };
        let s = fit(&mut f.item, line, w - 2 * MARGIN - 8);
        stext(c, &mut f.item, MARGIN + 8, y + 5, col, &s);
        y += ROW;
    }
    if !page.note.is_empty() {
        y += ROW;
    }

    // entries: the selected one pink with a ">" in front, as in RGUI
    let rows = page.rows();
    let n = page.entries.len();
    let scrollbar = n > rows;
    let row_right = if scrollbar { w - 24 } else { w - 10 };
    for i in page.top..(page.top + rows).min(n) {
        let e = &page.entries[i];
        let selected = i == page.sel;
        let col = if selected { pal::ACCENT } else { pal::TEXT };
        if selected {
            stext(c, &mut f.item, MARGIN, y + 4, pal::ACCENT, ">");
        }
        let mut right = row_right - 14;
        match e.mark {
            Mark::Folder => {
                stext_right(c, &mut f.item, right, y + 4, if selected { pal::ACCENT } else { pal::DIM }, "›");
                right -= f.item.width("›") + 10;
            }
            Mark::Resume => {
                c.rrect(right - 8, y + 12, 9, 9, 5, SHADOW);
                c.rrect(right - 9, y + 11, 9, 9, 5, pal::ACCENT);
                right -= 9 + 12;
            }
            Mark::None => {}
        }
        if !e.detail.is_empty() {
            let d = fit(&mut f.small, &e.detail, 170);
            stext_right(c, &mut f.small, right, y + 8, pal::DIM, &d);
            right -= f.small.width(&d) + 16;
        }
        let label = fit(&mut f.item, &e.label, right - (MARGIN + 18));
        stext(c, &mut f.item, MARGIN + 18, y + 4, col, &label);
        y += ROW;
    }

    // scroll bar
    if scrollbar {
        let top = LIST_TOP + if page.note.is_empty() { 0 } else { (page.note.len() as i32 + 1) * ROW };
        let track = rows as i32 * ROW - 4;
        c.rrect(w - 16, top, 5, track, 2, pal::TRACK);
        let thumb = (track * rows as i32 / n as i32).max(16);
        let pos = (track - thumb) * page.top as i32 / (n - rows) as i32;
        c.rrect(w - 16, top + pos, 5, thumb, 2, pal::BORDER);
    }

    // footer: hints (or an error), position
    let footer = c.h.max(480) - FOOTER_FROM_BOTTOM;
    c.fill(MARGIN - 4, footer, w - 2 * (MARGIN - 4), 2, pal::BORDER);
    let fy = footer + 11;
    if let Some(err) = error {
        let s = fit(&mut f.small, err, w - 2 * MARGIN);
        stext(c, &mut f.small, MARGIN, fy, pal::BAD, &s);
        return;
    }
    let mut hints = String::new();
    match page.selected().map(|e| (&e.action, e.mark)) {
        Some((Action::Open(_), _)) => hints += "A: open",
        Some((Action::Launch(Launch::Game { .. }), Mark::Resume)) => hints += "A: resume",
        Some((Action::Launch(Launch::Game { .. }), _)) => hints += "A: play",
        Some((Action::Launch(_), _)) => hints += "A: start",
        None => {}
    }
    if nav.stack.len() > 1 {
        hints += "    B: back";
    }
    if n > rows {
        hints += "    L1/R1: page    L2/R2: letter";
    }
    stext(c, &mut f.small, MARGIN, fy, pal::TEXT, hints.trim_start());
    if n > rows {
        stext_right(c, &mut f.small, w - MARGIN, fy, pal::TEXT, &format!("{}/{}", page.sel + 1, n));
    }
}

// the list fits above the footer on a 640x480 screen
const _: () = assert!(LIST_TOP + LIST_ROWS as i32 * ROW <= 480 - FOOTER_FROM_BOTTOM);
