// SPDX-License-Identifier: GPL-3.0-or-later
//! Home's screens, with the pocket kit (docs/mockups/pocket 01-02):
//!
//!   main  the home row: Recently played and the systems in a carousel;
//!         the panel above shows the system and the last game played on it
//!   list  the folders and games of a system (or the recent games); the
//!         panel shows the selected game, with the picture of where it was
//!         left when it has an automatic save state
//!
//! Buttons: the kit's (d-pad, A, B, L1/R1), plus
//!   X        (main) play the most recent game again
//!   L2 / R2  (lists) previous / next initial letter

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use ui::draw::Canvas;
use ui::image::load_png;
use ui::pocket::art::Icon;
use ui::pocket::look;
use ui::pocket::page::{Art, Card, Control, Cursor, Info, Item, Key, Layout, Outcome, Page, Place, Response, Screen, Ui};
use ui::pocket::parts::Side;
use ui::pocket::registry::{slot, Event, Registry, Reply, Request, SlotScreen};
use ui::theme::{GOLD, SUNSET};

use crate::library;
use crate::lists::{Action, Entry, Library, List, ListKey, Mark};
use crate::persist::Launch;

/// What Home's screens ask of the program
#[derive(Debug, PartialEq)]
pub enum HomeAction {
    Launch(Launch),
    /// a plugin's request
    Request(Request),
}

impl From<Request> for HomeAction {
    fn from(r: Request) -> HomeAction {
        HomeAction::Request(r)
    }
}

/// A plugin's answer as a screen's
fn reply(reg: &Rc<RefCell<Registry>>, id: &str, r: Reply) -> Response<HomeAction> {
    match r {
        Reply::None | Reply::Close => Response::Redraw,
        Reply::Refresh => Response::Redraw,
        Reply::Toast(m) => Response::Toast(m, GOLD),
        Reply::Error(m) => Response::Toast(m, SUNSET),
        Reply::Open(spec) => {
            let owner = id.split_once(':').map_or("", |(p, _)| p);
            let s = SlotScreen::new(reg.clone(), &format!("{owner}/{}", spec.id), &spec.title, spec.layout);
            Response::Push(Box::new(s))
        }
        Reply::Request(r) => Response::App(HomeAction::Request(r)),
        r @ Reply::Input(_) => ui::pocket::registry::respond(reg, slot::HOME, id, r),
    }
}

/// Save state pictures, read once
#[derive(Default)]
pub struct Thumbs {
    cache: HashMap<PathBuf, Option<Rc<Canvas>>>,
}

impl Thumbs {
    /// The picture RetroArch saved with the automatic state of `rom`
    /// (`<rom without extension>.state.auto.png`), if there is one
    pub fn resume(&mut self, rom: &Path) -> Option<Rc<Canvas>> {
        let mut p = rom.with_extension("state.auto").into_os_string();
        p.push(".png");
        let p = PathBuf::from(p);
        self.cache.entry(p.clone()).or_insert_with(|| load_png(&p.to_string_lossy()).ok().map(Rc::new)).clone()
    }
}

pub struct Shared {
    pub lib: Library,
    pub thumbs: RefCell<Thumbs>,
    /// the plugins (the "home" slot: after the systems on the home row)
    pub reg: Rc<RefCell<Registry>>,
}

/// (icon, accent) of a list
fn look_of(lib: &Library, key: &ListKey) -> (&'static str, u32) {
    match key {
        ListKey::Main | ListKey::Recents => look::RECENT,
        ListKey::System(i) | ListKey::Dir { sys: i, .. } => lib.systems.get(*i).map_or(look::OTHER, |s| look::system(&s.folder)),
    }
}

/// The card of the last game played (on system `sys`, or anywhere)
fn last_card(sh: &Shared, sys: Option<usize>) -> Option<Card> {
    let r = sh.lib.last_played(sys)?;
    Some(Card {
        kicker: "LAST PLAYED".into(),
        title: library::game_label(&r.rom),
        right: sh.lib.system_of(&r.rom).map_or_else(String::new, |s| s.short_name().to_string()),
        image: sh.thumbs.borrow_mut().resume(&r.rom),
    })
}

