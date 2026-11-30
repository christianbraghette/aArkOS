// SPDX-License-Identifier: GPL-3.0-or-later
//! aarkos-home: the aArkOS home screen, the first thing shown at power on.
//!
//! The systems that have games on a home row (the pocket look,
//! docs/mockups/pocket), Recently played first; then their folders and
//! games. It owns the display (DRM master on tty1); the buttons are the
//! pocket kit's (ui::pocket::page), plus:
//!
//!   X        (home row) play the most recent game again
//!   L2 / R2  (lists) previous / next initial letter
//!
//! FN belongs to the system menu (r36s-sysmenu), which pauses Home and
//! draws over it (Settings and Power are there too); the volume keys too.
//! Home ignores both.
//!
//! Launching (contract C2, docs/plan-home-ui.md): Home writes one line to
//! /run/r36s/launch and exits with 0; the frontend runs it and then starts
//! Home again, which reopens where it was (home.state). A game, or a
//! plugin's own program (its `run` reply, Request::Run).
//!
//! Signals (docs/plan-phase2.md):
//!   SIGUSR1  the settings changed (C8): read the menu sounds setting again
//!            and redraw
//!   SIGUSR2  the daemon wrote /run/r36s/launch ("retroarch", or a
//!            plugin's program from Settings): exit 0 without writing it
//!            (C9)
//!
//!   aarkos-home                               the home screen
//!   aarkos-home --preview <out.ppm> [keys]    no display, no buttons: the
//!       screen after the comma-separated keys (up, down, left, right, a,
//!       b, x, y, l1, r1, l2, r2, start, select) as a 640x480 PPM; a launch
//!       is printed instead of done
//!
//! Environment (tests, previews): AARKOS_ROMS, AARKOS_SYSTEMS,
//! AARKOS_HOME_DIR, AARKOS_RUN (config.rs), AARKOS_SETTINGS
//! (ui::settings), AARKOS_WALLPAPER (ui::pocket::paint), AARKOS_SOUND=off.

mod config;
mod library;
mod lists;
mod persist;
mod screens;

use std::cell::RefCell;
use std::ffi::c_int;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ui::draw::Canvas;
use ui::input::{self, Event, Input};
use ui::kms::Output;
use ui::log::log;
use ui::pocket::page::{Key, Place, Ui};
use ui::pocket::registry::{Registry, Request};
use ui::pocket::parts::Status;
use ui::pocket::sound::{Sound, Sounds};
use ui::pocket::{self, paint};
use ui::settings::Settings;
use ui::theme::SUNSET;

use config::Config;
use lists::Library;
use persist::{Launch, Position};
use screens::{HomeAction, Main, Shared};

const STAGE: &str = "home";
/// Redraw at least this often (the clock)
const CLOCK_MS: u64 = 30_000;
/// Longest wait for a button: a signal that lands just before the wait
/// begins is still seen this soon
const POLL_MS: i32 = 250;

// Linux signal numbers (the same on arm64 and x86_64)
const SIGUSR1: c_int = 10;
const SIGUSR2: c_int = 12;

/// Set by the signal handler, read by the main loop (all a handler may
/// safely do is store to an atomic)
static RELOAD: AtomicBool = AtomicBool::new(false);
static RETROARCH: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(sig: c_int) {
    match sig {
        SIGUSR1 => RELOAD.store(true, Ordering::SeqCst),
        SIGUSR2 => RETROARCH.store(true, Ordering::SeqCst),
        _ => {}
    }
}

extern "C" {
    // libc's signal(): BSD semantics (the handler stays installed), and a
    // blocking poll() still returns EINTR, so the loop wakes up at once
    fn signal(sig: c_int, handler: extern "C" fn(c_int)) -> usize;
}

fn install_signals() {
    // SAFETY: on_signal only stores to atomics, which is async-signal-safe.
    unsafe {
        signal(SIGUSR1, on_signal);
        signal(SIGUSR2, on_signal);
    }
}

/// The screens, back where Home was the last time
fn start(cfg: Config, sounds: Sounds) -> (Rc<Shared>, Ui<HomeAction>) {
    let reg = Registry::new();
    plugins::register_all(&mut reg.borrow_mut());
    let sh = Rc::new(Shared { lib: Library::load(cfg), thumbs: RefCell::default(), reg });
    let mut ui = Ui::new(Box::new(Main::new(sh.clone())), paint::background(), sounds);
    let saved: Vec<Place> = persist::load_positions(&sh.lib.cfg.state())
        .into_iter()
        .map(|p| Place { id: p.key, sel: p.sel, label: p.label })
        .collect();
    screens::restore(&mut ui, &sh, &saved);
    (sh, ui)
}

