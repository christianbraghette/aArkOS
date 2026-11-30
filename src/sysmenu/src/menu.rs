// SPDX-License-Identifier: GPL-3.0-or-later
//! FN's menus (docs/mockups/pocket 05): the quick menu over Home, the game
//! menu over a game. What they know about the game, and their pages.
//!
//!   quick menu  a list: Brightness, Volume (levels), Settings, Power; the
//!               panel shows the clock and the battery
//!   game menu   tiles: Resume, Save, Load, Restart, Options, Quit game,
//!               Settings, Power; the panel shows the save slot (L1 / R1
//!               choose it on Save and Load), volume and brightness.
//!               Restart and Quit game want a second A.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::UNIX_EPOCH;

use ui::draw::Canvas;
use ui::image;
use ui::pocket::art::{Face, Icon};
use ui::pocket::look;
use ui::pocket::page::{Control, Cursor, Info, Item, Key, Layout, Outcome, Page, Response, Screen};
use ui::pocket::paint;
use ui::pocket::parts::{self, Hint, Side};
use ui::pocket::registry::{slot, Registry, SlotScreen};
use ui::theme::*;

use crate::retroarch::{self, Game, AUTO, SLOTS};
use crate::session::{Act, SharedStore};
use crate::After;

/// A save state slot of the game
pub struct Slot {
    /// the state file, if the ROM is known
    path: Option<PathBuf>,
    /// modification time of the state file (seconds since 1970), None when
    /// there is no state
    pub saved: Option<i64>,
    /// decoded the first time the slot is shown (None: not yet)
    thumb: Option<Option<Rc<Canvas>>>,
}

impl Slot {
    /// A slot with its thumbnail already there (previews)
    pub fn new(saved: Option<i64>, thumb: Option<Canvas>) -> Slot {
        Slot { path: None, saved, thumb: Some(thumb.map(Rc::new)) }
    }
}

