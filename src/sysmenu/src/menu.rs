// SPDX-License-Identifier: GPL-3.0-or-later
//! FN's menus (docs/mockups 03 and 04): the quick menu over Home, the game
//! menu over a game. What they know about the game, how they are drawn, and
//! their loop.

use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use ui::draw::Canvas;
use ui::image;
use ui::input::{self, BTN_A};
use ui::settings::Settings;
use ui::style::Style;
use ui::theme::*;
use ui::widgets::{self as w, Value};

use crate::overlay::Overlay;
use crate::retroarch::{self, Game, AUTO, SLOTS};
use crate::{After, Ev, Sys};

/// veils over Home and over a game, as in the mockups
pub const VEIL_QUICK: u32 = 210;
pub const VEIL_GAME: u32 = 200;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Item {
    Brightness,
    Volume,
    Continue,
    Save,
    Load,
    Options,
    Reset,
    QuitGame,
    Settings,
    Power,
}

const QUICK: [Item; 4] = [Item::Brightness, Item::Volume, Item::Settings, Item::Power];
const GAME: [Item; 10] = [
    Item::Brightness,
    Item::Volume,
    Item::Continue,
    Item::Save,
    Item::Load,
    Item::Options,
    Item::Reset,
    Item::QuitGame,
    Item::Settings,
    Item::Power,
];

impl Item {
    fn label(self) -> &'static str {
        match self {
            Item::Brightness => "Brightness",
            Item::Volume => "Volume",
            Item::Continue => "Continue",
            Item::Save => "Save",
            Item::Load => "Load",
            Item::Options => "Options",
            Item::Reset => "Reset",
            Item::Settings => "Settings",
            Item::Power => "Power",
            Item::QuitGame => "Quit game",
        }
    }
}

/// A save state slot of the game
pub struct Slot {
    /// the state file, if the ROM is known
    path: Option<PathBuf>,
    /// modification time of the state file (seconds since 1970), None when
    /// there is no state
    pub saved: Option<i64>,
    /// decoded the first time the slot is shown (None: not yet)
    thumb: Option<Option<Canvas>>,
}

impl Slot {
    /// A slot with its thumbnail already there (previews)
    pub fn new(saved: Option<i64>, thumb: Option<Canvas>) -> Slot {
        Slot { path: None, saved, thumb: Some(thumb) }
    }
}

/// What the menu shows about the running game
pub struct GameView {
    pub name: String,
    /// "Game Boy Advance" (systems.list), else the core
    pub system: String,
    /// the ROM path is known, so are the state files
    pub known: bool,
    /// AUTO, 0, 1, ... SLOTS-1 (index slot + 1)
    pub slots: Vec<Slot>,
    /// slot chosen on Save (0..SLOTS-1)
    pub save: i32,
    /// slot chosen on Load (AUTO or 0..SLOTS-1)
    pub load: i32,
}

fn mtime(p: &Path) -> Option<i64> {
    let t = std::fs::metadata(p).ok()?.modified().ok()?;
    Some(t.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64)
}

/// "Game Boy Advance" for /roms/gba/...: the system of the ROM's folder
/// in systems.list, without the maker
fn system_name(rom: &Path) -> Option<String> {
    let mut comps = rom.components().map(|c| c.as_os_str().to_string_lossy().into_owned());
    let folder = comps.by_ref().find(|c| c == "roms").and_then(|_| comps.next())?;
    let list = std::env::var("AARKOS_SYSTEMS").unwrap_or_else(|_| "/usr/share/r36s/systems.list".into());
    let text = std::fs::read_to_string(list).ok()?;
    text.lines().filter(|l| !l.starts_with('#')).find_map(|l| {
        let mut f = l.split('|').map(str::trim);
        (f.next()? == folder).then(|| {
            let name = f.next().unwrap_or("");
            name.split_once(" - ").map_or(name, |(_, s)| s).to_string()
        })
    })
}

impl GameView {
    /// Look at the game's state files (dates only: the thumbnails are
    /// decoded when shown); `cur` is RetroArch's current slot
    pub fn new(game: &Game, cur: i32) -> GameView {
        let slots: Vec<Slot> = (AUTO..SLOTS)
            .map(|n| {
                let path = game.state_path(n);
                let saved = path.as_deref().and_then(mtime);
                Slot { path, saved, thumb: None }
            })
            .collect();
        let save = cur.clamp(0, SLOTS - 1);
        // Load: the newest state, else the current slot
        let load = (AUTO..SLOTS)
            .filter_map(|n| Some((slots[(n + 1) as usize].saved?, n)))
            .max()
            .map_or(save, |(_, n)| n);
        GameView {
            name: game.name().unwrap_or_else(|| "Game".to_string()),
            system: game
                .rom
                .as_deref()
                .and_then(system_name)
                .or_else(|| game.core.clone())
                .unwrap_or_default(),
            known: game.rom.is_some(),
            slots,
            save,
            load,
        }
    }