// --- the home row ----------------------------------------------------------------

pub struct Main {
    sh: Rc<Shared>,
    list: List,
    page: Page,
}

impl Main {
    pub fn new(sh: Rc<Shared>) -> Main {
        let list = sh.lib.list(&ListKey::Main);
        let items = list
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let (icon, accent) = match &e.action {
                    Action::Open(k) => look_of(&sh.lib, k),
                    Action::Launch(_) => look::OTHER,
                };
                let n: usize = e.detail.parse().unwrap_or(0);
                let sub = if n == 1 { "1 GAME".to_string() } else { format!("{n} GAMES") };
                Item::new(&i.to_string(), &e.label, Control::Open(None)).icon(icon).accent(accent).sub(&sub)
            })
            .chain(Self::plugin_items(&sh))
            .collect();
        let mut page = Page::new(&list.title, Layout::Carousel { action: "OPEN".into() }, items);
        if !sh.lib.recents.is_empty() {
            page = page.hint("X", "Resume", Side::Left);
        }
        page = page.hint("FN", "Menu", Side::Centre).hint("A", "Open", Side::Right);
        Main { sh, list, page }
    }

    /// The plugins' entries (ids "<plugin>:<id>")
    fn plugin_items(sh: &Shared) -> Vec<Item> {
        let mut items = sh.reg.borrow_mut().items(slot::HOME);
        for it in &mut items {
            if it.accent.is_none() {
                it.accent = Some(look::TOOLS.1);
            }
        }
        items
    }

    /// Ask the plugins again (a Refresh)
    fn refresh_plugins(&mut self) {
        let n = self.list.entries.len();
        self.page.items.truncate(n);
        let more = Self::plugin_items(&self.sh);
        self.page.items.extend(more);
    }
}

impl Screen<HomeAction> for Main {
    fn page(&self) -> &Page {
        &self.page
    }
    fn page_mut(&mut self) -> &mut Page {
        &mut self.page
    }

    fn info(&mut self, sel: usize) -> Info {
        if let Some(it) = self.page.items.get(sel).filter(|i| i.id.contains(':')) {
            // a plugin's entry
            let fallback = Info {
                kicker: "PLUGIN".into(),
                title: it.label.clone(),
                body: it.help.clone().unwrap_or_default(),
                art: it.icon.clone().map_or(Art::None, Art::Icon),
                ..Info::default()
            };
            let id = it.id.clone();
            let mut i = self.sh.reg.borrow_mut().info(slot::HOME, &id).unwrap_or(fallback);
            i.accent = i.accent.or(self.page.items[sel].accent);
            return i;
        }
        let Some(e) = self.list.entries.get(sel) else {
            // nothing on the card
            return Info {
                kicker: "WELCOME".into(),
                title: "aArkOS".into(),
                body: self.list.note.join(" "),
                art: Art::Icon(Icon::named("cart")),
                ..Info::default()
            };
        };
        let sh = &self.sh;
        let (kicker, sys) = match &e.action {
            Action::Open(ListKey::System(i)) => {
                let s = &sh.lib.systems[*i];
                (s.name.split_once(" - ").map_or("", |(m, _)| m).to_uppercase(), Some(*i))
            }
            _ => ("YOUR GAMES".to_string(), None),
        };
        let n: usize = e.detail.parse().unwrap_or(0);
        let saves = match &e.action {
            Action::Open(ListKey::Recents) => sh.lib.recents.iter().filter(|r| library::has_resume(&r.rom)).count(),
            _ => 0,
        };
        let mut line = if n == 1 { "1 game".to_string() } else { format!("{n} games") };
        if saves > 0 {
            line += &format!("   {saves} to continue");
        }
        Info {
            kicker,
            title: e.label.clone(),
            line,
            art: self.page.items[sel].icon.clone().map_or(Art::None, Art::Icon),
            card: last_card(sh, sys),
            ..Info::default()
        }
    }

