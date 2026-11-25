// SPDX-License-Identifier: GPL-3.0-or-later
//! aarkos-home: the aArkOS home screen, the first thing shown at power on.
//!
//! A launcher in the spirit of MinUI: Recently played, the systems that
//! have games, their folders and games, and Settings. It owns the display
//! (DRM master on tty1) and the d-pad does everything:
//!
//!   UP / DOWN               move (held: repeat)
//!   LEFT / RIGHT, L1 / R1   page up / down
//!   L2 / R2                 previous / next initial letter
//!   A                       open, or launch
//!   B                       back
//!
//! FN belongs to the system menu (r36s-sysmenu), which pauses Home and
//! draws over it; the volume keys too. Home ignores both. Settings is the
//! daemon's as well: Home asks for it through /run/r36s/sysmenu.cmd (C7).
//!
//! Launching (contract C2, docs/plan-home-ui.md): Home writes one line to
//! /run/r36s/launch and exits with 0; the frontend runs it and then starts
//! Home again, which reopens where it was (home.state).
//!
//! Signals (docs/plan-phase2.md):
//!   SIGUSR1  the font setting changed: reload it and redraw (C8)
//!   SIGUSR2  the daemon wrote "retroarch" to /run/r36s/launch: exit 0
//!            without writing it (C9)
//!
//!   aarkos-home                               the home screen
//!   aarkos-home --preview <out.ppm> [keys]    no display, no buttons: the
//!       screen after the comma-separated keys (up, down, left, right, a,
//!       b, x, y, l1, r1, l2, r2, start, select) as a 640x480 PPM; a launch
//!       or a Settings request is printed instead of done
//!
//! Environment (tests, previews): AARKOS_ROMS, AARKOS_SYSTEMS,
//! AARKOS_HOME_DIR, AARKOS_RUN (config.rs), AARKOS_SETTINGS
//! (ui::settings), AARKOS_FONTS (ui::font), AARKOS_WALLPAPER
//! (ui::widgets).

mod config;
mod library;
mod lists;
mod persist;
mod view;

use std::ffi::c_int;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ui::draw::Canvas;
use ui::input::{self, Event, Input};
use ui::kms::Output;
use ui::log::log;

use config::Config;
use lists::{Library, Nav, Request};
use persist::Launch;
use view::View;

const STAGE: &str = "home";
/// Redraw at least this often (the clock)
const CLOCK_MS: u64 = 30_000;
/// Longest wait for a button: a signal that lands just before the wait
/// begins is still seen this soon
const POLL_MS: i32 = 250;

// Linux signal numbers (the same on arm64 and x86_64)
const SIGUSR1: c_int = 10;
const SIGUSR2: c_int = 12;
/// open(2) flag (the same on arm64 and x86_64)
const O_NONBLOCK: i32 = 0o4000;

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

/// The lists, back where Home was the last time
fn start(cfg: Config) -> (Library, Nav) {
    let lib = Library::load(cfg);
    let mut nav = Nav::new(&lib);
    nav.restore(&lib, &persist::load_positions(&lib.cfg.state()));
    (lib, nav)
}

fn describe(l: &Launch) -> String {
    let Launch::Game { core, rom } = l;
    format!("game {} ({core})", rom.display())
}

/// Remember where we are (home.state); not fatal: Home just starts at the
/// top next time
fn save_position(lib: &Library, nav: &Nav) {
    if let Err(e) = persist::save_positions(&lib.cfg.state(), &nav.positions(lib)) {
        log(STAGE, &format!("cannot save the position: {e}"));
    }
}

/// Hand `l` to the frontend
fn launch(lib: &Library, nav: &Nav, l: &Launch) -> io::Result<()> {
    save_position(lib, nav);
    persist::write_launch(&lib.cfg.run, l)
}

/// Ask the system menu daemon to open Settings over Home (contract C7).
/// Non-blocking: with no reader (the daemon is not running) the open fails
/// with ENXIO instead of hanging Home.
fn open_settings(lib: &Library) -> io::Result<()> {
    let mut f = OpenOptions::new().write(true).custom_flags(O_NONBLOCK).open(lib.cfg.sysmenu_cmd())?;
    f.write_all(b"settings\n")
}

fn run() -> i32 {
    log(STAGE, "started");
    install_signals();
    let (lib, mut nav) = start(Config::from_env());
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
    let mut view = View::new(out.w, out.h);
    let mut canvas = Canvas::new(out.w, out.h);
    let mut inp: Option<Input> = None;
    let mut missing_logged = false;
    let mut error: Option<String> = None;
    let mut dirty = true;
    let mut drawn = Instant::now();

    loop {
        if RETROARCH.swap(false, Ordering::SeqCst) {
            // the daemon has written the launch file: just leave
            save_position(&lib, &nav);
            log(STAGE, "RetroArch requested by the system menu, exiting");
            return 0;
        }
        if RELOAD.swap(false, Ordering::SeqCst) {
            log(STAGE, "settings changed, reloading the font");
            view.reload();
            dirty = true;
        }
        if dirty || drawn.elapsed() >= Duration::from_millis(CLOCK_MS) {
            view::draw(&mut canvas, &nav, &mut view, error.as_deref());
            out.present(&canvas);
            drawn = Instant::now();
            dirty = false;
        }
        let Some(i) = inp.as_mut() else {
            // the gamepad comes from r36s-gamepad: it may not be there yet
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
                error = None;
                dirty = true;
                match nav.press(&lib, k) {
                    Some(Request::Launch(l)) => match launch(&lib, &nav, &l) {
                        Ok(()) => {
                            log(STAGE, &format!("launch {}", describe(&l)));
                            return 0;
                        }
                        Err(e) => {
                            log(STAGE, &format!("cannot launch {}: {e}", describe(&l)));
                            error = Some(format!("Cannot start it: {e}"));
                        }
                    },
                    Some(Request::Settings) => {
                        if let Err(e) = open_settings(&lib) {
                            log(STAGE, &format!("cannot ask the system menu for Settings: {e}"));
                            error = Some("System menu not running".into());
                        }
                    }
                    None => {}
                }
            }
        }
    }
}

fn key_code(name: &str) -> Option<u16> {
    Some(match name.trim().to_ascii_lowercase().as_str() {
        "up" => input::BTN_UP,
        "down" => input::BTN_DOWN,
        "left" => input::BTN_LEFT,
        "right" => input::BTN_RIGHT,
        "a" => input::BTN_A,
        "b" => input::BTN_B,
        "x" => input::BTN_X,
        "y" => input::BTN_Y,
        "l1" => input::BTN_L1,
        "r1" => input::BTN_R1,
        "l2" => input::BTN_L2,
        "r2" => input::BTN_R2,
        "start" => input::BTN_START,
        "select" => input::BTN_SELECT,
        _ => return None,
    })
}

/// The screen after `keys`, into a PPM file; launches and Settings
/// requests are printed
fn preview(path: &str, keys: &str) -> Result<(), String> {
    let (lib, mut nav) = start(Config::from_env());
    for k in keys.split(',').filter(|k| !k.trim().is_empty()) {
        let code = key_code(k).ok_or_else(|| format!("unknown key \"{k}\""))?;
        match nav.press(&lib, code) {
            Some(Request::Launch(l)) => {
                let line = l.line().unwrap_or_default();
                println!("launch: {}", std::ffi::OsStr::from_bytes(&line).to_string_lossy());
            }
            Some(Request::Settings) => println!("settings"),
            None => {}
        }
    }
    let mut c = Canvas::new(640, 480);
    let mut view = View::preview(c.w, c.h);
    view::draw(&mut c, &nav, &mut view, None);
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
