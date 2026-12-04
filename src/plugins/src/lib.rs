// SPDX-License-Identifier: GPL-3.0-or-later
//! aArkOS plugins: WebAssembly modules that add items to the slots of the
//! pocket UI (docs/plan-pocket-ui.md, "Plugins"). A plugin never draws: it
//! says what is there (items with their controls) and answers events; the
//! kit draws it like everything else.
//!
//! A plugin is a folder in the plugins directory (EASYROMS/plugins, i.e.
//! /roms/plugins; AARKOS_PLUGINS: another one):
//!
//!   plugin.toml   name, version, permissions, slots (manifest.rs)
//!   plugin.wasm   the module (runtime.rs: its exports and imports)
//!   icons.txt     optional: its own 24x24 icons, as src/ui/art/icons.txt
//!
//! Each becomes a [`Plugin`], a `Provider` of the registry. The module is
//! started the first time a screen asks it for something and dropped with
//! the registry (when the menu closes): nothing of a plugin runs while its
//! screens are not shown. A plugin that traps, runs out of fuel or answers
//! nonsense is turned off until then, and the screen says so.

pub mod manifest;
pub mod runtime;
pub mod wire;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use ui::log::log;
use ui::pocket::art::{Icon, Pixmap};
use ui::pocket::page::{self, Art, Info};
use ui::pocket::registry::{Event, PageSpec, Provider, Registry, Reply, Request};

use manifest::{Manifest, Permission};
use runtime::{Host, Runtime};

/// Where the plugins are
pub const DIR: &str = "/roms/plugins";
/// Where their stores are (ROOT partition)
pub const DATA: &str = "/var/lib/r36s/plugins";

pub fn dir() -> PathBuf {
    PathBuf::from(std::env::var("AARKOS_PLUGINS").unwrap_or_else(|_| DIR.into()))
}

fn data_dir() -> PathBuf {
    PathBuf::from(std::env::var("AARKOS_PLUGIN_DATA").unwrap_or_else(|_| DATA.into()))
}

/// The games card, for the "files" permission (AARKOS_ROMS, as Home)
fn roms_dir() -> PathBuf {
    PathBuf::from(std::env::var("AARKOS_ROMS").unwrap_or_else(|_| "/roms".into()))
}

/// A plugin's `{"run":[program, args..]}` as the command for
/// `Request::Run`: the program is a file of its own folder (a relative
/// path, no "..") and becomes absolute; nothing can hold a tab or a newline
/// (the launch line, C2) or be empty
fn program(folder: &Path, mut args: Vec<String>) -> Result<Vec<String>, String> {
    let rel = args.first().ok_or("no program")?;
    let p = Path::new(rel);
    let inside = p.components().all(|c| matches!(c, std::path::Component::Normal(_)));
    if rel.is_empty() || !inside {
        return Err(format!("\"{rel}\" is not a file of the plugin's folder"));
    }
    if args.iter().any(|a| a.is_empty() || a.contains(['\t', '\n'])) {
        return Err("an empty argument, or a tab or a newline in one".into());
    }
    let full = folder.join(p);
    if !full.is_file() {
        return Err(format!("no program \"{rel}\""));
    }
    args[0] = full.to_str().ok_or("not a UTF-8 path")?.to_string();
    Ok(args)
}

/// The icons of a plugin's icons.txt ("icon <name>", then 24 rows)
fn load_icons(p: &Path) -> HashMap<String, Rc<Pixmap>> {
    let Ok(text) = std::fs::read_to_string(p) else { return HashMap::new() };
    let mut out = HashMap::new();
    let mut cur: Option<(String, String)> = None;
    let flush = |c: Option<(String, String)>, out: &mut HashMap<String, Rc<Pixmap>>| {
        if let Some((name, rows)) = c {
            match Pixmap::parse(&rows) {
                Ok(px) => {
                    out.insert(name, Rc::new(px));
                }
                Err(e) => log("plugin", &format!("{}: icon {name}: {e}", p.display())),
            }
        }
    };
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("icon ") {
            flush(cur.take(), &mut out);
            cur = Some((name.trim().to_string(), String::new()));
        } else if let Some((_, rows)) = cur.as_mut() {
            if !line.trim().is_empty() && !line.starts_with('#') {
                rows.push_str(line);
                rows.push('\n');
            }
        }
    }
    flush(cur, &mut out);
    out
}

