// SPDX-License-Identifier: GPL-3.0-or-later
//! The screen (640x480), in the look of the system menu:
//!
//!   header  "aArkOS", where we are, battery and clock
//!   list    LIST_ROWS rows, the selected one highlighted, a scroll bar
//!   footer  button hints and the position in the list

use ui::draw::Canvas;
use ui::font::{Font, BOLD, REGULAR};
use ui::palette as pal;
use ui::status;

use crate::lists::{Action, Mark, Nav, LIST_ROWS};
use crate::persist::Launch;

const ROW: i32 = 34;
const HEADER_RULE: i32 = 50;
const LIST_TOP: i32 = 58;
/// footer rule, from the bottom of the screen (442 on the 480 lines of the R36S)
const FOOTER_FROM_BOTTOM: i32 = 38;
const MARGIN: i32 = 20;

pub struct Fonts {
    title: Font,
    item: Font,
    small: Font,
}

impl Fonts {
    pub fn load() -> std::io::Result<Fonts> {
        let regular = ui::font::load_file(REGULAR)?;
        let bold = ui::font::load_file(BOLD)?;
        Ok(Fonts {
            title: Font::new(&bold, 24.0)?,
            item: Font::new(&regular, 20.0)?,
            small: Font::new(&regular, 15.0)?,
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

/// Battery and clock at the right of the header; returns the left end
fn status_area(c: &mut Canvas, f: &mut Fonts, right: i32) -> i32 {
    let clock = status::clock();
    let mut x = right;
    c.text_right(&mut f.item, x, 15, pal::TEXT, &clock);
    x -= f.item.width(&clock) + 20;
    if let Some(b) = status::battery() {
        let pct = format!("{}%", b.percent);
        let low = b.percent <= 15 && !b.charging;
        c.text_right(&mut f.item, x, 15, if low { pal::BAD } else { pal::TEXT }, &pct);
        let bx = x - f.item.width(&pct) - 38;
        c.rrect(bx, 19, 28, 15, 3, pal::DIM);
        c.rrect(bx + 2, 21, 24, 11, 2, pal::PANEL);
        c.fill(bx + 28, 23, 3, 7, pal::DIM);
        if b.percent > 0 {
            let col = if b.charging { pal::TITLE } else if low { pal::BAD } else { pal::TEXT };
            c.fill(bx + 3, 22, 22 * b.percent.min(100) / 100, 9, col);
        }
        x = bx - 4;
    }
    x
}

/// Draw the screen; `error` replaces the button hints
pub fn draw(c: &mut Canvas, nav: &Nav, f: &mut Fonts, error: Option<&str>) {
    let w = c.w;
    c.clear(pal::PANEL);

    // header: title, where we are, status
    let mut x = c.text(&mut f.title, MARGIN, 12, pal::TITLE, "aArkOS");
    let status_left = status_area(c, f, w - MARGIN);
    let path: Vec<&str> = nav.stack.iter().skip(1).map(|p| p.title.as_str()).collect();
    if !path.is_empty() {
        x += 14;
        let crumb = fit_left(&mut f.item, &path.join(" › "), status_left - 16 - x);
        c.text(&mut f.item, x, 15, pal::DIM, &crumb);
    }
    c.fill(16, HEADER_RULE, w - 32, 1, pal::RULE);

    let page = nav.page();
    let mut y = LIST_TOP;

    // message above the entries
    for (i, line) in page.note.iter().enumerate() {
        let col = if i == 0 { pal::WARN } else { pal::TEXT };
        let s = fit(&mut f.item, line, w - 2 * MARGIN - 8);
        c.text(&mut f.item, MARGIN + 8, y + 5, col, &s);
        y += ROW;
    }
    if !page.note.is_empty() {
        y += ROW;
    }

    // entries
    let rows = page.rows();
    let n = page.entries.len();
    let scrollbar = n > rows;
    let row_right = if scrollbar { w - 24 } else { w - 10 };
    for i in page.top..(page.top + rows).min(n) {
        let e = &page.entries[i];
        let selected = i == page.sel;
        if selected {
            c.rrect(10, y, row_right - 10, ROW - 4, 7, pal::SEL);
            c.fill(10, y + 7, 3, ROW - 18, pal::ACCENT);
        }
        let mut right = row_right - 14;
        match e.mark {
            Mark::Folder => {
                c.text_right(&mut f.item, right, y + 4, pal::DIM, "›");
                right -= f.item.width("›") + 10;
            }
            Mark::Resume => {
                c.rrect(right - 9, y + 11, 9, 9, 5, pal::ACCENT);
                right -= 9 + 12;
            }
            Mark::None => {}
        }
        if !e.detail.is_empty() {
            let d = fit(&mut f.small, &e.detail, 170);
            c.text_right(&mut f.small, right, y + 8, pal::DIM, &d);
            right -= f.small.width(&d) + 16;
        }
        let label = fit(&mut f.item, &e.label, right - (MARGIN + 8));
        c.text(&mut f.item, MARGIN + 8, y + 4, pal::TEXT, &label);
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
    c.fill(16, footer, w - 32, 1, pal::RULE);
    let fy = footer + 11;
    if let Some(err) = error {
        let s = fit(&mut f.small, err, w - 2 * MARGIN);
        c.text(&mut f.small, MARGIN, fy, pal::BAD, &s);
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
    c.text(&mut f.small, MARGIN, fy, pal::DIM, hints.trim_start());
    if n > rows {
        c.text_right(&mut f.small, w - MARGIN, fy, pal::DIM, &format!("{}/{}", page.sel + 1, n));
    }
}

// the list fits above the footer on a 640x480 screen
const _: () = assert!(LIST_TOP + LIST_ROWS as i32 * ROW <= 480 - FOOTER_FROM_BOTTOM);
