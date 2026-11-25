// SPDX-License-Identifier: GPL-3.0-or-later
//! r36s-sysmenu: the aArkOS system menu, drawn over whatever is on screen.
//!
//!   FN (press and release)       open / close the menu
//!   VOLUME UP / DOWN             volume
//!   FN held + VOLUME UP / DOWN   brightness
//!
//! There is no compositor (RetroArch, the frontend, drives the display
//! through KMS itself), so the menu borrows the screen instead: every
//! process on tty1 (the frontend and the game it started) is stopped with
//! SIGSTOP, the framebuffer being scanned out is mapped through DRM and the
//! menu is drawn into it. Closing the menu puts the original pixels back and
//! continues the processes, so the game resumes where it was. While the menu
//! is open the gamepad is grabbed: the paused programs never see the buttons
//! used in it.
//!
//! While a game runs the menu starts with the game entries (save and load
//! states, quit, RetroArch's own menu), sent to RetroArch as stdin commands
//! once it runs again (see retroarch.rs).
//!
//!   r36s-sysmenu                  daemon (r36s-sysmenu service)
//!   r36s-sysmenu --preview <ppm> [game [<entry> [<slot>]]]
//!                                 draw the menu over a test pattern into a
//!                                 640x480 PPM file (no device needed;
//!                                 AARKOS_FONTS = folder of the DejaVu
//!                                 fonts); "game": with a made-up game,
//!                                 entry number <entry> selected (default 1,
//!                                 Save state) and slot <slot> chosen

#[allow(dead_code)]
mod clock;
#[allow(dead_code)]
mod idle;
mod menu;
mod procs;
mod retroarch;
#[allow(dead_code)]
mod settings_ui;

use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use ui::draw::Canvas;
use ui::input::{self, Event, Input};
use ui::kms::Borrowed;
use ui::settings::{self, Profile, Store};
use ui::{bmp, log, palette as pal, status};

/// Performance profiles in the order of the menu
const PROFILES: [Profile; 3] = [Profile::Powersave, Profile::Balanced, Profile::Performance];

use menu::{Fonts, GameView, Item, Menu, Slot};
use retroarch::{Game, SlotTracker, AUTO, SLOTS};

const STAGE: &str = "sysmenu";
const SUSPEND: &str = "/usr/libexec/r36s/suspend";
const SHOT_DIR: &str = "/roms/screenshots";
/// volume / brightness step, percent
const STEP: i32 = 5;

static QUIT: AtomicBool = AtomicBool::new(false);

fn quitting() -> bool {
    QUIT.load(Ordering::Relaxed)
}

/// Same helper as the power key: it keeps the waking press from suspending again
fn suspend_now() {
    let _ = Command::new(SUSPEND).status();
}

fn screenshot(c: &Canvas) -> std::io::Result<String> {
    std::fs::create_dir_all(SHOT_DIR)?;
    let name = format!("{}.bmp", status::timestamp());
    bmp::write(c, &format!("{SHOT_DIR}/{name}"))?;
    // SAFETY: plain sync(2).
    unsafe { libc::sync() };
    Ok(name)
}