/// A plugin as a provider of the registry
pub struct Plugin {
    pub manifest: Manifest,
    folder: PathBuf,
    icons: HashMap<String, Rc<Pixmap>>,
    rt: Option<Runtime>,
    /// why it is off (trapped, could not start)
    pub failed: Option<String>,
}

impl Plugin {
    /// Read a plugin's folder (the module is started later)
    pub fn open(folder: &Path) -> Result<Plugin, String> {
        let text = std::fs::read_to_string(folder.join("plugin.toml")).map_err(|e| format!("plugin.toml: {e}"))?;
        let manifest = Manifest::parse(&text)?;
        if !folder.join("plugin.wasm").is_file() {
            return Err("no plugin.wasm".into());
        }
        Ok(Plugin { icons: load_icons(&folder.join("icons.txt")), manifest, folder: folder.into(), rt: None, failed: None })
    }

    fn name(&self) -> &str {
        &self.manifest.name
    }

    /// Its slots: the manifest's, and its own pages
    fn serves(&self, slot: &str) -> bool {
        self.manifest.slots.iter().any(|s| s == slot)
            || slot.strip_prefix(self.name()).is_some_and(|r| r.starts_with('/'))
    }

    /// Ask the module; None (and off for the session) when it failed
    fn ask(&mut self, msg: &wire::Msg) -> Option<String> {
        if self.failed.is_some() {
            return None;
        }
        if self.rt.is_none() {
            let mut host = Host::new(&self.manifest.name);
            host.store = self.manifest.may(Permission::Store).then(|| data_dir().join(&self.manifest.name));
            host.files = self.manifest.may(Permission::Files).then(roms_dir);
            host.net = self.manifest.may(Permission::Net);
            let started = std::fs::read(self.folder.join("plugin.wasm"))
                .map_err(|e| e.to_string())
                .and_then(|w| Runtime::load(&w, host));
            match started {
                Ok(rt) => self.rt = Some(rt),
                Err(e) => return self.fail(&e),
            }
        }
        let text = serde_json::to_string(msg).expect("messages serialize");
        match self.rt.as_mut().expect("started").call(&text) {
            Ok(r) => Some(r),
            Err(e) => self.fail(&e),
        }
    }

    fn fail(&mut self, why: &str) -> Option<String> {
        log("plugin", &format!("{}: {why}; off until the menu closes", self.manifest.name));
        self.failed = Some(why.into());
        self.rt = None;
        None
    }

    fn icon(&self, name: &Option<String>) -> Option<Icon> {
        let n = name.as_deref()?;
        Some(match self.icons.get(n) {
            Some(px) => Icon::Own(px.clone()),
            None => Icon::named(n),
        })
    }

    fn item(&self, w: wire::Item) -> (i32, page::Item) {
        let control = match w.control {
            wire::Control::Action => page::Control::Action,
            wire::Control::Open(v) => page::Control::Open(v),
            wire::Control::Choice { options, index } => {
                let index = index.min(options.len().saturating_sub(1));
                page::Control::Choice { options, index }
            }
            wire::Control::Toggle(on) => page::Control::Toggle(on),
            wire::Control::Level { value, step } => page::Control::Level { value: value.clamp(0, 100), step: step.clamp(1, 100) },
            wire::Control::Info(t) => page::Control::Info(t),
            wire::Control::Detail(t) => page::Control::Detail(t),
            wire::Control::Mark => page::Control::Mark,
        };
        let mut it = page::Item::new(&w.id, &w.label, control);
        it.sub = w.sub;
        it.help = w.help;
        it.icon = self.icon(&w.icon);
        // plugins come after the built-in items
        (w.order.max(1000), it)
    }