    pub fn slot(&self, n: i32) -> &Slot {
        &self.slots[(n.clamp(AUTO, SLOTS - 1) + 1) as usize]
    }

    /// The thumbnail of slot `n`, decoded the first time
    fn thumb(&mut self, n: i32) -> Option<&Canvas> {
        let s = &mut self.slots[(n.clamp(AUTO, SLOTS - 1) + 1) as usize];
        if s.thumb.is_none() {
            let t = s
                .path
                .as_ref()
                .filter(|_| s.saved.is_some())
                .and_then(|p| image::load_png(&retroarch::thumb_path(p).to_string_lossy()).ok());
            s.thumb = Some(t);
        }
        s.thumb.as_ref().and_then(|t| t.as_ref())
    }

    /// Lowest slot offered on Load: "Resume" only when there is an auto
    /// state to load
    pub fn load_min(&self) -> i32 {
        if self.slot(AUTO).saved.is_some() {
            AUTO
        } else {
            0
        }
    }
}

/// Slots are 0-based in RetroArch, 1-based on screen
pub fn slot_name(n: i32) -> String {
    if n == AUTO {
        "Resume".to_string()
    } else {
        format!("Slot {}", n + 1)
    }
}

fn local(secs: i64) -> libc::tm {
    let t = secs as _;
    // SAFETY: localtime_r() with valid pointers to locals.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        tm
    }
}

/// "today 21:40", "yesterday 21:40" or "25 Nov 21:40", local time
fn when(secs: i64, now: i64) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (tm, today) = (local(secs), local(now));
    let yesterday = local(now - 86_400);
    let same = |a: &libc::tm, b: &libc::tm| a.tm_year == b.tm_year && a.tm_yday == b.tm_yday;
    let day = if same(&tm, &today) {
        "today".to_string()
    } else if same(&tm, &yesterday) {
        "yesterday".to_string()
    } else {
        format!("{} {}", tm.tm_mday, MONTHS.get(tm.tm_mon as usize).copied().unwrap_or("?"))
    };
    format!("{day} {:02}:{:02}", tm.tm_hour, tm.tm_min)
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

pub struct Menu {
    pub items: &'static [Item],
    pub sel: usize,
    /// Reset / Quit game wait for a second A on the selected entry (any
    /// other key clears it, moving too)
    pub confirm: bool,
    /// message in the footer (game menu), with its colour
    pub note: Option<(String, u32)>,
    pub game: Option<GameView>,
}