fn describe(l: &Launch) -> String {
    match l {
        Launch::Game { core, rom } => format!("game {} ({core})", rom.display()),
        Launch::Program(argv) => format!("program {}", argv.join(" ")),
    }
}

/// Remember where we are (home.state); not fatal: Home just starts at the
/// top next time
fn save_position(sh: &Shared, ui: &Ui<HomeAction>) {
    let pos: Vec<Position> =
        ui.path().into_iter().map(|p| Position { key: p.id, sel: p.sel, label: p.label }).collect();
    if let Err(e) = persist::save_positions(&sh.lib.cfg.state(), &pos) {
        log(STAGE, &format!("cannot save the position: {e}"));
    }
}

/// Hand `l` to the frontend
fn launch(sh: &Shared, ui: &Ui<HomeAction>, l: &Launch) -> io::Result<()> {
    save_position(sh, ui);
    persist::write_launch(&sh.lib.cfg.run, l)
}

fn sounds() -> Sounds {
    Sounds::new(Settings::load().menu_sounds)
}

/// Draw the screens into the panel-sized canvas
fn render(ui: &mut Ui<HomeAction>, logical: &mut Canvas, out: &mut Canvas, st: &Status) {
    ui.draw(logical, st);
    paint::present(logical, out);
}

fn run() -> i32 {
    log(STAGE, "started");
    install_signals();
    let (sh, mut ui) = start(Config::from_env(), sounds());
    // Another program may still hold the display (DRM master) for a moment:
    // RetroArch finishing its exit, the system menu drawing. Retry for 5 s.
    let mut tries = 0;
    let mut out = loop {
        match Output::open() {
            Ok(o) => break o,
            Err(e) if tries < 25 => {
                if tries == 0 {
                    log(STAGE, &format!("display busy ({e}), retrying"));
                }
                tries += 1;
                std::thread::sleep(Duration::from_millis(200));
            }
            Err(e) => {
                log(STAGE, &format!("cannot open the display: {e}"));
                return 1;
            }
        }
    };
    let mut logical = pocket::canvas();
    let mut canvas = Canvas::new(out.w, out.h);
    let mut inp: Option<Input> = None;
    let mut missing_logged = false;
    let mut dirty = true;
    let mut drawn = Instant::now();

    loop {
        if RETROARCH.swap(false, Ordering::SeqCst) {
            // the daemon has written the launch file: just leave
            save_position(&sh, &ui);
            log(STAGE, "the system menu wrote the launch file, exiting");
            return 0;
        }
        if RELOAD.swap(false, Ordering::SeqCst) {
            log(STAGE, "settings changed, reading them again");
            ui.sounds = sounds();
            dirty = true;
        }
        if dirty || drawn.elapsed() >= Duration::from_millis(CLOCK_MS) {
            render(&mut ui, &mut logical, &mut canvas, &pocket::status_now());
            out.present(&canvas);
            drawn = Instant::now();
            dirty = false;
        }
        let Some(i) = inp.as_mut() else {
            // the gamepad driver is a module: it may not be there yet
            inp = Input::open();
            if inp.is_some() {
                log(STAGE, &format!("listening to \"{}\"", input::GAMEPAD));
                missing_logged = false;
            } else {
                if !missing_logged {
                    log(STAGE, &format!("no \"{}\" yet, waiting", input::GAMEPAD));
                    missing_logged = true;
                }
                std::thread::sleep(Duration::from_millis(POLL_MS as u64));
            }
            continue;
        };
        match i.next(POLL_MS) {
            Event::Gone => inp = None,
            // a signal, or nothing yet: the checks at the top of the loop
            Event::Timeout | Event::FnUp => {}
            // FN combinations and the volume keys are the system menu's
            Event::Press(k) if i.fn_held() || k == input::KEY_VOLUMEUP || k == input::KEY_VOLUMEDOWN => {}
            Event::Press(k) => {
                let Some(key) = Key::from_code(k) else { continue };
                let (redraw, act) = ui.key(key);
                dirty |= redraw;
                let act = match act {
                    // a plugin's program: the frontend runs it as a game
                    Some(HomeAction::Request(Request::Run(argv))) => Some(HomeAction::Launch(Launch::Program(argv))),
                    Some(HomeAction::Request(r)) => {
                        log(STAGE, &format!("plugin request not handled: {r:?}"));
                        ui.toast("Not possible from here yet", SUNSET);
                        ui.play(Sound::Error);
                        dirty = true;
                        None
                    }
                    a => a,
                };
                if let Some(HomeAction::Launch(l)) = act {
                    match launch(&sh, &ui, &l) {
                        Ok(()) => {
                            log(STAGE, &format!("launch {}", describe(&l)));
                            ui.sounds.play_detached(Sound::Launch);
                            return 0;
                        }
                        Err(e) => {
                            log(STAGE, &format!("cannot launch {}: {e}", describe(&l)));
                            ui.toast(&format!("Cannot start it: {e}"), SUNSET);
                            ui.play(Sound::Error);
                            dirty = true;
                        }
                    }
                }
            }
        }
    }
}

