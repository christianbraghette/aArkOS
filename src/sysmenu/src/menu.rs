// SPDX-License-Identifier: GPL-3.0-or-later
//! The menu: its entries, what it knows about the game, and how it is drawn.
//!
//! Without a game: one column, 480 pixels wide. With a game: the game
//! entries first, then the system ones, in a 616 pixel panel whose right
//! side shows the game and, on Save state / Load state, the thumbnail of
//! the chosen slot.

use std::path::Path;
use std::time::UNIX_EPOCH;

use ui::draw::Canvas;
use ui::font::{Font, BOLD, REGULAR};
use ui::{image, palette as pal, settings, status};

use crate::retroarch::{self, Game, AUTO, SLOTS};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Item {
    Continue,
    SaveState,
    LoadState,
    QuitGame,
    Advanced,
    Volume,
    Brightness,
    Profile,
    Screenshot,
    Sleep,
    Restart,
    PowerOff,
    Recovery,
}

/// Entries shown only while a game runs, at the top
const GAME_ITEMS: [Item; 5] = [Item::Continue, Item::SaveState, Item::LoadState, Item::QuitGame, Item::Advanced];
/// Entries shown always
const SYSTEM_ITEMS: [Item; 8] = [
    Item::Volume,
    Item::Brightness,
    Item::Profile,
    Item::Screenshot,
    Item::Sleep,
    Item::Restart,
    Item::PowerOff,
    Item::Recovery,
];

impl Item {
    fn label(self) -> &'static str {
        match self {
            Item::Continue => "Continue",
            Item::SaveState => "Save state",
            Item::LoadState => "Load state",
            Item::QuitGame => "Quit game",
            Item::Advanced => "Advanced (RetroArch menu)",
            Item::Volume => "Volume",
            Item::Brightness => "Brightness",
            Item::Profile => "Performance",
            Item::Screenshot => "Screenshot",
            Item::Sleep => "Sleep",
            Item::Restart => "Restart",
            Item::PowerOff => "Power off",
            Item::Recovery => "Reboot to recovery",
        }
    }

    /// Asks for a second A before acting
    pub fn confirms(self) -> bool {
        matches!(self, Item::QuitGame | Item::Restart | Item::PowerOff | Item::Recovery)
    }
}

const PROFILE_NAMES: [&str; 3] = ["Power saving", "Balanced", "Performance"];

pub struct Fonts {
    title: Font,
    item: Font,
    /// entries of the (longer) menu with a game
    row: Font,
    /// game name
    name: Font,
    small: Font,
}

impl Fonts {
    pub fn load() -> std::io::Result<Fonts> {
        let regular = ui::font::load_file(REGULAR)?;
        let bold = ui::font::load_file(BOLD)?;
        Ok(Fonts {
            title: Font::new(&bold, 24.0)?,
            item: Font::new(&regular, 20.0)?,
            row: Font::new(&regular, 18.0)?,
            name: Font::new(&bold, 18.0)?,
            small: Font::new(&regular, 15.0)?,
        })
    }
}

/// A save state slot of the game
pub struct Slot {
    /// modification time of the state file (seconds since 1970), None when
    /// there is no state
    pub saved: Option<i64>,
    pub thumb: Option<Canvas>,
}

/// What the menu shows about the running game
pub struct GameView {
    pub name: String,
    pub core: Option<String>,
    /// the ROM path is known, so are the state files
    pub known: bool,
    /// AUTO, 0, 1, ... SLOTS-1 (index slot + 1)
    pub slots: Vec<Slot>,
    /// slot chosen on Save state (0..SLOTS-1)
    pub save: i32,
    /// slot chosen on Load state (AUTO or 0..SLOTS-1)
    pub load: i32,
    /// the paused game, scaled for the preview box
    pub frame: Canvas,
}

/// Size of the preview box on the right side
const BOX_W: i32 = 248;
const BOX_H: i32 = 186;

/// `w`x`h` scaled to fit the preview box, keeping the aspect ratio
fn fit(w: i32, h: i32) -> (i32, i32) {
    if w <= 0 || h <= 0 {
        return (BOX_W, BOX_H);
    }
    if w * BOX_H > h * BOX_W {
        (BOX_W, (h * BOX_W / w).max(1))
    } else {
        ((w * BOX_H / h).max(1), BOX_H)
    }
}

