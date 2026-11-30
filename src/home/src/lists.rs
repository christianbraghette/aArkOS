// SPDX-License-Identifier: GPL-3.0-or-later
//! What Home's lists hold, read from the games card:
//!
//!   main     Recently played (if any), then the systems that have games
//!            (with their number of games)
//!   recents  the recently played games, with their system
//!   system   the folders (first) and games of /roms/<folder>, and so on
//!            down the folders
//!
//! How they are shown and walked is in screens.rs (the pocket kit).
//! Settings, Power and RetroArch's own menu are reached from the FN menu,
//! so Home has no entries for them.

use std::path::{Path, PathBuf};

use ui::log::log;

use crate::config::Config;
use crate::library::{self, System};
use crate::persist::{self, Launch, Recent};

/// Which list
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ListKey {
    Main,
    Recents,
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

/// A sign on an entry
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
    /// secondary text (the system of a recent game, the number of games of
    /// a system)
    pub detail: String,
    pub mark: Mark,
    pub action: Action,
}

impl Entry {
    fn new(label: impl Into<String>, detail: impl Into<String>, mark: Mark, action: Action) -> Entry {
        Entry { label: label.into(), detail: detail.into(), mark, action }
    }

    /// The game it launches
    pub fn rom(&self) -> Option<&Path> {
        match &self.action {
            Action::Launch(Launch::Game { rom, .. }) => Some(rom),
            Action::Launch(Launch::Program(_)) | Action::Open(_) => None,
        }
    }
}

/// A list read from the card
pub struct List {
    pub key: ListKey,
    /// where we are (the top row's tab)
    pub title: String,
    pub entries: Vec<Entry>,
    /// a message instead of entries (empty card)
    pub note: Vec<String>,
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
            ListKey::System(i) => {
                format!("system:{}", self.systems.get(*i).map_or("", |s| s.folder.as_str()))
            }
            ListKey::Dir { path, .. } => format!("dir:{}", path.to_string_lossy()),
        }
    }

    /// The system a game belongs to: the first folder of its path under
    /// the games card
    pub fn system_of(&self, rom: &Path) -> Option<&System> {
        let rel = rom.strip_prefix(&self.cfg.roms).ok()?;
        let first = rel.components().next()?.as_os_str().to_str()?;
        self.systems.iter().find(|s| s.folder == first)
    }

    /// The most recent game of system `sys` (None: of any system)
    pub fn last_played(&self, sys: Option<usize>) -> Option<&Recent> {
        self.recents.iter().find(|r| match sys {
            None => true,
            Some(i) => self.system_of(&r.rom).is_some_and(|s| std::ptr::eq(s, &self.systems[i])),
        })
    }

    /// Build a list (reads the card)
    pub fn list(&self, key: &ListKey) -> List {
        let mut note = Vec::new();
        let mut entries = Vec::new();
        let title;
        match key {
            ListKey::Main => {
                title = "aArkOS".into();
                if !self.recents.is_empty() {
                    let n = self.recents.len().to_string();
                    entries.push(Entry::new("Recently played", n, Mark::Folder, Action::Open(ListKey::Recents)));
                }
                for (i, s) in self.systems.iter().enumerate() {
                    let n = library::count_games(&self.cfg.roms.join(&s.folder), s);
                    if n > 0 {
                        let open = Action::Open(ListKey::System(i));
                        entries.push(Entry::new(s.short_name(), n.to_string(), Mark::Folder, open));
                    }
                }
                if entries.is_empty() {
                    note = vec![
                        "No games found.".into(),
                        "Copy games to EASYROMS/<system>/, e.g. EASYROMS/gba/ or EASYROMS/snes/, then restart."
                            .into(),
                    ];
                }
            }
            ListKey::Recents => {
                title = "Recently played".into();
                for r in &self.recents {
                    let detail = self.system_of(&r.rom).map_or_else(|| r.core.clone(), |s| s.short_name().to_string());
                    let mark = if library::has_resume(&r.rom) { Mark::Resume } else { Mark::None };
                    let l = Launch::Game { core: r.core.clone(), rom: r.rom.clone() };
                    entries.push(Entry::new(library::game_label(&r.rom), detail, mark, Action::Launch(l)));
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
                        let label = library::dir_label(&d);
                        entries.push(Entry::new(label, "", Mark::Folder, Action::Open(ListKey::Dir { sys, path: d })));
                    }
                    for g in l.games {
                        let mark = if library::has_resume(&g) { Mark::Resume } else { Mark::None };
                        let label = library::game_label(&g);
                        let l = Launch::Game { core: s.core.clone(), rom: g };
                        entries.push(Entry::new(label, "", mark, Action::Launch(l)));
                    }
                }
            }
        }
        if entries.is_empty() && note.is_empty() {
            note = vec!["Nothing here.".into()];
        }
        List { key: key.clone(), title, entries, note }
    }
}