/// The screen after `keys`, into a PPM file; launches are printed
fn preview(path: &str, keys: &str) -> Result<(), String> {
    let (_sh, mut ui) = start(Config::from_env(), Sounds::new(false));
    for k in keys.split(',').filter(|k| !k.trim().is_empty()) {
        let key = Key::from_name(&k.trim().to_ascii_lowercase()).ok_or_else(|| format!("unknown key \"{k}\""))?;
        let l = match ui.key(key).1 {
            Some(HomeAction::Launch(l)) => Some(l),
            Some(HomeAction::Request(Request::Run(argv))) => Some(Launch::Program(argv)),
            _ => None,
        };
        if let Some(l) = l {
            let line = l.line().unwrap_or_default();
            println!("launch: {}", std::ffi::OsStr::from_bytes(&line).to_string_lossy());
        }
    }
    let mut logical = pocket::canvas();
    let mut c = Canvas::new(640, 480);
    let st = Status { battery: Some((82, false)), clock: "21:47".into() };
    render(&mut ui, &mut logical, &mut c, &st);
    c.write_ppm(path).map_err(|e| format!("{path}: {e}"))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    match args.get(1).map(String::as_str) {
        None => std::process::exit(run()),
        Some("--preview") if (3..=4).contains(&args.len()) => {
            let keys = args.get(3).map_or("", String::as_str);
            if let Err(e) = preview(&args[2], keys) {
                eprintln!("aarkos-home: preview: {e}");
                std::process::exit(1);
            }
        }
        _ => {
            eprintln!("usage: aarkos-home [--preview <out.ppm> [key,key,...]]");
            std::process::exit(2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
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
        let cfg = || Config { roms: roms.clone(), systems: t.join("systems.list"), home_dir: t.join("home"), run: t.join("run") };

        let (sh, mut ui) = start(cfg(), Sounds::new(false));
        let labels: Vec<String> = ui.top().page().items.iter().map(|i| i.label.clone()).collect();
        assert_eq!(labels, ["Game Boy Advance"]);
        assert_eq!(ui.key(Key::A).1, None);
        let labels: Vec<String> = ui.top().page().items.iter().map(|i| i.label.clone()).collect();
        assert_eq!(labels, ["Sub", "a", "B"]);
        ui.key(Key::Down);
        ui.key(Key::Down);
        save_position(&sh, &ui);

        let (_sh, mut ui) = start(cfg(), Sounds::new(false));
        assert_eq!(ui.depth(), 2);
        let Some(HomeAction::Launch(l)) = ui.key(Key::A).1 else { panic!("no launch") };
        assert_eq!(l, Launch::Game { core: "mgba".into(), rom: roms.join("gba/B.gba") });
        persist::write_launch(&cfg().run, &l).unwrap();
        let line = fs::read(t.join("run/launch")).unwrap();
        assert_eq!(line, format!("game\tmgba\t{}\n", roms.join("gba/B.gba").display()).into_bytes());

        let _ = fs::remove_dir_all(&t);
    }

    #[test]
    fn letters_jump() {
        let t = std::env::temp_dir().join(format!("aarkos-home-jump-{}", std::process::id()));
        let _ = fs::remove_dir_all(&t);
        let roms = t.join("roms");
        fs::create_dir_all(&t).unwrap();
        fs::write(t.join("systems.list"), "gba|Nintendo - Game Boy Advance|x|gba|mgba\n").unwrap();
        for g in ["Alpha", "Apple", "Beta", "Bravo", "Charlie"] {
            touch(&roms.join(format!("gba/{g}.gba")));
        }
        let cfg = Config { roms, systems: t.join("systems.list"), home_dir: t.join("home"), run: t.join("run") };
        let (_sh, mut ui) = start(cfg, Sounds::new(false));
        ui.key(Key::A);
        ui.key(Key::R2);
        assert_eq!(ui.cursor().sel, 2);
        ui.key(Key::R2);
        assert_eq!(ui.cursor().sel, 4);
        ui.key(Key::L2);
        assert_eq!(ui.cursor().sel, 2);
        let _ = fs::remove_dir_all(&t);
    }
}
