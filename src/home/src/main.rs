// SPDX-License-Identifier: GPL-3.0-or-later
//! aarkos-home: the aArkOS home screen, the first thing shown at power on.
//!
//! A launcher in the spirit of MinUI: Recents, the systems that have
//! games, their folders and games, Tools, and "Advanced (RetroArch)".
//! It owns the display (DRM master on tty1) and the d-pad does everything:
//!
//!   UP / DOWN               move (held: repeat)
//!   LEFT / RIGHT, L1 / R1   page up / down
//!   L2 / R2                 previous / next initial letter
//!   A                       open, or launch
//!   B                       back
//!
//! FN belongs to the system menu (r36s-sysmenu), which pauses Home and
//! draws over it; the volume keys too. Home ignores both.
//!
//! Launching (contract C2, docs/plan-home-ui.md): Home writes one line to
//! /run/r36s/launch and exits with 0; the frontend runs it and then starts
//! Home again, which reopens where it was (home.state).
//!
//!   aarkos-home                               the home screen
//!   aarkos-home --preview <out.ppm> [keys]    no display, no buttons: the
//!       screen after the comma-separated keys (up, down, left, right, a,
//!       b, x, y, l1, r1, l2, r2, start, select) as a 640x480 PPM; a launch
//!       is printed instead of written
//!
//! Environment (tests, previews): AARKOS_ROMS, AARKOS_SYSTEMS,
//! AARKOS_TOOLS, AARKOS_HOME_DIR, AARKOS_RUN (config.rs), AARKOS_FONTS
//! (ui::font).

mod config;
mod library;
mod lists;
mod persist;
mod view;

use std::os::unix::ffi::OsStrExt;
use std::time::{Duration, Instant};

use ui::draw::Canvas;
use ui::input::{self, Event, Input};
use ui::kms::Output;
use ui::log::log;

use config::Config;
use lists::{Library, Nav};
use persist::Launch;
use view::Fonts;

const STAGE: &str = "home";
/// Redraw at least this often (the clock)
const CLOCK_MS: i32 = 30_000;

/// The lists, back where Home was the last time
fn start(cfg: Config) -> (Library, Nav) {
    let lib = Library::load(cfg);
    let mut nav = Nav::new(&lib);
    nav.restore(&lib, &persist::load_positions(&lib.cfg.state()));
    (lib, nav)
}

fn describe(l: &Launch) -> String {
    match l {
        Launch::Game { core, rom } => format!("game {} ({core})", rom.display()),
        Launch::Tool(t) => format!("tool {}", t.display()),
        Launch::RetroArch => "RetroArch".into(),
    }
}

/// Hand `l` to the frontend: remember where we are, write the request
fn launch(lib: &Library, nav: &Nav, l: &Launch) -> std::io::Result<()> {
    if let Err(e) = persist::save_positions(&lib.cfg.state(), &nav.positions(lib)) {
        // not fatal: Home just starts at the top next time
        log(STAGE, &format!("cannot save the position: {e}"));
    }
    persist::write_launch(&lib.cfg.run, l)
}

fn run() -> i32 {
    log(STAGE, "started");
    let (lib, mut nav) = start(Config::from_env());
    let mut fonts = match Fonts::load() {
        Ok(f) => f,
        Err(e) => {
            log(STAGE, &format!("cannot load the fonts: {e}"));
            return 1;
        }
    };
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
    let mut canvas = Canvas::new(out.w, out.h);
    let mut inp: Option<Input> = None;
    let mut missing_logged = false;
    let mut error: Option<String> = None;
    let mut dirty = true;
    let mut drawn = Instant::now();

    loop {
        if dirty || drawn.elapsed() >= Duration::from_millis(CLOCK_MS as u64) {
            view::draw(&mut canvas, &nav, &mut fonts, error.as_deref());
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
                std::thread::sleep(Duration::from_secs(1));
            }
            continue;
        };
        match i.next(CLOCK_MS) {
            Event::Gone => inp = None,
            // the clock, or Home continued after the system menu
            Event::Timeout => dirty = true,
            Event::FnUp => {}
            // FN combinations and the volume keys are the system menu's
            Event::Press(k) if i.fn_held() || k == input::KEY_VOLUMEUP || k == input::KEY_VOLUMEDOWN => {}
            Event::Press(k) => {
                error = None;
                dirty = true;
                if let Some(l) = nav.press(&lib, k) {
                    match launch(&lib, &nav, &l) {
                        Ok(()) => {
                            log(STAGE, &format!("launch {}", describe(&l)));
                            return 0;
                        }
                        Err(e) => {
                            log(STAGE, &format!("cannot launch {}: {e}", describe(&l)));
                            error = Some(format!("Cannot start it: {e}"));
                        }
                    }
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

/// The screen after `keys`, into a PPM file; launches are printed
fn preview(path: &str, keys: &str) -> Result<(), String> {
    let (lib, mut nav) = start(Config::from_env());
    let mut fonts = Fonts::load().map_err(|e| format!("fonts: {e}"))?;
    for k in keys.split(',').filter(|k| !k.trim().is_empty()) {
        let code = key_code(k).ok_or_else(|| format!("unknown key \"{k}\""))?;
        if let Some(l) = nav.press(&lib, code) {
            let line = l.line().unwrap_or_default();
            println!("launch: {}", std::ffi::OsStr::from_bytes(&line).to_string_lossy());
        }
    }
    let mut c = Canvas::new(640, 480);
    view::draw(&mut c, &nav, &mut fonts, None);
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