fn mtime(p: &Path) -> Option<i64> {
    let t = std::fs::metadata(p).ok()?.modified().ok()?;
    Some(t.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64)
}

impl GameView {
    /// Look at the game's state files; `cur` is RetroArch's current slot,
    /// `screen` the paused game
    pub fn new(game: &Game, cur: i32, screen: &Canvas) -> GameView {
        let slots: Vec<Slot> = (AUTO..SLOTS)
            .map(|n| {
                let state = game.state_path(n);
                let saved = state.as_deref().and_then(mtime);
                let thumb = state
                    .filter(|_| saved.is_some())
                    .and_then(|s| image::load_png(&retroarch::thumb_path(&s).to_string_lossy()).ok());
                Slot { saved, thumb }
            })
            .collect();
        let save = cur.clamp(0, SLOTS - 1);
        // Load: the newest state, else the current slot
        let load = (AUTO..SLOTS)
            .filter_map(|n| Some((slots[(n + 1) as usize].saved?, n)))
            .max()
            .map_or(save, |(_, n)| n);
        let (fw, fh) = fit(screen.w, screen.h);
        let mut frame = Canvas::new(fw, fh);
        frame.blit_scaled(screen, 0, 0, fw, fh);
        GameView {
            name: game.name().unwrap_or_else(|| "Game".to_string()),
            core: game.core.clone(),
            known: game.rom.is_some(),
            slots,
            save,
            load,
            frame,
        }
    }

    pub fn slot(&self, n: i32) -> &Slot {
        &self.slots[(n.clamp(AUTO, SLOTS - 1) + 1) as usize]
    }

    /// Lowest slot offered on Load state: "Resume" only when there is an
    /// auto state to load
    pub fn load_min(&self) -> i32 {
        if self.slot(AUTO).saved.is_some() {
            AUTO
        } else {
            0
        }
    }
}

pub fn slot_name(n: i32) -> String {
    if n == AUTO {
        "Resume".to_string()
    } else {
        format!("Slot {n}")
    }
}

pub struct Menu {
    pub items: Vec<Item>,
    pub sel: usize,
    pub values: settings::Settings,
    /// item waiting for a second A
    pub confirm: Option<Item>,
    /// message in the footer, with its colour
    pub note: Option<(String, u32)>,
    pub game: Option<GameView>,
}

impl Menu {
    pub fn new(values: settings::Settings, game: Option<GameView>) -> Menu {
        let first: &[Item] = if game.is_some() { &GAME_ITEMS } else { &GAME_ITEMS[..1] };
        Menu {
            items: first.iter().chain(SYSTEM_ITEMS.iter()).copied().collect(),
            sel: 0,
            values,
            confirm: None,
            note: None,
            game,
        }
    }

    pub fn item(&self) -> Item {
        self.items[self.sel]
    }
}

/// "25 Nov 14:02", local time
fn date(secs: i64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let t = secs as _;
    // SAFETY: localtime_r() with valid pointers to locals.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        tm
    };
    let month = MONTHS.get(tm.tm_mon as usize).copied().unwrap_or("?");
    format!("{} {} {:02}:{:02}", tm.tm_mday, month, tm.tm_hour, tm.tm_min)
}

/// `s` cut with an ellipsis to fit `w` pixels
fn ellipsize(f: &mut Font, s: &str, w: i32) -> String {
    if f.width(s) <= w {
        return s.to_string();
    }
    let mut out: String = s.to_string();
    while !out.is_empty() && f.width(&out) + f.width("\u{2026}") > w {
        out.pop();
    }
    out.trim_end().to_string() + "\u{2026}"
}

/// Geometry of the two layouts
struct Layout {
    /// panel width
    pw: i32,
    /// row height
    row: i32,
    /// list width
    lw: i32,
    /// text offset in a row
    toff: i32,
    /// slider start (from the list's left edge)
    slider_x: i32,
    /// extra space between the game and the system entries
    gap: i32,
    /// space above the list (header) and below it (footer)
    top: i32,
}

