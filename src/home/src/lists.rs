// SPDX-License-Identifier: GPL-3.0-or-later
//! The lists Home shows and the navigation between them:
//!
//!   main     Recents (if any), the systems that have games, Tools,
//!            Advanced (RetroArch)
//!   recents  the recently played games, with their system
//!   system   the folders (first) and games of /roms/<folder>, and so on
//!            down the folders
//!   tools    the *.sh scripts of the Tools folder

use std::fs;
use std::path::PathBuf;

use ui::input;
use ui::log::log;

use crate::config::Config;
use crate::library::{self, System};
use crate::persist::{self, Launch, Position, Recent};

/// Rows of the list area of the screen (see view.rs)
pub const LIST_ROWS: usize = 11;

/// Which list
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListKey {
    Main,
    Recents,
    Tools,
    /// a system (index in systems.list), its top folder
    System(usize),
    /// a folder inside the folder of a system
    Dir { sys: usize, path: PathBuf },
}

/// What A does on an entry
#[derive(Clone, Debug)]
pub enum Action {
    Open(ListKey),
    Launch(Launch),
}

/// A sign at the right end of a row
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    None,
    /// opens another list
    Folder,
    /// a game with an automatic save state: it continues where it was left
    Resume,
}

pub struct Entry {
    pub label: String,
    /// secondary text, right-aligned (the system of a recent game)
    pub detail: String,
    pub mark: Mark,
    pub action: Action,
}

pub struct Page {
    pub key: ListKey,
    /// shown in the header after "aArkOS"
    pub title: String,
    pub entries: Vec<Entry>,
    /// a message above the entries (empty card)
    pub note: Vec<String>,
    pub sel: usize,
    /// first entry on screen
    pub top: usize,
}

impl Page {
    /// Entries that fit on screen
    pub fn rows(&self) -> usize {
        let note = if self.note.is_empty() { 0 } else { self.note.len() + 1 };
        LIST_ROWS.saturating_sub(note).max(1)
    }

    /// Keep the selected entry on screen
    fn scroll(&mut self) {
        let rows = self.rows();
        if self.sel < self.top {
            self.top = self.sel;
        } else if self.sel >= self.top + rows {
            self.top = self.sel + 1 - rows;
        }
        let max_top = self.entries.len().saturating_sub(rows);
        self.top = self.top.min(max_top);
    }

    fn select(&mut self, i: usize) {
        self.sel = i.min(self.entries.len().saturating_sub(1));
        self.scroll();
    }

    pub fn selected(&self) -> Option<&Entry> {
        self.entries.get(self.sel)
    }
}

/// The letter L2/R2 jump by: the first letter, digits and signs as '#'
fn initial(label: &str) -> char {
    match label.chars().next() {
        Some(c) if c.is_alphabetic() => c.to_uppercase().next().unwrap_or(c),
        _ => '#',
    }
}

/// Everything the lists are made from, read once at start
pub struct Library {
    pub cfg: Config,
    pub systems: Vec<System>,
    pub recents: Vec<Recent>,
}

impl Library {
    pub fn load(cfg: Config) -> Library {
        let systems = match library::load_systems(&cfg.systems) {
            Ok(s) => s,
            Err(e) => {
                log("home", &format!("cannot read {}: {e}", cfg.systems.display()));
                Vec::new()
            }
        };
        let recents = persist::read_recents(&cfg.recents());
        Library { cfg, systems, recents }
    }

    /// The id of a list in home.state
    pub fn key_id(&self, key: &ListKey) -> String {
        match key {
            ListKey::Main => "main".into(),
            ListKey::Recents => "recents".into(),
            ListKey::Tools => "tools".into(),
            ListKey::System(i) => {
                format!("system:{}", self.systems.get(*i).map_or("", |s| s.folder.as_str()))
            }
            ListKey::Dir { path, .. } => format!("dir:{}", path.to_string_lossy()),
        }
    }

    /// The system a game belongs to: the first folder of its path under
    /// the games card
    fn system_of(&self, rom: &std::path::Path) -> Option<&System> {
        let rel = rom.strip_prefix(&self.cfg.roms).ok()?;
        let first = rel.components().next()?.as_os_str().to_str()?;
        self.systems.iter().find(|s| s.folder == first)
    }

    /// The Tools scripts, sorted
    fn tools(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = fs::read_dir(&self.cfg.tools)
            .map(|rd| {
                rd.flatten()
                    .map(|e| e.path())
                    .filter(|p| {
                        p.is_file()
                            && library::ext_lower(p).as_deref() == Some("sh")
                            && !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'))
                    })
                    .collect()
            })
            .unwrap_or_default();
        v.sort_by(|a, b| library::natural_cmp(&library::game_label(a), &library::game_label(b)));
        v
    }