    fn event(&mut self, o: Outcome, _: &Cursor) -> Response<HomeAction> {
        match o {
            Outcome::Activate(id) if id.contains(':') => {
                let r = self.sh.reg.borrow_mut().event(slot::HOME, &id, &Event::Activate);
                if r == Reply::Refresh {
                    self.refresh_plugins();
                }
                reply(&self.sh.reg, &id, r)
            }
            Outcome::Activate(id) => {
                let Some(e) = id.parse::<usize>().ok().and_then(|i| self.list.entries.get(i)) else {
                    return Response::None;
                };
                match &e.action {
                    Action::Open(k) => Response::Push(Box::new(ListScreen::new(self.sh.clone(), k))),
                    Action::Launch(l) => Response::App(HomeAction::Launch(l.clone())),
                }
            }
            Outcome::Key(Key::X, _) => match self.sh.lib.recents.first() {
                Some(r) => Response::App(HomeAction::Launch(Launch::Game { core: r.core.clone(), rom: r.rom.clone() })),
                None => Response::None,
            },
            _ => Response::None,
        }
    }

    fn state_id(&self) -> Option<String> {
        Some(self.sh.lib.key_id(&ListKey::Main))
    }
}

// --- a list of games ---------------------------------------------------------------

pub struct ListScreen {
    sh: Rc<Shared>,
    list: List,
    page: Page,
    accent: u32,
    icon: &'static str,
}

impl ListScreen {
    pub fn new(sh: Rc<Shared>, key: &ListKey) -> ListScreen {
        let list = sh.lib.list(key);
        let (icon, accent) = look_of(&sh.lib, key);
        let items = list
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let control = match (e.mark, e.detail.is_empty()) {
                    (Mark::Folder, _) => Control::Open(None),
                    (_, false) => Control::Detail(e.detail.clone()),
                    (Mark::Resume, true) => Control::Mark,
                    (Mark::None, true) => Control::Action,
                };
                let mut it = Item::new(&i.to_string(), &e.label, control).accent(accent);
                if e.mark == Mark::Folder {
                    it = it.icon("load");
                }
                it
            })
            .collect();
        let play = if list.entries.iter().any(|e| e.rom().is_some()) { "Play" } else { "Open" };
        let page = Page::new(&list.title, Layout::List { info_h: 98 }, items)
            .hint("B", "Back", Side::Left)
            .hint("L2 R2", "Letter", Side::Centre)
            .hint("A", play, Side::Right);
        ListScreen { sh, list, page, accent, icon }
    }

    fn entry(&self, id: &str) -> Option<&Entry> {
        id.parse::<usize>().ok().and_then(|i| self.list.entries.get(i))
    }

    /// The first entry of the letter before (L2) or after (R2) the
    /// selected one's
    fn jump(&self, sel: usize, back: bool) -> Option<usize> {
        let e = &self.list.entries;
        if e.is_empty() {
            return None;
        }
        let at = |i: usize| initial(&e[i].label);
        if back {
            let mut i = sel;
            if i > 0 && at(i - 1) != at(i) {
                i -= 1;
            }
            while i > 0 && at(i - 1) == at(i) {
                i -= 1;
            }
            Some(i)
        } else {
            let cur = at(sel);
            (sel + 1..e.len()).find(|&i| at(i) != cur)
        }
    }
}

/// The letter L2/R2 jump by: the first letter, digits and signs as '#'
fn initial(label: &str) -> char {
    match label.chars().next() {
        Some(c) if c.is_alphabetic() => c.to_uppercase().next().unwrap_or(c),
        _ => '#',
    }
}

/// "8.0 MB"
fn size(p: &Path) -> String {
    let Ok(m) = std::fs::metadata(p) else { return String::new() };
    let b = m.len() as f64;
    if b >= 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} GB", b / (1024.0 * 1024.0 * 1024.0))
    } else if b >= 1024.0 * 1024.0 {
        format!("{:.1} MB", b / (1024.0 * 1024.0))
    } else {
        format!("{} KB", (b / 1024.0).ceil())
    }
}