const PLAIN: Layout = Layout { pw: 480, row: 31, lw: 460, toff: 3, slider_x: 208, gap: 0, top: 58 };
const WITH_GAME: Layout = Layout { pw: 616, row: 26, lw: 330, toff: 2, slider_x: 130, gap: 10, top: 56 };
const BOTTOM: i32 = 56;

fn slider(c: &mut Canvas, f: &mut Font, x: i32, y: i32, x1: i32, pct: Option<i32>) {
    // the value takes the last 62 pixels
    let w = x1 - 62 - x;
    c.rrect(x, y + 8, w, 8, 4, pal::TRACK);
    if let Some(p) = pct.filter(|&p| p > 0) {
        c.rrect(x, y + 8, w * p.min(100) / 100, 8, 4, pal::ACCENT);
    }
    let v = pct.map_or("--".to_string(), |p| format!("{p}%"));
    c.text_right(f, x1, y, pal::TEXT, &v);
}

fn header(c: &mut Canvas, f: &mut Fonts, px: i32, py: i32, pw: i32) {
    c.text(&mut f.title, px + 20, py + 14, pal::TITLE, "aArkOS");
    let clock = status::clock();
    let mut x = px + pw - 20;
    c.text_right(&mut f.item, x, py + 17, pal::TEXT, &clock);
    x -= f.item.width(&clock) + 20;
    if let Some(b) = status::battery() {
        let pct = format!("{}%", b.percent);
        let low = b.percent <= 15 && !b.charging;
        c.text_right(&mut f.item, x, py + 17, if low { pal::BAD } else { pal::TEXT }, &pct);
        let bx = x - f.item.width(&pct) - 38;
        c.rrect(bx, py + 21, 28, 15, 3, pal::DIM);
        c.rrect(bx + 2, py + 23, 24, 11, 2, pal::PANEL);
        c.fill(bx + 28, py + 25, 3, 7, pal::DIM);
        if b.percent > 0 {
            let col = if b.charging {
                pal::TITLE
            } else if low {
                pal::BAD
            } else {
                pal::TEXT
            };
            c.fill(bx + 3, py + 24, 22 * b.percent.min(100) / 100, 9, col);
        }
    }
    c.fill(px + 16, py + 50, pw - 32, 1, pal::RULE);
}

/// Right side: the game, and the slot chosen on Save / Load state
fn side(c: &mut Canvas, f: &mut Fonts, g: &GameView, item: Item, x: i32, y: i32) {
    let name = ellipsize(&mut f.name, &g.name, BOX_W);
    c.text(&mut f.name, x, y, pal::TITLE, &name);
    if let Some(core) = &g.core {
        c.text(&mut f.small, x, y + 24, pal::DIM, core);
    }

    let by = y + 52;
    c.rrect(x - 2, by - 2, BOX_W + 4, BOX_H + 4, 6, pal::RULE);
    c.fill(x, by, BOX_W, BOX_H, 0x050a19);
    let centre = |c: &mut Canvas, f: &mut Font, col: u32, s: &str| {
        c.text_centre(f, x + BOX_W / 2, by + (BOX_H - f.height) / 2, col, s);
    };

    let slot = match item {
        Item::SaveState => Some(g.save),
        Item::LoadState => Some(g.load),
        _ => None,
    };
    // caption: slot name, date of the state, what A does
    let (title, when, hint) = match slot {
        None => {
            let (w, h) = (g.frame.w, g.frame.h);
            c.blit_scaled(&g.frame, x + (BOX_W - w) / 2, by + (BOX_H - h) / 2, w, h);
            ("Paused".to_string(), String::new(), String::new())
        }
        Some(n) => {
            let s = g.slot(n);
            match (&s.thumb, s.saved) {
                _ if !g.known => centre(c, &mut f.row, pal::DIM, "No preview"),
                (Some(t), _) => {
                    let (w, h) = fit(t.w, t.h);
                    c.blit_scaled(t, x + (BOX_W - w) / 2, by + (BOX_H - h) / 2, w, h);
                }
                (None, Some(_)) => centre(c, &mut f.row, pal::DIM, "No preview"),
                (None, None) => centre(c, &mut f.row, pal::DIM, "Empty"),
            }
            let when = s.saved.filter(|_| g.known).map(date).unwrap_or_default();
            let hint = match (item, s.saved) {
                (Item::SaveState, Some(_)) if g.known => "A: save here (replaces it)",
                (Item::SaveState, _) => "A: save here",
                (_, None) if g.known => "Nothing saved here yet",
                _ => "A: load this state",
            };
            (slot_name(n), when, hint.to_string())
        }
    };
    c.text(&mut f.row, x, by + BOX_H + 10, pal::TEXT, &title);
    c.text_right(&mut f.small, x + BOX_W, by + BOX_H + 13, pal::DIM, &when);
    c.text(&mut f.small, x, by + BOX_H + 38, pal::DIM, &hint);
}