    /// Build a list (reads the card)
    pub fn page(&self, key: &ListKey) -> Page {
        let mut note = Vec::new();
        let mut entries = Vec::new();
        let title;
        match key {
            ListKey::Main => {
                title = String::new();
                if !self.recents.is_empty() {
                    entries.push(Entry {
                        label: "Recents".into(),
                        detail: String::new(),
                        mark: Mark::Folder,
                        action: Action::Open(ListKey::Recents),
                    });
                }
                let mut games = false;
                for (i, s) in self.systems.iter().enumerate() {
                    if library::has_games(&self.cfg.roms.join(&s.folder), s) {
                        games = true;
                        entries.push(Entry {
                            label: s.short_name().to_string(),
                            detail: String::new(),
                            mark: Mark::Folder,
                            action: Action::Open(ListKey::System(i)),
                        });
                    }
                }
                if !games {
                    note = vec![
                        "No games found.".into(),
                        "Copy games to EASYROMS/<system>/, e.g.".into(),
                        "EASYROMS/gba/ or EASYROMS/snes/,".into(),
                        "then restart.".into(),
                    ];
                }
                if !self.tools().is_empty() {
                    entries.push(Entry {
                        label: "Tools".into(),
                        detail: String::new(),
                        mark: Mark::Folder,
                        action: Action::Open(ListKey::Tools),
                    });
                }
                entries.push(Entry {
                    label: "Advanced (RetroArch)".into(),
                    detail: String::new(),
                    mark: Mark::None,
                    action: Action::Launch(Launch::RetroArch),
                });
            }
            ListKey::Recents => {
                title = "Recents".into();
                for r in &self.recents {
                    let detail = self
                        .system_of(&r.rom)
                        .map_or_else(|| r.core.clone(), |s| s.short_name().to_string());
                    entries.push(Entry {
                        label: library::game_label(&r.rom),
                        detail,
                        mark: if library::has_resume(&r.rom) { Mark::Resume } else { Mark::None },
                        action: Action::Launch(Launch::Game { core: r.core.clone(), rom: r.rom.clone() }),
                    });
                }
            }
            ListKey::Tools => {
                title = "Tools".into();
                for t in self.tools() {
                    entries.push(Entry {
                        label: library::game_label(&t),
                        detail: String::new(),
                        mark: Mark::None,
                        action: Action::Launch(Launch::Tool(t)),
                    });
                }
            }
            ListKey::System(sys) | ListKey::Dir { sys, .. } => {
                let sys = *sys;
                let (dir, t) = match (key, self.systems.get(sys)) {
                    (ListKey::Dir { path, .. }, _) => (path.clone(), library::dir_label(path)),
                    (_, Some(s)) => (self.cfg.roms.join(&s.folder), s.short_name().to_string()),
                    (_, None) => (PathBuf::new(), String::new()),
                };
                title = t;
                if let Some(s) = self.systems.get(sys) {
                    let l = library::list_dir(&dir, s);
                    for d in l.dirs {
                        entries.push(Entry {
                            label: library::dir_label(&d),
                            detail: String::new(),
                            mark: Mark::Folder,
                            action: Action::Open(ListKey::Dir { sys, path: d }),
                        });
                    }
                    for g in l.games {
                        entries.push(Entry {
                            label: library::game_label(&g),
                            detail: String::new(),
                            mark: if library::has_resume(&g) { Mark::Resume } else { Mark::None },
                            action: Action::Launch(Launch::Game { core: s.core.clone(), rom: g }),
                        });
                    }
                }
            }
        }
        if entries.is_empty() {
            note = vec!["Nothing here.".into()];
        }
        Page { key: key.clone(), title, entries, note, sel: 0, top: 0 }
    }
}

/// The open lists, the main one at the bottom
pub struct Nav {
    pub stack: Vec<Page>,
}

impl Nav {
    pub fn new(lib: &Library) -> Nav {
        Nav { stack: vec![lib.page(&ListKey::Main)] }
    }

    /// The list on screen
    pub fn page(&self) -> &Page {
        // the main list is never popped
        &self.stack[self.stack.len() - 1]
    }

    fn page_mut(&mut self) -> &mut Page {
        let n = self.stack.len() - 1;
        &mut self.stack[n]
    }

    /// Where we are, for home.state
    pub fn positions(&self, lib: &Library) -> Vec<Position> {
        self.stack
            .iter()
            .map(|p| Position {
                key: lib.key_id(&p.key),
                sel: p.sel,
                label: p.selected().map_or_else(String::new, |e| e.label.clone()),
            })
            .collect()
    }