impl Menu {
    /// The quick menu opens on Brightness, the game menu on Continue
    pub fn new(game: Option<GameView>) -> Menu {
        let (items, sel): (&'static [Item], usize) = if game.is_some() { (&GAME, 2) } else { (&QUICK, 0) };
        Menu { items, sel, confirm: false, note: None, game }
    }

    pub fn item(&self) -> Item {
        self.items[self.sel]
    }
}

/// Draw the menu over `bg` (the veiled screen)
pub fn draw(c: &mut Canvas, s: &mut Style, bg: &Canvas, m: &mut Menu, v: &Settings) {
    c.copy_from(bg);
    if m.game.is_some() {
        draw_game(c, s, m, v);
    } else {
        draw_quick(c, s, m, v);
    }
}

fn draw_quick(c: &mut Canvas, s: &mut Style, m: &Menu, v: &Settings) {
    let (pw, ph) = (380, 276);
    let (px, py) = ((c.w - pw) / 2, (c.h - ph) / 2);
    w::panel(c, px, py, pw, ph, 16);
    let cx = c.w / 2;
    w::title(c, s, cx, py + 16, "Menu");
    let (rx, rw) = (px + 12, pw - 24);
    let sel = m.item();
    let mut y = py + 54;
    w::row(c, s, rx, y, rw, w::PILL, "Brightness", Value::Slider(v.brightness), sel == Item::Brightness);
    y += 38;
    w::row(c, s, rx, y, rw, w::PILL, "Volume", Value::Slider(v.volume), sel == Item::Volume);
    y += 42;
    w::separator(c, px + 24, y - 4, pw - 48);
    w::row(c, s, rx, y + 2, rw, w::PILL, "Settings", Value::Arrow, sel == Item::Settings);
    y += 38;
    w::row(c, s, rx, y + 2, rw, w::PILL, "Power", Value::Arrow, sel == Item::Power);
    w::hints_c(c, s, cx, py + ph - 36, &[("<>", "change"), ("A", "open"), ("B", "close")]);
}

/// The slot preview box on the right of the game menu
const BOX: (i32, i32, i32, i32) = (300, 62, 320, 240);

fn draw_game(c: &mut Canvas, s: &mut Style, m: &mut Menu, v: &Settings) {
    let sel = m.item();
    let confirm = m.confirm;
    let note = m.note.clone();
    let g = m.game.as_mut().expect("game menu");
    let cw = c.w;

    // header: the game on the left, its system on the right
    let sys_w = s.small.width(&g.system);
    let name = w::fit(&mut *s.title, &g.name, cw - 40 - sys_w - 24);
    let tw = s.title.width(&name);
    w::title(c, s, 20 + tw / 2, 16, &name);
    w::text_r(c, &mut *s.small, cw - 20, 20, LAVENDER, &g.system);
    c.fill(16, w::HEADER_RULE, cw - 32, 2, PURPLE);

    let (lx, lw) = (12, 272);
    let mut y = 60;
    w::row(c, s, lx, y, lw, w::PILL, "Brightness", Value::Slider(v.brightness), sel == Item::Brightness);
    y += 36;
    w::row(c, s, lx, y, lw, w::PILL, "Volume", Value::Slider(v.volume), sel == Item::Volume);
    y += 42;
    w::separator(c, lx + 12, y - 5, lw - 24);
    for it in [Item::Continue, Item::Save, Item::Load, Item::Options, Item::Reset, Item::QuitGame] {
        let asking = confirm && sel == it;
        let label = match it {
            Item::Reset if asking => "Reset?",
            Item::QuitGame if asking => "Quit game?",
            _ => it.label(),
        };
        w::row(c, s, lx, y, lw, w::PILL, label, Value::None, sel == it);
        y += 36;
    }
    y += 6;
    w::separator(c, lx + 12, y - 5, lw - 24);
    w::row(c, s, lx, y, lw, w::PILL, "Settings", Value::Arrow, sel == Item::Settings);
    y += 36;
    w::row(c, s, lx, y, lw, w::PILL, "Power", Value::Arrow, sel == Item::Power);

    // slot preview, only on Save / Load
    let slot = match sel {
        Item::Save => Some((g.save, 0)),
        Item::Load => Some((g.load, g.load_min())),
        _ => None,
    };
    if let Some((n, first)) = slot {
        let (px, py, pw, ph) = BOX;
        c.rrect(px - 3, py - 3, pw + 6, ph + 6, 6, PURPLE);
        c.fill(px, py, pw, ph, NIGHT);
        let known = g.known;
        let saved = g.slot(n).saved;
        let centre = |c: &mut Canvas, s: &mut Style, t: &str| {
            let y = py + (ph - s.lh_item) / 2;
            w::text_c(c, &mut *s.item, px + pw / 2, y, LAVENDER, t);
        };
        match (known, saved, g.thumb(n)) {
            (false, _, _) => centre(c, s, "No preview"),
            (_, _, Some(t)) => {
                // fitted, aspect kept
                let (tw, th) = if t.w * ph > t.h * pw {
                    (pw, t.h * pw / t.w.max(1))
                } else {
                    (t.w * ph / t.h.max(1), ph)
                };
                c.blit_scaled(t, px + (pw - tw) / 2, py + (ph - th) / 2, tw, th);
            }
            (_, Some(_), None) => centre(c, s, "No preview"),
            (_, None, None) => centre(c, s, "Empty"),
        }
        let dots = SLOTS - first;
        let dx = px + pw / 2 - (dots * 22) / 2;
        for i in 0..dots {
            let col = if first + i == n { PINK } else { LAVENDER };
            c.rrect(dx + i * 22, py + ph + 18, 12, 12, 6, col);
        }
        let caption = match (known, saved) {
            (false, _) => slot_name(n),
            (true, Some(t)) => format!("{}   ·   {}", slot_name(n), when(t, now_secs())),
            (true, None) => format!("{}   ·   empty", slot_name(n)),
        };
        w::text_c(c, &mut *s.small, px + pw / 2, py + ph + 38, SNOW, &caption);
    }

    let hints: &[(&str, &str)] = match sel {
        Item::Save => &[("<>", "slot"), ("A", "save"), ("B", "back")],
        Item::Load => &[("<>", "slot"), ("A", "load"), ("B", "back")],
        Item::Brightness | Item::Volume => &[("<>", "change"), ("B", "back")],
        _ => &[("A", "select"), ("B", "back")],
    };
    let (left, col) = match (&note, confirm) {
        (Some((t, col)), _) => (t.as_str(), *col),
        (None, true) if sel == Item::Reset => ("Press A again to reset", GOLD),
        (None, true) => ("Press A again to quit", GOLD),
        (None, false) => ("", LAVENDER),
    };
    w::footer(c, s, left, col, hints);
}

/// FN's menu over the borrowed screen, until it closes; what to do then
pub fn run(sys: &mut Sys, ov: &mut Overlay, game: Option<&Game>) -> After {
    let view = game.map(|g| GameView::new(g, sys.tracker.current(g.proc)));
    let mut m = Menu::new(view);
    ov.stage("view");
    let veil = if m.game.is_some() { VEIL_GAME } else { VEIL_QUICK };
    let mut canvas = Canvas::new(ov.w, ov.h);
    loop {
        if crate::quitting() || sys.gone {
            return After::Nothing;
        }
        draw(&mut canvas, &mut sys.style, ov.veiled(veil), &mut m, &sys.store.values);
        ov.show(&mut sys.disp, &canvas);
        let key = match sys.next(-1, false) {
            Ev::Gone => return After::Nothing,
            Ev::FnUp if !sys.inp.fn_used() => return After::Nothing,
            Ev::Power(held) => match crate::power::key(sys, ov, held) {
                Some(a) => return a,
                None => continue,
            },
            Ev::Press(k) => k,
            _ => continue,
        };
        let it = m.item();
        if key != BTN_A {
            m.confirm = false;
        }
        m.note = None;
        let d = if key == input::BTN_RIGHT { 1 } else { -1 };
        match key {
            input::BTN_B | input::BTN_START => return After::Nothing,
            input::BTN_UP => m.sel = (m.sel + m.items.len() - 1) % m.items.len(),
            input::BTN_DOWN => m.sel = (m.sel + 1) % m.items.len(),
            input::KEY_VOLUMEUP | input::KEY_VOLUMEDOWN => sys.volume_key(key),
            input::BTN_LEFT | input::BTN_RIGHT => match it {
                Item::Brightness => {
                    sys.store.step_brightness(d * crate::STEP);
                }
                Item::Volume => {
                    sys.store.step_volume(d * crate::STEP);
                }
                Item::Save => {
                    if let Some(g) = m.game.as_mut() {
                        g.save = (g.save + d).clamp(0, SLOTS - 1);
                    }
                }
                Item::Load => {
                    if let Some(g) = m.game.as_mut() {
                        g.load = (g.load + d).clamp(g.load_min(), SLOTS - 1);
                    }
                }
                _ => {}
            },
            BTN_A => match it {
                Item::Brightness | Item::Volume => {}
                Item::Continue => return After::Nothing,
                Item::Save => {
                    if let Some(g) = &m.game {
                        return After::SaveState(g.save);
                    }
                }
                Item::Load => {
                    if let Some(g) = &m.game {
                        if g.known && g.slot(g.load).saved.is_none() {
                            m.note = Some((format!("{} is empty", slot_name(g.load)), SUNSET));
                        } else {
                            return After::LoadState(g.load);
                        }
                    }
                }
                Item::Options => return After::MenuToggle,
                Item::Reset => {
                    if m.confirm {
                        return After::Reset;
                    }
                    m.confirm = true;
                }
                Item::QuitGame => {
                    if m.confirm {
                        return After::QuitGame;
                    }
                    m.confirm = true;
                }
                Item::Settings => {
                    if let Some(a) = crate::settings(sys, ov, m.game.is_some()) {
                        return a;
                    }
                }
                Item::Power => {
                    if let Some(a) = crate::power::run(sys, ov) {
                        return a;
                    }
                }
            },
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menus_open_where_expected() {
        assert_eq!(Menu::new(None).item(), Item::Brightness);
        let g = GameView { name: "x".into(), system: String::new(), known: false, slots: Vec::new(), save: 0, load: 0 };
        assert_eq!(Menu::new(Some(g)).item(), Item::Continue);
    }

    #[test]
    fn slot_names() {
        assert_eq!(slot_name(AUTO), "Resume");
        assert_eq!(slot_name(0), "Slot 1");
    }

    #[test]
    fn dates() {
        let now = now_secs();
        assert!(when(now, now).starts_with("today "));
        assert!(when(now - 86_400, now).starts_with("yesterday "));
    }
}
