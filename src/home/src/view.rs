// SPDX-License-Identifier: GPL-3.0-or-later
//! The screen (640x480), as in docs/mockups 01-02 (drawn by
//! src/ui/examples/mockups.rs, functions `home` and `home_system`), with
//! the shared widgets:
//!
//!   header  battery, where we are ("aArkOS" on the main list), clock
//!   list    LIST_ROWS rows from TOP, ROW_STEP apart, the selected one a
//!           pink pill; a scroll bar when the list is longer
//!   footer  information on the left (number of systems, position, or an
//!           error in SUNSET), button hints on the right

use ui::draw::Canvas;
use ui::log::log;
use ui::settings::{FontStyle, Settings};
use ui::status::Battery;
use ui::style::Style;
use ui::theme::*;
use ui::widgets::{self as w, Value};

use crate::lists::{Action, ListKey, Mark, Nav, LIST_ROWS};

/// Left edge of the rows (mockups: 12, full width W - 24)
const ROW_X: i32 = 12;
/// Extra space above a row with a separator (Settings on the main list)
const SEP_GAP: i32 = 12;
/// Width the rows give up to the scroll bar
const SCROLLBAR: i32 = 12;

/// The look: typefaces (from the font setting) and wallpaper
pub struct View {
    pub style: Style,
    wallpaper: Option<Canvas>,
    /// battery percentage and clock for previews; None: the real ones
    fixed: Option<(i32, String)>,
}

impl View {
    pub fn new(width: i32, height: i32) -> View {
        View { style: load_style(), wallpaper: w::load_wallpaper(width, height), fixed: None }
    }

    /// For previews: the same battery and clock every time
    pub fn preview(width: i32, height: i32) -> View {
        View { fixed: Some((82, "21:47".into())), ..View::new(width, height) }
    }

    /// The font setting may have changed (SIGUSR1, contract C8)
    pub fn reload(&mut self) {
        self.style = load_style();
    }
}

/// The typefaces of the font setting; the pixel font if DejaVu can't be
/// read (it is built in, so Home always has something to draw with)
fn load_style() -> Style {
    let font = Settings::load().font;
    Style::load(font).unwrap_or_else(|e| {
        log("home", &format!("cannot load the {} font ({e}), using pixel", font.name()));
        Style::load(FontStyle::Pixel).expect("the pixel font is built in")
    })
}

/// Draw the screen; `error` replaces the information in the footer
pub fn draw(c: &mut Canvas, nav: &Nav, v: &mut View, error: Option<&str>) {
    let width = c.w;
    let s = &mut v.style;
    w::background(c, v.wallpaper.as_ref());

    let path: Vec<&str> = nav.stack.iter().skip(1).map(|p| p.title.as_str()).collect();
    let title = if path.is_empty() { "aArkOS".to_string() } else { path.join(" › ") };
    match &v.fixed {
        Some((pct, clock)) => {
            w::header_with(c, s, &title, Some(Battery { percent: *pct, charging: false }), clock)
        }
        None => w::header(c, s, &title),
    }

    let page = nav.page();
    let mut y = w::TOP;

    // a message above the entries (no games on the card)
    for (i, line) in page.note.iter().enumerate() {
        let col = if i == 0 { GOLD } else { SNOW };
        let t = w::fit(&mut *s.item, line, width - 2 * (ROW_X + 16));
        w::text(c, &mut *s.item, ROW_X + 16, y + (w::ROW - s.lh_item) / 2, col, &t);
        y += w::ROW_STEP;
    }
    if !page.note.is_empty() {
        y += w::ROW_STEP;
    }
    let list_top = y;

    let rows = page.rows();
    let n = page.entries.len();
    let scrollbar = n > rows;
    let rw = width - 2 * ROW_X - if scrollbar { SCROLLBAR } else { 0 };
    // spaces after a value that has the resume dot to its right
    let pad = " ".repeat((28 / s.small.width(" ").max(1) + 1) as usize);
    for i in page.top..(page.top + rows).min(n) {
        let e = &page.entries[i];
        let sel = i == page.sel;
        if e.separator && i > page.top {
            y += SEP_GAP;
            w::separator(c, ROW_X + 16, y - 8, rw - 32);
        }
        let padded;
        let value = match (e.mark, e.detail.as_str()) {
            (Mark::Folder, "") => Value::Arrow,
            (Mark::Folder, d) => Value::TextArrow(d),
            (_, "") => Value::None,
            (Mark::Resume, d) => {
                padded = format!("{d}{pad}");
                Value::Text(&padded)
            }
            (Mark::None, d) => Value::Text(d),
        };
        w::row(c, s, ROW_X, y, rw, w::ROW, &e.label, value, sel);
        if e.mark == Mark::Resume {
            // a game with an automatic save state continues where it was left
            c.rrect(ROW_X + rw - 34, y + 11, 10, 10, 5, if sel { NIGHT } else { PINK });
        }
        y += w::ROW_STEP;
    }

    if scrollbar {
        let track = rows as i32 * w::ROW_STEP - (w::ROW_STEP - w::ROW);
        let x = width - ROW_X - 6;
        c.rrect(x, list_top, 5, track, 2, LAKE);
        let thumb = (track * rows as i32 / n as i32).max(16);
        let pos = (track - thumb) * page.top as i32 / (n - rows) as i32;
        c.rrect(x, list_top + pos, 5, thumb, 2, PINK);
    }

    // footer: information (or the error) on the left, hints on the right
    let info = if nav.stack.len() == 1 {
        match page.entries.iter().filter(|e| matches!(e.action, Action::Open(ListKey::System(_)))).count() {
            0 => String::new(),
            1 => "1 system".into(),
            k => format!("{k} systems"),
        }
    } else if n > 0 {
        format!("{} / {n}", page.sel + 1)
    } else {
        String::new()
    };
    let mut hints: Vec<(&str, &str)> = Vec::new();
    match page.selected().map(|e| (&e.action, e.mark)) {
        Some((Action::Open(_) | Action::Settings, _)) => hints.push(("A", "open")),
        Some((Action::Launch(_), Mark::Resume)) => hints.push(("A", "resume")),
        Some((Action::Launch(_), _)) => hints.push(("A", "play")),
        None => {}
    }
    if nav.stack.len() > 1 {
        hints.push(("B", "back"));
    }
    match error {
        Some(e) => w::footer(c, s, e, SUNSET, &hints),
        None => w::footer(c, s, &info, LAVENDER, &hints),
    }
}

// the list (with one separator) fits above the footer on a 640x480 screen
const _: () = assert!(
    w::TOP + LIST_ROWS as i32 * w::ROW_STEP - (w::ROW_STEP - w::ROW) + SEP_GAP <= 480 - w::FOOTER - 4
);