    /// Go back to a saved position, as far as the lists still exist
    pub fn restore(&mut self, lib: &Library, saved: &[Position]) {
        for (depth, pos) in saved.iter().enumerate() {
            if depth > 0 {
                let next = self.page().entries.iter().find_map(|e| match &e.action {
                    Action::Open(k) if lib.key_id(k) == pos.key => Some(k.clone()),
                    _ => None,
                });
                let Some(k) = next else { break };
                self.stack.push(lib.page(&k));
            } else if pos.key != "main" {
                break;
            }
            let p = self.page_mut();
            let i = p.entries.iter().position(|e| e.label == pos.label).unwrap_or(pos.sel);
            p.select(i);
            // the selected entry in the middle of the screen when possible
            let rows = p.rows();
            p.top = p.sel.saturating_sub(rows / 2);
            p.scroll();
        }
    }

    /// Act on a button; Some when something is to be launched
    pub fn press(&mut self, lib: &Library, code: u16) -> Option<Launch> {
        let p = self.page_mut();
        let n = p.entries.len();
        let rows = p.rows();
        match code {
            input::BTN_UP if n > 0 => p.select(if p.sel == 0 { n - 1 } else { p.sel - 1 }),
            input::BTN_DOWN if n > 0 => p.select(if p.sel + 1 >= n { 0 } else { p.sel + 1 }),
            input::BTN_LEFT | input::BTN_L1 => p.select(p.sel.saturating_sub(rows)),
            input::BTN_RIGHT | input::BTN_R1 => p.select(p.sel + rows),
            input::BTN_L2 if n > 0 => {
                // start of this letter, or of the previous one if already there
                let at = |i: usize| initial(&p.entries[i].label);
                let mut i = p.sel;
                if i > 0 && at(i - 1) != at(i) {
                    i -= 1;
                }
                while i > 0 && at(i - 1) == at(i) {
                    i -= 1;
                }
                p.select(i);
            }
            input::BTN_R2 if n > 0 => {
                let cur = initial(&p.entries[p.sel].label);
                if let Some(i) = (p.sel + 1..n).find(|&i| initial(&p.entries[i].label) != cur) {
                    p.select(i);
                }
            }
            input::BTN_A => match p.selected().map(|e| e.action.clone()) {
                Some(Action::Open(k)) => self.stack.push(lib.page(&k)),
                Some(Action::Launch(l)) => return Some(l),
                None => {}
            },
            input::BTN_B if self.stack.len() > 1 => {
                self.stack.pop();
            }
            _ => {}
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn touch(p: &Path) {
        if let Some(d) = p.parent() {
            fs::create_dir_all(d).unwrap();
        }
        fs::write(p, b"").unwrap();
    }

    /// A small card: browse, save the position, start again, launch
    #[test]
    fn browse_save_restore() {
        let t = std::env::temp_dir().join(format!("aarkos-home-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        let roms = t.join("roms");
        fs::create_dir_all(&t).unwrap();
        fs::write(t.join("systems.list"), "# c\ngba|Nintendo - Game Boy Advance|x|gba zip|mgba\nnes|Nintendo - NES|x|nes|nestopia\n").unwrap();
        touch(&roms.join("gba/B.gba"));
        touch(&roms.join("gba/a.GBA"));
        touch(&roms.join("gba/Sub/c.gba"));
        touch(&roms.join("gba/Empty/x.txt"));
        fs::create_dir_all(roms.join("nes")).unwrap();
        touch(&t.join("tools/Power off.sh"));
        let cfg = || Config {
            roms: roms.clone(),
            systems: t.join("systems.list"),
            tools: t.join("tools"),
            home_dir: t.join("home"),
            run: t.join("run"),
        };

        let lib = Library::load(cfg());
        let mut nav = Nav::new(&lib);
        let labels: Vec<&str> = nav.page().entries.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(labels, ["Game Boy Advance", "Tools", "Advanced (RetroArch)"]);
        assert!(nav.press(&lib, input::BTN_A).is_none());
        let labels: Vec<&str> = nav.page().entries.iter().map(|e| e.label.as_str()).collect();
        assert_eq!(labels, ["Sub", "a", "B"]);
        nav.press(&lib, input::BTN_DOWN);
        nav.press(&lib, input::BTN_DOWN);
        persist::save_positions(&cfg().state(), &nav.positions(&lib)).unwrap();

        let lib = Library::load(cfg());
        let mut nav = Nav::new(&lib);
        nav.restore(&lib, &persist::load_positions(&cfg().state()));
        assert_eq!(nav.stack.len(), 2);
        let l = nav.press(&lib, input::BTN_A).unwrap();
        assert_eq!(l, Launch::Game { core: "mgba".into(), rom: roms.join("gba/B.gba") });
        persist::write_launch(&cfg().run, &l).unwrap();
        let line = fs::read(t.join("run/launch")).unwrap();
        assert_eq!(line, format!("game\tmgba\t{}\n", roms.join("gba/B.gba").display()).into_bytes());
        let _ = fs::remove_dir_all(&t);
    }
}