/// What to do once the menu is closed and the programs continue
enum After {
    Nothing,
    SaveState(i32),
    LoadState(i32),
    QuitGame,
    Advanced,
    /// a shell command (power off, restart...): the game quits first
    Run(&'static str),
}

/// Log a failed command to RetroArch
fn log_send(what: &str, r: std::io::Result<()>) {
    if let Err(e) = r {
        log::log(STAGE, &format!("{}: cannot send {what}: {e}", retroarch::FIFO));
    }
}

/// Milliseconds since `t0`, for the timing line of the menu opening
fn ms(t0: Instant) -> u128 {
    t0.elapsed().as_millis()
}

fn run_menu(inp: &mut Input, fonts: &mut Fonts, tracker: &mut SlotTracker, store: &mut Store) {
    // timing of the opening, logged with the first frame (plan-phase2 2.0)
    let t0 = Instant::now();
    let mut times = Vec::new();
    let paused = procs::pause_tty1();
    times.push(("pause", ms(t0)));
    let mut screen = match Borrowed::open() {
        Ok(s) => s,
        Err(e) => {
            log::log(STAGE, &format!("no screen to draw on: {e}"));
            procs::resume_tty1(&paused);
            return;
        }
    };
    times.push(("open", ms(t0)));
    let orig = screen.read();
    times.push(("read", ms(t0)));
    let bg = Canvas::dimmed(&orig);
    let mut canvas = Canvas::new(screen.w, screen.h);
    inp.grab(true);
    let game = procs::find_game(&paused).map(Game::new);
    let view = game.as_ref().map(|g| GameView::new(g, tracker.current(g.proc), &orig));
    times.push(("game", ms(t0)));
    store.reload_if_changed();
    let mut m = Menu::new(store.values.clone(), view);
    times.push(("settings", ms(t0)));
    log::log(
        STAGE,
        &format!(
            "menu open ({} paused, {})",
            paused.len(),
            match &game {
                Some(g) => format!(
                    "game {} pid {}, slot {}",
                    g.name().as_deref().unwrap_or("?"),
                    g.proc.pid,
                    tracker.current(g.proc)
                ),
                None => "no game".to_string(),
            }
        ),
    );

    let mut after = After::Nothing;
    let mut done = false;
    while !done && !quitting() {
        menu::draw(&mut canvas, &bg, &m, fonts);
        screen.write(&canvas);
        if !times.is_empty() {
            times.push(("shown", ms(t0)));
            let t: Vec<String> = times.drain(..).map(|(k, v)| format!("{k} {v}")).collect();
            log::log(STAGE, &format!("menu timing (ms): {}", t.join(", ")));
        }
        // refresh the clock and the status line now and then
        let key = match inp.next(5000) {
            Event::Gone => break,
            Event::Timeout => continue,
            Event::FnUp => {
                // FN alone (not used with VOLUME) closes the menu
                done = !inp.fn_used();
                continue;
            }
            Event::Press(k) => k,
        };
        let it = m.item();
        if key != input::BTN_A {
            m.confirm = None;
        }
        m.note = None;
        match key {
            input::BTN_B | input::BTN_START => done = true,
            input::BTN_UP => m.sel = (m.sel + m.items.len() - 1) % m.items.len(),
            input::BTN_DOWN => m.sel = (m.sel + 1) % m.items.len(),
            input::KEY_VOLUMEUP | input::KEY_VOLUMEDOWN => {
                let d = if key == input::KEY_VOLUMEUP { STEP } else { -STEP };
                if inp.fn_held() {
                    store.step_brightness(d);
                } else {
                    store.step_volume(d);
                }
                m.values = store.values.clone();
            }
            input::BTN_LEFT | input::BTN_RIGHT => {
                let d = if key == input::BTN_RIGHT { 1 } else { -1 };
                match it {
                    Item::Volume => {
                        store.step_volume(d * STEP);
                        m.values = store.values.clone();
                    }
                    Item::Brightness => {
                        store.step_brightness(d * STEP);
                        m.values = store.values.clone();
                    }
                    Item::Profile => {
                        let p = m.values.profile as i32 + d;
                        if let Some(&p) = PROFILES.get(p as usize).filter(|_| p >= 0) {
                            store.update(|s| s.profile = p);
                            m.values = store.values.clone();
                        }
                    }
                    Item::SaveState => {
                        if let Some(g) = m.game.as_mut() {
                            g.save = (g.save + d).clamp(0, SLOTS - 1);
                        }
                    }
                    Item::LoadState => {
                        if let Some(g) = m.game.as_mut() {
                            g.load = (g.load + d).clamp(g.load_min(), SLOTS - 1);
                        }
                    }
                    _ => {}
                }
            }
            input::BTN_A => {
                if it.confirms() && m.confirm != Some(it) {
                    m.confirm = Some(it);
                    continue;
                }
                match it {
                    Item::Continue => done = true,
                    Item::SaveState => {
                        if let Some(g) = &m.game {
                            after = After::SaveState(g.save);
                            done = true;
                        }
                    }
                    Item::LoadState => {
                        if let Some(g) = &m.game {
                            if g.known && g.slot(g.load).saved.is_none() {
                                m.note = Some((format!("{} is empty", menu::slot_name(g.load)), pal::BAD));
                            } else {
                                after = After::LoadState(g.load);
                                done = true;
                            }
                        }
                    }
                    Item::QuitGame => {
                        after = After::QuitGame;
                        done = true;
                    }
                    Item::Advanced => {
                        after = After::Advanced;
                        done = true;
                    }
                    Item::Screenshot => {
                        m.note = Some(match screenshot(&orig) {
                            Ok(name) => (format!("Saved screenshots/{name}"), pal::ACCENT),
                            Err(_) => ("Screenshot failed (is the games card mounted?)".into(), pal::BAD),
                        })
                    }
                    // the game stays paused in memory
                    Item::Sleep => suspend_now(),
                    Item::Restart => {
                        after = After::Run("reboot");
                        done = true;
                    }
                    Item::PowerOff => {
                        after = After::Run("poweroff");
                        done = true;
                    }
                    Item::Recovery => {
                        after = After::Run("touch /boot/recovery && sync && reboot");
                        done = true;
                    }
                    Item::Volume | Item::Brightness | Item::Profile => {}
                }
            }
            _ => {}
        }
    }

    // the game sees the screen as it left it, then continues; commands to
    // RetroArch only from here on, while it runs
    inp.wait_released();
    inp.grab(false);
    screen.write(&orig);
    drop(screen);
    procs::resume_tty1(&paused);
    let game = game.map(|g| g.proc);
    match (after, game) {
        (After::Nothing, _) => log::log(STAGE, "menu closed"),
        (After::SaveState(n), Some(p)) => {
            log::log(STAGE, &format!("menu closed: save state slot {n}"));
            log_send("the save", tracker.save(p, n));
        }
        (After::LoadState(n), Some(_)) => {
            let what = if n == AUTO { "resume (auto state)".to_string() } else { format!("slot {n}") };
            log::log(STAGE, &format!("menu closed: load state {what}"));
            log_send("LOAD_STATE_SLOT", retroarch::load(n));
        }
        (After::QuitGame, Some(p)) => {
            log::log(STAGE, "menu closed: quit game");
            retroarch::quit(p);
        }
        (After::Advanced, Some(_)) => {
            log::log(STAGE, "menu closed: RetroArch menu");
            log_send("MENU_TOGGLE", retroarch::send("MENU_TOGGLE"));
        }
        (After::Run(cmd), game) => {
            log::log(STAGE, &format!("menu closed: {cmd}"));
            if let Some(p) = game {
                // RetroArch writes the auto save state, the game resumes from it
                log::log(STAGE, "quit game first");
                if retroarch::quit_and_wait(p) {
                    log::log(STAGE, "game quit");
                } else {
                    log::log(
                        STAGE,
                        &format!("RetroArch did not quit within {} s", retroarch::QUIT_TIMEOUT.as_secs()),
                    );
                }
            }
            let _ = Command::new("/bin/sh").arg("-c").arg(cmd).spawn();
        }
        // game entries exist only with a game
        (_, None) => log::log(STAGE, "menu closed"),
    }
}

/// A made-up save state thumbnail (256x224, like SNES): sky, hills, ground
fn fake_thumb(hue: u32) -> Canvas {
    let mut c = Canvas::new(256, 224);
    for y in 0..224 {
        let sky = 0x203060 + ((y as u32 * 0x60 / 224) << 8) + (y as u32 * 0x80 / 224) + hue;
        c.fill(0, y, 256, 1, sky & 0xffffff);
    }
    for x in 0..256 {
        let h = 150 - ((x as f32 / 20.0).sin() * 18.0) as i32;
        c.fill(x, h, 1, 224 - h, 0x30a040);
    }
    c.fill(0, 192, 256, 32, 0x905020);
    for x in (0..256).step_by(16) {
        c.fill(x, 192, 1, 32, 0x603010);
    }
    c.fill(118, 160, 16, 32, 0xe03030);
    c
}

fn preview(path: &str, game: bool, entry: Option<usize>, slot: Option<i32>) -> std::io::Result<()> {
    let mut fonts = Fonts::load()?;
    let mut screen = Canvas::new(640, 480);
    for y in 0..480 {
        for x in 0..640 {
            screen.px[(y * 640 + x) as usize] = if (x / 40 + y / 40) % 2 == 1 { 0x406080 } else { 0xc08040 };
        }
    }
    let bg = Canvas::dimmed(&screen);
    let values = settings::Settings::default();
    let view = game.then(|| {
        // 18 Nov 2026 and later
        let t = 1_795_500_000;
        let mk = |saved: Option<i64>, thumb: Option<Canvas>| Slot { saved, thumb };
        let mut frame = Canvas::new(248, 186);
        frame.blit_scaled(&screen, 0, 0, 248, 186);
        GameView {
            name: "Super Mario World (USA)".to_string(),
            core: Some("snes9x".to_string()),
            known: true,
            slots: vec![
                mk(Some(t + 86_400), Some(fake_thumb(0x10))),
                mk(None, None),
                mk(Some(t), Some(fake_thumb(0x400000))),
                mk(Some(t + 3600), None),
                mk(None, None),
            ],
            save: slot.unwrap_or(1).clamp(0, SLOTS - 1),
            load: slot.unwrap_or(1).clamp(AUTO, SLOTS - 1),
            frame,
        }
    });
    let mut m = Menu::new(values, view);
    m.sel = entry.unwrap_or(1).min(m.items.len() - 1);
    let mut c = Canvas::new(640, 480);
    menu::draw(&mut c, &bg, &m, &mut fonts);
    c.write_ppm(path)
}

extern "C" fn on_signal(_: libc::c_int) {
    QUIT.store(true, Ordering::Relaxed);
}

fn install_signals() {
    for sig in [libc::SIGTERM, libc::SIGINT] {
        // SAFETY: a handler that only stores to an atomic; no SA_RESTART, so
        // poll() returns EINTR and the loops see QUIT.
        unsafe {
            let mut sa: libc::sigaction = std::mem::zeroed();
            sa.sa_sigaction = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
            libc::sigemptyset(&mut sa.sa_mask);
            libc::sigaction(sig, &sa, std::ptr::null_mut());
        }
    }
}

fn reap_children() {
    // SAFETY: non-blocking waitpid on any child (the commands run after
    // the menu); r36s-settings runs are waited for by Command itself.
    while unsafe { libc::waitpid(-1, std::ptr::null_mut(), libc::WNOHANG) } > 0 {}
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 3 && args[1] == "--preview" {
        let game = args.get(3).is_some_and(|a| a == "game");
        let entry = args.get(4).and_then(|a| a.parse().ok());
        let slot = args.get(5).and_then(|a| a.parse().ok());
        if let Err(e) = preview(&args[2], game, entry, slot) {
            eprintln!("r36s-sysmenu: preview: {e}");
            std::process::exit(1);
        }
        return;
    }

    install_signals();
    let mut fonts = match Fonts::load() {
        Ok(f) => f,
        Err(e) => {
            log::log(STAGE, &format!("cannot load the fonts: {e}"));
            std::process::exit(1);
        }
    };
    let mut tracker = SlotTracker::default();
    let mut store = Store::open();
    let mut inp: Option<Input> = None;
    while !quitting() {
        reap_children();
        let Some(i) = inp.as_mut() else {
            inp = Input::open();
            match &inp {
                Some(i) => log::log(
                    STAGE,
                    &format!(
                        "listening to \"{}\"{}",
                        input::GAMEPAD,
                        if i.has_volume_keys() {
                            format!(" and \"{}\"", input::VOLKEYS)
                        } else {
                            ", no volume keys".to_string()
                        }
                    ),
                ),
                None => std::thread::sleep(std::time::Duration::from_secs(1)),
            }
            continue;
        };
        match i.next(1000) {
            // device gone (r36s-gamepad restarted): open again
            Event::Gone => inp = None,
            Event::FnUp if !i.fn_used() => run_menu(i, &mut fonts, &mut tracker, &mut store),
            Event::Press(k) if k == input::KEY_VOLUMEUP || k == input::KEY_VOLUMEDOWN => {
                let d = if k == input::KEY_VOLUMEUP { STEP } else { -STEP };
                if i.fn_held() {
                    store.step_brightness(d);
                } else {
                    store.step_volume(d);
                }
            }
            _ => {}
        }
    }
}