    fn control(c: &page::Control) -> wire::Control {
        match c.clone() {
            page::Control::Action => wire::Control::Action,
            page::Control::Open(v) => wire::Control::Open(v),
            page::Control::Choice { options, index } => wire::Control::Choice { options, index },
            page::Control::Toggle(on) => wire::Control::Toggle(on),
            page::Control::Level { value, step } => wire::Control::Level { value, step },
            page::Control::Info(t) => wire::Control::Info(t),
            page::Control::Detail(t) => wire::Control::Detail(t),
            page::Control::Mark => wire::Control::Mark,
        }
    }
}

impl Provider for Plugin {
    fn name(&self) -> &str {
        &self.manifest.name
    }

    fn items(&mut self, slot: &str) -> Vec<(i32, page::Item)> {
        if !self.serves(slot) {
            return vec![];
        }
        let Some(r) = self.ask(&wire::Msg::Items { slot: slot.into() }) else { return vec![] };
        match serde_json::from_str::<Vec<wire::Item>>(&r) {
            Ok(items) => items.into_iter().take(64).map(|w| self.item(w)).collect(),
            Err(e) => {
                self.fail(&format!("items: {e}"));
                vec![]
            }
        }
    }

    fn info(&mut self, slot: &str, id: &str) -> Option<Info> {
        let r = self.ask(&wire::Msg::Info { slot: slot.into(), id: id.into() })?;
        let w: Option<wire::Info> = serde_json::from_str(&r).ok()?;
        let w = w?;
        Some(Info {
            kicker: w.kicker,
            title: w.title,
            line: w.line,
            body: w.body,
            art: self.icon(&w.icon).map_or(Art::None, Art::Icon),
            ..Info::default()
        })
    }

    fn event(&mut self, slot: &str, id: &str, ev: &Event) -> Reply {
        let event = match ev {
            Event::Activate => wire::Event::Activate,
            Event::Changed(c) => wire::Event::Changed(Self::control(c)),
            // plugins do not ask for the keyboard (no Input in the wire)
            Event::Text(_) => return Reply::None,
        };
        let name = self.manifest.name.clone();
        let Some(r) = self.ask(&wire::Msg::Event { slot: slot.into(), id: id.into(), event }) else {
            return Reply::Error(format!("Plugin {name} stopped"));
        };
        match serde_json::from_str::<wire::Reply>(&r) {
            Ok(wire::Reply::None) => Reply::None,
            Ok(wire::Reply::Refresh) => Reply::Refresh,
            Ok(wire::Reply::Toast(t)) => Reply::Toast(t),
            Ok(wire::Reply::Error(t)) => Reply::Error(t),
            Ok(wire::Reply::Close) => Reply::Close,
            Ok(wire::Reply::Open(o)) => Reply::Open(PageSpec {
                id: o.id,
                title: o.title,
                layout: match o.layout {
                    wire::Layout::List => page::Layout::List { info_h: 56 },
                    wire::Layout::Grid => page::Layout::Grid { cols: 3 },
                },
            }),
            Ok(wire::Reply::Run(args)) if self.manifest.may(Permission::Run) => match program(&self.folder, args) {
                Ok(cmd) => Reply::Request(Request::Run(cmd)),
                Err(e) => {
                    log("plugin", &format!("{name}: run: {e}"));
                    Reply::Error(format!("Plugin {name}: {e}"))
                }
            },
            Ok(wire::Reply::Run(_)) => Reply::Error(format!("Plugin {name} may not start programs")),
            Err(e) => {
                self.fail(&format!("reply: {e}"));
                Reply::Error(format!("Plugin {name} stopped"))
            }
        }
    }
}