impl Screen<HomeAction> for ListScreen {
    fn page(&self) -> &Page {
        &self.page
    }
    fn page_mut(&mut self) -> &mut Page {
        &mut self.page
    }

    fn info(&mut self, sel: usize) -> Info {
        let sh = self.sh.clone();
        let Some(e) = self.list.entries.get(sel) else {
            return Info {
                kicker: self.list.title.to_uppercase(),
                title: self.list.note.first().cloned().unwrap_or_default(),
                body: self.list.note.iter().skip(1).cloned().collect::<Vec<_>>().join(" "),
                art: Art::Icon(Icon::named(self.icon)),
                accent: Some(self.accent),
                ..Info::default()
            };
        };
        let Some(rom) = e.rom() else {
            // a folder
            return Info {
                kicker: "FOLDER".into(),
                title: e.label.clone(),
                art: Art::Icon(Icon::named("load")),
                accent: Some(self.accent),
                ..Info::default()
            };
        };
        let sys = sh.lib.system_of(rom);
        let (icon, accent) = sys.map_or(look::OTHER, |s| look::system(&s.folder));
        let resume = e.mark == Mark::Resume || library::has_resume(rom);
        let thumb = if resume { sh.thumbs.borrow_mut().resume(rom) } else { None };
        let art = match thumb {
            Some(t) => Art::Image(t),
            None => Art::Icon(Icon::named(icon)),
        };
        let mut details = Vec::new();
        // the folder, when it is not the system's own
        let rel = rom.parent().and_then(|d| d.strip_prefix(&sh.lib.cfg.roms).ok());
        if let Some(rel) = rel.filter(|r| r.components().count() > 1) {
            details.push(format!("In  {}", rel.display()));
        }
        if sh.lib.recents.iter().any(|r| r.rom == rom) {
            details.push("Played recently".into());
        }
        let file = rom.file_name().map_or_else(String::new, |f| f.to_string_lossy().into_owned());
        Info {
            kicker: sys.map_or_else(String::new, |s| s.short_name().to_uppercase()),
            title: e.label.clone(),
            line: if resume { "Continues where you left off".into() } else { String::new() },
            details,
            foot: format!("{file}   {}", size(rom)),
            art,
            accent: Some(accent),
            ..Info::default()
        }
    }

    fn event(&mut self, o: Outcome, cur: &Cursor) -> Response<HomeAction> {
        match o {
            Outcome::Back => Response::Pop,
            Outcome::Activate(id) => match self.entry(&id).map(|e| e.action.clone()) {
                Some(Action::Open(k)) => Response::Push(Box::new(ListScreen::new(self.sh.clone(), &k))),
                Some(Action::Launch(l)) => Response::App(HomeAction::Launch(l)),
                None => Response::None,
            },
            Outcome::Key(k @ (Key::L2 | Key::R2), _) => match self.jump(cur.sel, k == Key::L2) {
                Some(i) if i != cur.sel => Response::Select(i),
                _ => Response::None,
            },
            _ => Response::None,
        }
    }

    fn state_id(&self) -> Option<String> {
        Some(self.sh.lib.key_id(&self.list.key))
    }
}

// --- where Home was ------------------------------------------------------------------

/// Open the lists again as far as they still exist, the same entries
/// selected (by label, else by position)
pub fn restore(ui: &mut Ui<HomeAction>, sh: &Rc<Shared>, saved: &[Place]) {
    let mut key = ListKey::Main;
    for (depth, pos) in saved.iter().enumerate() {
        if depth == 0 {
            if pos.id != "main" {
                break;
            }
        } else {
            let next = sh.lib.list(&key).entries.into_iter().find_map(|e| match e.action {
                Action::Open(k) if sh.lib.key_id(&k) == pos.id => Some(k),
                _ => None,
            });
            let Some(k) = next else { break };
            ui.push(Box::new(ListScreen::new(sh.clone(), &k)));
            key = k;
        }
        let i = ui.top().page().items.iter().position(|it| it.label == pos.label).unwrap_or(pos.sel);
        ui.select(i, true);
    }
}