/// What the menu shows about the running game
pub struct GameView {
    pub name: String,
    /// "Game Boy Advance" (systems.list), else the core
    pub system: String,
    /// the ROM folder ("gba"): the look of the system
    pub folder: Option<String>,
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

/// The ROM folder of a game: the one after "roms"
fn folder_of(rom: &Path) -> Option<String> {
    let mut comps = rom.components().map(|c| c.as_os_str().to_string_lossy().into_owned());
    comps.by_ref().find(|c| c == "roms").and_then(|_| comps.next())
}

/// "Game Boy Advance" for /roms/gba/...: the system of the ROM's folder
/// in systems.list, without the maker
fn system_name(rom: &Path) -> Option<String> {
    let folder = folder_of(rom)?;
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
            system: game.rom.as_deref().and_then(system_name).or_else(|| game.core.clone()).unwrap_or_default(),
            folder: game.rom.as_deref().and_then(folder_of),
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
    fn thumb(&mut self, n: i32) -> Option<Rc<Canvas>> {
        let s = &mut self.slots[(n.clamp(AUTO, SLOTS - 1) + 1) as usize];
        if s.thumb.is_none() {
            let t = s
                .path
                .as_ref()
                .filter(|_| s.saved.is_some())
                .and_then(|p| image::load_png(&retroarch::thumb_path(p).to_string_lossy()).ok())
                .map(Rc::new);
            s.thumb = Some(t);
        }
        s.thumb.clone().flatten()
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

/// The Settings screen of the registry's slot
pub fn settings_screen(reg: &Rc<RefCell<Registry>>) -> Box<dyn Screen<Act>> {
    let mut s = SlotScreen::new(reg.clone(), slot::SETTINGS, "Settings", Layout::Grid { cols: 3 });
    <SlotScreen as Screen<Act>>::page_mut(&mut s).hints[0].label = "Close".into();
    Box::new(s)
}

/// The volume and brightness levels in a panel at x,y
fn levels(c: &mut Canvas, x: i32, y: i32, store: &SharedStore, n: i32) {
    let v = store.borrow().values.clone();
    parts::text(c, x, y, "VOLUME", LAVENDER, Face::Small, None);
    parts::segments(c, x, y + 9, v.volume, n, false);
    parts::text(c, x, y + 24, "BRIGHTNESS", LAVENDER, Face::Small, None);
    parts::segments(c, x, y + 33, v.brightness, n, false);
}

// --- the quick menu ---------------------------------------------------------------

pub struct QuickMenu {
    page: Page,
    store: SharedStore,
    reg: Rc<RefCell<Registry>>,
}

impl QuickMenu {
    pub fn new(store: SharedStore, reg: Rc<RefCell<Registry>>) -> QuickMenu {
        let v = store.borrow().values.clone();
        let items = vec![
            Item::new("brightness", "Brightness", Control::Level { value: v.brightness, step: crate::STEP }).icon("display"),
            Item::new("volume", "Volume", Control::Level { value: v.volume, step: crate::STEP }).icon("sound"),
            Item::new("settings", "Settings", Control::Open(None)).icon("settings"),
            Item::new("power", "Power", Control::Open(None)).icon("power"),
        ];
        let page = Page::new("Menu", Layout::List { info_h: 98 }, items)
            .hint("B", "Close", Side::Left)
            .hint("A", "Open", Side::Right);
        QuickMenu { page, store, reg }
    }

    /// The levels as kept (the volume keys may have changed them)
    fn sync(&mut self) {
        let v = self.store.borrow().values.clone();
        for it in &mut self.page.items {
            match (it.id.as_str(), &mut it.control) {
                ("brightness", Control::Level { value, .. }) => *value = v.brightness,
                ("volume", Control::Level { value, .. }) => *value = v.volume,
                _ => {}
            }
        }
    }
}

impl Screen<Act> for QuickMenu {
    fn page(&self) -> &Page {
        &self.page
    }
    fn page_mut(&mut self) -> &mut Page {
        &mut self.page
    }

    /// the clock, the battery, the levels
    fn draw_info(&mut self, c: &mut Canvas, _sel: usize, _r: (i32, i32, i32, i32)) -> bool {
        self.sync();
        let st = ui::pocket::status_now();
        parts::tile(c, 18, 26, 34, 34, Some(&Icon::named("recent")), Default::default(), false, Some(31));
        parts::text(c, 62, 27, "AARKOS", LAVENDER, Face::Small, None);
        parts::text(c, 62, 36, &st.clock, PEACH, Face::Bold, Some(SHADOW));
        let bat = match st.battery {
            Some((p, true)) => format!("Battery {p}%, charging"),
            Some((p, false)) => format!("Battery {p}%"),
            None => "No battery".into(),
        };
        parts::label(c, 62, 49, &bat, GOLD);
        parts::label(c, 18, 70, "Volume keys: volume. FN + volume: brightness.", SNOW);
        levels(c, 214, 26, &self.store, 14);
        true
    }

    fn event(&mut self, o: Outcome, _: &Cursor) -> Response<Act> {
        match o {
            Outcome::Back => Response::Pop,
            Outcome::Changed(id, Control::Level { value, .. }) => {
                let mut st = self.store.borrow_mut();
                match id.as_str() {
                    "brightness" => st.update(|s| s.brightness = value.clamp(ui::settings::BRIGHTNESS_MIN, 100)),
                    _ => st.update(|s| s.volume = value),
                }
                drop(st);
                self.sync();
                Response::Redraw
            }
            Outcome::Activate(id) if id == "settings" => Response::Push(settings_screen(&self.reg)),
            Outcome::Activate(id) if id == "power" => Response::Push(Box::new(crate::power::PowerDialog::new())),
            Outcome::Key(Key::Start, _) => Response::Pop,
            Outcome::Moved => Response::Redraw,
            _ => Response::None,
        }
    }
}

// --- the game menu ------------------------------------------------------------------

const GAME_ITEMS: [(&str, &str, &str); 8] = [
    ("resume", "Resume", "resume"),
    ("save", "Save", "save"),
    ("load", "Load", "load"),
    ("restart", "Restart", "restart"),
    ("options", "Options", "emulation"),
    ("quit", "Quit game", "quit"),
    ("settings", "Settings", "settings"),
    ("power", "Power", "power"),
];

pub struct GameMenu {
    page: Page,
    g: GameView,
    store: SharedStore,
    reg: Rc<RefCell<Registry>>,
    /// Restart / Quit game wait for a second A
    armed: Option<String>,
    accent: u32,
}

impl GameMenu {
    pub fn new(g: GameView, store: SharedStore, reg: Rc<RefCell<Registry>>) -> GameMenu {
        let accent = g.folder.as_deref().map_or(look::OTHER.1, |f| look::system(f).1);
        let items = GAME_ITEMS
            .iter()
            .map(|(id, label, icon)| Item::new(id, label, Control::Action).icon(icon).accent(accent))
            .collect();
        let page = Page::new(&g.name, Layout::Grid { cols: 4 }, items);
        let mut m = GameMenu { page, g, store, reg, armed: None, accent };
        m.hints(0);
        m
    }

    fn sel_id(&self, sel: usize) -> &'static str {
        GAME_ITEMS.get(sel).map_or("", |i| i.0)
    }

    /// The hints for the selected tile
    fn hints(&mut self, sel: usize) {
        let mut h = vec![Hint::new("B", "Back to game", Side::Left)];
        let slot = |n| slot_name(n);
        match self.sel_id(sel) {
            "save" => {
                h.push(Hint::new("L1 R1", "Slot", Side::Centre));
                h.push(Hint::new("A", &format!("Save in {}", slot(self.g.save).to_lowercase()), Side::Right));
            }
            "load" => {
                h.push(Hint::new("L1 R1", "Slot", Side::Centre));
                h.push(Hint::new("A", "Load", Side::Right));
            }
            _ => h.push(Hint::new("A", "Select", Side::Right)),
        }
        self.page.hints = h;
    }

    /// The slot shown in the panel: Save's, Load's, else the newest
    fn shown_slot(&self, sel: usize) -> (i32, i32, bool) {
        match self.sel_id(sel) {
            "save" => (self.g.save, 0, true),
            "load" => (self.g.load, self.g.load_min(), true),
            _ => {
                let newest = (AUTO..SLOTS).filter_map(|n| Some((self.g.slot(n).saved?, n))).max().map(|(_, n)| n);
                (newest.unwrap_or(self.g.save), 0, false)
            }
        }
    }
}

impl Screen<Act> for GameMenu {
    fn page(&self) -> &Page {
        &self.page
    }
    fn page_mut(&mut self) -> &mut Page {
        &mut self.page
    }

    fn info(&mut self, _sel: usize) -> Info {
        Info { accent: Some(self.accent), ..Info::default() }
    }

    /// the save slot: its picture, the slot choice, the levels
    fn draw_info(&mut self, c: &mut Canvas, sel: usize, _r: (i32, i32, i32, i32)) -> bool {
        let (n, first, choosing) = self.shown_slot(sel);
        let saved = self.g.slot(n).saved;
        match self.g.thumb(n) {
            Some(t) => paint::framed_image(c, 18, 28, 80, 60, &t),
            None => {
                let icon = self.g.folder.as_deref().map_or(look::OTHER.0, |f| look::system(f).0);
                parts::tile(c, 18, 28, 80, 60, Some(&Icon::named(icon)), Default::default(), false, Some(46));
            }
        }
        let x = 110;
        parts::text(c, x, 26, &self.g.system.to_uppercase(), LAVENDER, Face::Small, None);
        if choosing {
            parts::choice(c, x + 80, 35, &slot_name(n), false);
        } else {
            parts::text(c, x, 35, &slot_name(n), SNOW, Face::Bold, Some(SHADOW));
        }
        let line = match (self.g.known, saved) {
            (false, _) => "No save states".to_string(),
            (true, Some(t)) => format!("Saved {}", when(t, now_secs())),
            (true, None) => "Empty".to_string(),
        };
        parts::label(c, x, 50, &line, SNOW);
        let used = (AUTO..SLOTS).filter(|&k| self.g.slot(k).saved.is_some()).count();
        parts::label(c, x, 62, &format!("{used} of {} slots used", SLOTS - AUTO), GOLD);
        if choosing {
            parts::dots_row(c, x, 77, (SLOTS - first) as usize, (n - first) as usize);
        }
        levels(c, 214, 26, &self.store, 14);
        true
    }

    fn event(&mut self, o: Outcome, cur: &Cursor) -> Response<Act> {
        let armed = self.armed.take();
        let r = match o {
            Outcome::Back => Response::App(Act::Close(After::Nothing)),
            Outcome::Moved => Response::Redraw,
            Outcome::Key(k @ (Key::L1 | Key::R1), _) => {
                let d = if k == Key::R1 { 1 } else { -1 };
                match self.sel_id(cur.sel) {
                    "save" => self.g.save = (self.g.save + d).clamp(0, SLOTS - 1),
                    "load" => self.g.load = (self.g.load + d).clamp(self.g.load_min(), SLOTS - 1),
                    _ => return Response::None,
                }
                Response::Redraw
            }
            Outcome::Key(Key::Start, _) => Response::App(Act::Close(After::Nothing)),
            Outcome::Activate(id) => match id.as_str() {
                "resume" => Response::App(Act::Close(After::Nothing)),
                "save" => Response::App(Act::Close(After::SaveState(self.g.save))),
                "load" if self.g.known && self.g.slot(self.g.load).saved.is_none() => {
                    Response::Toast(format!("{} is empty", slot_name(self.g.load)), SUNSET)
                }
                "load" => Response::App(Act::Close(After::LoadState(self.g.load))),
                "options" => Response::App(Act::Close(After::MenuToggle)),
                "restart" | "quit" if armed.as_deref() == Some(id.as_str()) => {
                    Response::App(Act::Close(if id == "quit" { After::QuitGame } else { After::Reset }))
                }
                "restart" | "quit" => {
                    let what = if id == "quit" { "quit" } else { "restart" };
                    self.armed = Some(id);
                    Response::Toast(format!("Press A again to {what}"), GOLD)
                }
                "settings" => Response::Push(settings_screen(&self.reg)),
                "power" => Response::Push(Box::new(crate::power::PowerDialog::new())),
                _ => Response::None,
            },
            _ => Response::None,
        };
        self.hints(cur.sel);
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn folders() {
        assert_eq!(folder_of(Path::new("/roms/gba/x/y.gba")).as_deref(), Some("gba"));
        assert_eq!(folder_of(Path::new("/tmp/y.gba")), None);
    }
}