/// Every plugin in the plugins directory, in name order; the broken ones
/// are logged and left out
pub fn load_all() -> Vec<Plugin> {
    let d = dir();
    let Ok(rd) = std::fs::read_dir(&d) else { return vec![] };
    let mut folders: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
    folders.sort();
    let mut out: Vec<Plugin> = Vec::new();
    for f in folders {
        match Plugin::open(&f) {
            Ok(p) if out.iter().any(|o| o.manifest.name == p.manifest.name) => {
                log("plugin", &format!("{}: a second plugin named {}, left out", f.display(), p.manifest.name))
            }
            // the built-in providers' names are taken
            Ok(p) if ["system", "home"].contains(&p.manifest.name.as_str()) => {
                log("plugin", &format!("{}: the name {} is taken, left out", f.display(), p.manifest.name))
            }
            Ok(p) => out.push(p),
            Err(e) => log("plugin", &format!("{}: {e}", f.display())),
        }
    }
    out
}

/// Register every plugin of the plugins directory
pub fn register_all(reg: &mut Registry) {
    for p in load_all() {
        reg.register(Box::new(p));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A module written by hand: its items reply is a constant JSON in a
    /// data segment; "event" loops forever (fuel)
    const WAT: &str = r#"
(module
  (memory (export "memory") 1)
  (data (i32.const 64) "[{\"id\":\"hi\",\"label\":\"Hello\",\"icon\":\"tools\",\"control\":\"action\"}]")
  (func (export "alloc") (param i32) (result i32) (i32.const 4096))
  (func (export "call") (param $p i32) (param $l i32) (result i64)
    ;; the message starts {"op":"event"...: byte 7 is 'e'
    (if (i32.eq (i32.load8_u (i32.add (local.get $p) (i32.const 7))) (i32.const 101))
      (then (loop $forever (br $forever))))
    (i64.or (i64.shl (i64.const 64) (i64.const 32)) (i64.const 63))))
"#;

    fn plugin(dir: &Path) -> Plugin {
        std::fs::create_dir_all(dir).unwrap();
        std::fs::write(dir.join("plugin.toml"), "name = \"t\"\nslots = [\"settings\"]\n").unwrap();
        std::fs::write(dir.join("plugin.wasm"), wat::parse_str(WAT).unwrap()).unwrap();
        Plugin::open(dir).unwrap()
    }

    #[test]
    fn items_come_from_the_module_and_a_loop_turns_it_off() {
        let d = std::env::temp_dir().join(format!("aarkos-plugin-test-{}", std::process::id()));
        let mut p = plugin(&d);
        assert!(p.items("home").is_empty(), "not its slot");
        let items = p.items("settings");
        assert_eq!(items.len(), 1);
        assert_eq!((items[0].0, items[0].1.label.as_str()), (1000, "Hello"));
        // the event message loops: out of fuel, off, an error on screen
        let r = p.event("settings", "hi", &Event::Activate);
        assert_eq!(r, Reply::Error("Plugin t stopped".into()));
        assert!(p.failed.is_some());
        assert!(p.items("settings").is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn programs_only_from_its_own_folder() {
        let d = std::env::temp_dir().join(format!("aarkos-plugin-run-{}", std::process::id()));
        std::fs::create_dir_all(d.join("bin")).unwrap();
        std::fs::write(d.join("bin/scan"), "#!/bin/sh\n").unwrap();
        let s = |v: &[&str]| v.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        let full = d.join("bin/scan").to_str().unwrap().to_string();
        assert_eq!(program(&d, s(&["bin/scan", "-a"])), Ok(vec![full, "-a".into()]));
        for bad in [&["../x"][..], &["/bin/sh"], &["bin/../bin/scan"], &["bin/none"], &[], &["bin/scan", ""], &["bin/scan", "a\tb"]]
        {
            assert!(program(&d, s(bad)).is_err(), "{bad:?}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }
}