pub fn draw(c: &mut Canvas, bg: &Canvas, m: &Menu, f: &mut Fonts) {
    let l = if m.game.is_some() { &WITH_GAME } else { &PLAIN };
    let rows = m.items.len() as i32;
    let ph = l.top + rows * l.row + l.gap + BOTTOM;
    let (px, py) = ((c.w - l.pw) / 2, (c.h - ph) / 2);

    c.px.copy_from_slice(&bg.px);
    c.rrect(px - 1, py - 1, l.pw + 2, ph + 2, 13, pal::BORDER);
    c.rrect(px, py, l.pw, ph, 12, pal::PANEL);
    header(c, f, px, py, l.pw);

    // entries
    let lx = px + 10;
    let rx = lx + l.lw - 20; // right edge of the values
    let mut y = py + l.top;
    for (i, &it) in m.items.iter().enumerate() {
        if m.game.is_some() && i == GAME_ITEMS.len() {
            c.fill(lx + 6, y + l.gap / 2 - 1, l.lw - 12, 1, pal::RULE);
            y += l.gap;
        }
        let font = if m.game.is_some() { &mut f.row } else { &mut f.item };
        let selected = i == m.sel;
        if selected {
            c.rrect(lx, y, l.lw, l.row - 2, 7, pal::SEL);
        }
        let ty = y + l.toff;
        let confirming = selected && m.confirm == Some(it);
        let label = if confirming { format!("{}?", it.label()) } else { it.label().to_string() };
        c.text(font, lx + 14, ty, if confirming { pal::WARN } else { pal::TEXT }, &label);
        let chooser = |c: &mut Canvas, f: &mut Font, v: &str| {
            let v = format!("<  {v}  >");
            c.text_right(f, rx, ty, if selected { pal::TEXT } else { pal::DIM }, &v);
        };
        match it {
            _ if confirming => c.text_right(font, rx, ty, pal::WARN, "Press A again"),
            Item::Volume => slider(c, font, lx + l.slider_x, ty, rx, Some(m.values.volume)),
            Item::Brightness => slider(c, font, lx + l.slider_x, ty, rx, Some(m.values.brightness)),
            Item::Profile => chooser(c, font, PROFILE_NAMES[m.values.profile as usize]),
            Item::SaveState => chooser(c, font, &slot_name(m.game.as_ref().map_or(0, |g| g.save))),
            Item::LoadState => chooser(c, font, &slot_name(m.game.as_ref().map_or(0, |g| g.load))),
            _ => {}
        }
        if selected {
            c.fill(lx, y + 6, 3, l.row - 14, pal::ACCENT);
        }
        y += l.row;
    }

    if let Some(g) = &m.game {
        let sx = lx + l.lw + 16;
        c.fill(sx - 9, py + l.top + 4, 1, rows * l.row + l.gap - 8, pal::RULE);
        side(c, f, g, m.item(), sx, py + l.top + 4);
    }

    // footer: status or message, buttons
    c.fill(px + 16, py + ph - 52, l.pw - 32, 1, pal::RULE);
    let (text, col) = match &m.note {
        Some((t, col)) => (t.clone(), *col),
        None => (status::line(), pal::DIM),
    };
    c.text_centre(&mut f.small, px + l.pw / 2, py + ph - 45, col, &text);
    c.text_centre(
        &mut f.small,
        px + l.pw / 2,
        py + ph - 25,
        pal::DIM,
        "A: select    B / FN: close    Left / Right: change",
    );
}
