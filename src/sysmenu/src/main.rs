// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Christian Braghette
//! r36s-sysmenu: the aArkOS system menu daemon, drawn over whatever is on
//! screen (contracts C7-C12 in docs/contracts.md).
//!
//!   FN (press and release)       quick menu (Home) or game menu (a game)
//!   VOLUME UP / DOWN             volume, with a pop-up
//!   FN held + VOLUME UP / DOWN   brightness, with a pop-up
//!   POWER                        sleep or the power menu ("Power key");
//!                                held 1 s: the power menu
//!   /run/r36s/sysmenu.cmd        "settings", "power", "set KEY VALUE"
//!                                (contract C7), "tweak-test" (the test of
//!                                new performance tweaks, tweaks.rs)
//!   /run/r36s/display.sock       DRM leases for the program on screen
//!                                (contract C10, lease mode)
//!
//! It also turns the screen off and puts the device to sleep when no
//! button has been pressed for a while (idle.rs), and shows the
//! performance overlay over a game (perf.rs, setting perf_overlay).
//!
//! The daemon owns the display when it can (display.rs, lease mode): it is
//! DRM master, lends the screen to Home or RetroArch as a DRM lease, and
//! draws the menus on the overlay plane and the volume pop-up on the cursor
//! plane. Otherwise (borrow mode) the menus borrow the screen: the
//! framebuffer being scanned out is mapped through DRM and drawn into, and
//! closing puts the original pixels back (overlay.rs).
//! Either way every process on tty1 is stopped with SIGSTOP while a menu is
//! open, and the gamepad is grabbed: the paused programs never see the
//! buttons used in the menus. Commands for the game go to RetroArch once it
//! runs again (retroarch.rs).
//!
//!   r36s-sysmenu                  daemon (r36s-sysmenu service)
//!   r36s-sysmenu --preview <ppm> <quick|game|power|settings|keyboard|osd|perf|tweaks|splash> [<entry> [<slot>]]
//!                                 draw a screen into a 640x480 PPM file
//!                                 (no device needed). Background:
//!                                 AARKOS_WALLPAPER, else a test pattern.
//!                                 entry: the selected item (settings: the
//!                                 group opened); game: 1 = Save, 2 = Load,
//!                                 <slot> 0-3 chosen; perf: entry 1 = full;
//!                                 splash: the going-down splash
//!                                 (AARKOS_SPLASH, a PPM), entry 1 =
//!                                 saving the game, 2 = restarting
//!
//! The menus are pages of the pocket kit (ui::pocket, session.rs); the
//! Settings groups are a provider of its "settings" slot (settings_ui.rs).

mod audio;
mod clock;
mod cmd;
mod console;
mod display;
mod idle;
mod menu;
mod network_ui;
mod osd;
mod overlay;
mod perf;
mod power;
mod procs;
mod retroarch;
mod session;
mod settings_ui;
mod tweak_test;
mod tweaks;
mod update;
mod wifi;

use std::cell::RefCell;
use std::process::Command;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ui::draw::Canvas;
use ui::input::{self, Event, Input};
use ui::log;
use ui::pocket::page::Screen;
use ui::pocket::registry::Registry;
use ui::settings::{Apply, PerfOverlay, PowerKey, Store};

use display::Display;
use idle::{Action, Idle};
use overlay::Overlay;
use retroarch::{Game, SlotTracker, AUTO, SLOTS};
use session::{Act, SharedStore};

pub const STAGE: &str = "sysmenu";
const SUSPEND: &str = "/usr/libexec/r36s/suspend";
const LAUNCH: &str = "/run/r36s/launch";
/// Written before reboot / power off: the frontend then shows the splash
/// instead of starting Home again (a game quits first, to save its state)
const GOING_DOWN: &str = "/run/r36s/going-down";
/// The boot splash (640x480 PPM, installed by build.sh)
const SPLASH: &str = "/usr/share/r36s/splash.ppm";
/// volume / brightness step, percent
pub const STEP: i32 = 5;
/// how often to look for a power key device that was not there
const POWER_RETRY: Duration = Duration::from_secs(5);

static QUIT: AtomicBool = AtomicBool::new(false);

pub fn quitting() -> bool {
    QUIT.load(Ordering::Relaxed)
}

/// What to do once the menus are closed and tty1 continues
#[derive(Debug)]
pub enum After {
    Nothing,
    SaveState(i32),
    LoadState(i32),
    QuitGame,
    /// restart the game (RetroArch RESET)
    Reset,
    /// RetroArch's own menu over the game (Options, RetroArch settings)
    MenuToggle,
    /// RetroArch without a game (RetroArch settings over Home, C9)
    RetroArch,
    /// a plugin's program (Request::Run, over Home only): the frontend runs
    /// it, as for RetroArch
    Program(Vec<String>),
    /// a shell command (power off, reboot): the game quits first
    Run(&'static str),
}

/// An event for the daemon and its menus
pub enum Ev {
    Press(u16),
    FnUp,
    /// the power key: held 1 s (true) or a short press
    Power(bool),
    /// a line from the command FIFO
    Cmd(String),
    /// timeout or signal
    Timeout,
    /// the gamepad went away
    Gone,
}

/// The daemon's state, shared by every screen
pub struct Sys {
    pub inp: Input,
    /// shared with the Settings pages while a menu is open
    pub store: SharedStore,
    pub idle: Idle,
    pub tracker: SlotTracker,
    pub disp: Display,
    fifo: Option<cmd::Fifo>,
    /// the backlight is off (idle): the gamepad is grabbed
    screen_off: bool,
    /// a menu has the screen and the gamepad
    busy: bool,
    /// the gamepad went away: open it again
    pub gone: bool,
    /// the performance overlay over a game (perf.rs)
    perf: perf::Perf,
    /// egui and egui-pad for the menus: made once, so a menu opens without
    /// building them again
    pub gui: ui::gui::Gui,
}

/// While sleep is put off: how often to look whether the computer went
const USB_POLL_MS: i32 = 2000;
/// Below this battery level (%) a computer no longer puts sleep off: it does
/// not charge the console
const USB_MIN_BATTERY: i32 = 20;

/// A computer is using the R36S over USB (rootfs/usb-gadget): a gadget is
/// bound and its controller sees the computer. AARKOS_UDC: another directory
/// than /sys/class/udc (the QEMU tests).
fn computer_on_usb() -> bool {
    let dir = std::env::var("AARKOS_UDC").unwrap_or_else(|_| "/sys/class/udc".into());
    let Ok(dir) = std::fs::read_dir(dir) else { return false };
    dir.flatten().any(|e| {
        let s = std::fs::read_to_string(e.path().join("state")).unwrap_or_default();
        !matches!(s.trim(), "" | "not attached")
    })
}

/// Sleep has to wait: it would cut the computer off, mid-copy for the files
fn sleep_waits() -> bool {
    computer_on_usb() && ui::status::battery().is_none_or(|b| b.charging || b.percent >= USB_MIN_BATTERY)
}

impl Sys {
    /// Next event. Every press goes through the idle timer first (a press
    /// that wakes the screen is swallowed), the press that woke the device
    /// is dropped, and the idle actions run when due. `cmds`: also read the
    /// command FIFO.
    pub fn next(&mut self, timeout_ms: i32, cmds: bool) -> Ev {
        let start = Instant::now();
        loop {
            if cmds {
                if let Some(l) = self.fifo.as_mut().and_then(|f| f.line()) {
                    return Ev::Cmd(l);
                }
            }
            let now = Instant::now();
            // the performance overlay turned on: its first check in a second
            if self.perf.deadline().is_none() && self.store.borrow().values.perf_overlay != PerfOverlay::Off {
                self.perf.schedule(now, true);
            }
            let mut t: i64 = if timeout_ms < 0 {
                -1
            } else {
                (timeout_ms as i64 - start.elapsed().as_millis() as i64).max(0)
            };
            let idle_due = self.idle.next_deadline(now, &self.store.borrow().values);
            let due = [
                idle_due,
                self.disp.deadline().map(|d| d.saturating_duration_since(now)),
                self.perf.deadline().map(|d| d.saturating_duration_since(now)),
            ];
            for d in due.into_iter().flatten() {
                let d = d.as_millis() as i64 + 1;
                if t < 0 || d < t {
                    t = d;
                }
            }
            // the FIFO (when `cmds`) and the display socket wake the wait
            let fd = self.disp.wake_fd(cmds, self.fifo.as_ref().map(|f| f.fd()));
            let ev = self.inp.next_or_fd(t.min(i32::MAX as i64) as i32, fd);
            let now = Instant::now();
            self.disp.tick();
            if self.perf.due(now) {
                self.perf_tick(now);
            }
            let ev = match ev {
                Event::Gone => {
                    self.gone = true;
                    return Ev::Gone;
                }
                Event::Timeout => {
                    self.idle_tick(now);
                    let over = timeout_ms >= 0 && start.elapsed().as_millis() >= timeout_ms as u128;
                    if quitting() || over {
                        return Ev::Timeout;
                    }
                    continue;
                }
                Event::FnUp => Ev::FnUp,
                Event::Press(input::KEY_POWER) => Ev::Power(false),
                Event::Press(input::POWER_HELD) => Ev::Power(true),
                Event::Press(k) => Ev::Press(k),
            };
            let swallow = self.idle.input(now);
            self.idle_tick(now);
            if swallow {
                continue;
            }
            if matches!(ev, Ev::Power(_)) && power::waking_press() {
                log::log(STAGE, "power key: the press that woke the device, ignored");
                continue;
            }
            return ev;
        }
    }

    /// The performance overlay, once a second while it is on: drawn over a
    /// game, taken away otherwise (no game, a menu open, the screen off)
    fn perf_tick(&mut self, now: Instant) {
        let mode = self.store.borrow().values.perf_overlay;
        self.perf.schedule(now, mode != PerfOverlay::Off);
        let pid = self.disp.lessee_pid();
        let show = mode != PerfOverlay::Off
            && !self.perf.failed
            && !self.busy
            && !self.screen_off
            && self.perf.is_game(pid);
        if show {
            let s = self.perf.sampler.sample();
            if let Some(hud) = perf::draw(mode, &s) {
                match self.disp.hud(Some(hud)) {
                    Ok(()) => {
                        if !self.perf.shown {
                            log::log(STAGE, &format!("performance overlay on ({})", mode.name()));
                        }
                        self.perf.shown = true;
                    }
                    Err(e) => {
                        log::log(STAGE, &format!("performance overlay: cursor plane: {e}, off until restart"));
                        // not again every second
                        self.perf.failed = true;
                    }
                }
            }
        } else {
            self.perf_hide();
        }
    }

    /// Take the performance overlay away (a menu opens)
    fn perf_hide(&mut self) {
        if std::mem::take(&mut self.perf.shown) {
            if let Err(e) = self.disp.hud(None) {
                log::log(STAGE, &format!("performance overlay: hide: {e}"));
            }
        }
    }

    fn idle_tick(&mut self, now: Instant) {
        // a few at most (dim and screen off can be due together)
        for _ in 0..4 {
            let a = self.idle.tick(now, &self.store.borrow().values);
            let Some(a) = a else { break };
            self.idle_action(a);
        }
    }

    fn idle_action(&mut self, a: Action) {
        let b = self.store.borrow().values.brightness;
        let store = self.store.borrow();
        match a {
            Action::Dim => {
                log::log(STAGE, "idle: dim");
                store.apply_now(Apply::Brightness((b / 2).max(1)));
            }
            Action::ScreenOff => {
                log::log(STAGE, "idle: screen off");
                store.apply_now(Apply::Backlight(false));
                // the press that wakes it must not reach the game
                self.inp.grab(true);
                self.screen_off = true;
            }
            Action::Wake => {
                log::log(STAGE, "idle: wake");
                store.apply_now(Apply::Backlight(true));
                store.apply_now(Apply::Brightness(b));
                drop(store);
                if std::mem::take(&mut self.screen_off) && !self.busy {
                    self.inp.wait_released();
                    self.inp.grab(false);
                }
            }
            Action::Sleep => {
                drop(store);
                log::log(STAGE, "idle: sleep");
                self.suspend();
            }
        }
    }

    /// Suspend to RAM now (whatever is paused stays paused). With a computer
    /// on USB the screen goes off and the game pauses instead, until the
    /// computer is gone (then it suspends) or a press.
    pub fn suspend(&mut self) {
        self.disp.popup_off();
        if sleep_waits() {
            self.wait_for_usb();
        } else {
            self.suspend_now();
        }
        // waking up counts as a press: the idle timers start again
        let now = Instant::now();
        let _ = self.idle.input(now);
        self.idle_tick(now);
    }

    fn suspend_now(&self) {
        log::log(STAGE, "sleep");
        if let Err(e) = Command::new(SUSPEND).status() {
            log::log(STAGE, &format!("{SUSPEND}: {e}"));
        }
    }

    /// Sleep put off for the computer on USB: see [`Sys::suspend`]
    fn wait_for_usb(&mut self) {
        log::log(STAGE, "sleep: a computer is on USB, only the screen goes off until it is unplugged");
        // an open menu has paused tty1 and grabbed the gamepad already
        let paused = if self.busy { Vec::new() } else { procs::pause_tty1(false) };
        self.inp.grab(true);
        self.store.borrow().apply_now(Apply::Backlight(false));
        self.inp.wait_released();
        loop {
            match self.inp.next_or_fd(USB_POLL_MS, self.disp.wake_fd(false, None)) {
                Event::Timeout if quitting() => break,
                // also the display socket: a client must not hang
                Event::Timeout => self.disp.tick(),
                Event::Gone => {
                    self.gone = true;
                    break;
                }
                _ => {
                    log::log(STAGE, "sleep: a press, screen on");
                    break;
                }
            }
            if !sleep_waits() {
                self.suspend_now();
                break;
            }
        }
        // off before (idle): the wake after this turns everything back on
        if !self.screen_off {
            let b = self.store.borrow().values.brightness;
            self.store.borrow().apply_now(Apply::Backlight(true));
            self.store.borrow().apply_now(Apply::Brightness(b));
            if !self.busy {
                self.inp.wait_released();
                self.inp.grab(false);
            }
        }
        procs::resume_tty1(&paused);
    }

    /// VOLUME UP / DOWN: volume, or brightness with FN held. In lease mode
    /// with its pop-up on the cursor plane (also over the menus).
    pub fn volume_key(&mut self, k: u16) {
        let t0 = Instant::now();
        let d = if k == input::KEY_VOLUMEUP { STEP } else { -STEP };
        let bright = self.inp.fn_held();
        let (label, pct) = {
            let mut store = self.store.borrow_mut();
            if bright {
                ("Brightness", store.step_brightness(d))
            } else {
                ("Volume", store.step_volume(d))
            }
        };
        if self.disp.leases.is_some() {
            osd::popup(&mut self.disp, label, pct, t0);
        }
    }
}

/// The registry of a session: the built-in Settings groups and the plugins
/// (EASYROMS/plugins). Dropped when the menus close: the plugins' modules
/// with it.
pub fn registry(store: &SharedStore, in_game: bool) -> Rc<RefCell<Registry>> {
    let reg = Registry::new();
    reg.borrow_mut().register(Box::new(settings_ui::SystemSettings::new(store.clone(), in_game)));
    reg.borrow_mut().register(Box::new(network_ui::NetworkSettings::new(store.clone())));
    plugins::register_all(&mut reg.borrow_mut());
    reg
}

/// The first screen of a session over the borrowed screen
enum First {
    /// FN: the quick menu or the game menu
    Menu,
    Power,
    Settings,
    /// volume pop-up (the key is already applied)
    Osd,
    /// the test of new performance tweaks (tweaks.rs)
    TweakTest,
}

fn log_open(ov: &Overlay, game: &Option<Game>, tracker: &mut SlotTracker) {
    let what = match game {
        Some(g) => format!(
            "game {} pid {}, slot {}",
            g.name().as_deref().unwrap_or("?"),
            g.proc.pid,
            tracker.current(g.proc)
        ),
        None => "no game".to_string(),
    };
    log::log(STAGE, &format!("menu open ({} paused, {what})", ov.paused()));
}

/// Borrow the screen, run `first` (and whatever it leads to), give the
/// screen back and do what was chosen. `t0`: the key that opened it.
fn session(sys: &mut Sys, first: First, t0: Instant) {
    let what = if matches!(first, First::Osd) { "pop-up" } else { "menu" };
    let Some(mut ov) = Overlay::open(&sys.disp, t0, what) else { return };
    sys.inp.grab(true);
    sys.busy = true;
    // never over our menus (it comes back within a second of closing)
    sys.perf_hide();
    if sys.store.borrow_mut().reload_if_changed() {
        log::log(STAGE, "settings file changed, read again");
    }
    ov.stage("settings");
    let game = ov.game.map(Game::new);
    if !matches!(first, First::Osd) {
        log_open(&ov, &game, &mut sys.tracker);
    }

    let mut screen = first;
    let after = loop {
        match screen {
            First::Osd => match osd::run(sys, &mut ov) {
                osd::End::Done => break After::Nothing,
                osd::End::Menu => {
                    log_open(&ov, &game, &mut sys.tracker);
                    screen = First::Menu;
                }
                osd::End::Power(held) => break power::key(sys, &mut ov, held),
            },
            First::TweakTest => break tweak_test::run(sys, &mut ov),
            first => {
                let in_game = game.is_some();
                let reg = registry(&sys.store, in_game);
                let veil = if in_game { session::VEIL_GAME } else { session::VEIL_HOME };
                let root: Box<dyn Screen<Act>> = match (first, &game) {
                    (First::Menu, Some(g)) => {
                        let view = menu::GameView::new(g, sys.tracker.current(g.proc));
                        Box::new(menu::GameMenu::new(view, sys.store.clone(), reg))
                    }
                    (First::Menu, None) => Box::new(power::PowerMenu::new(sys.store.clone(), false, Some(reg))),
                    (First::Power, _) => Box::new(power::PowerMenu::new(sys.store.clone(), in_game, Some(reg))),
                    (_, _) => menu::settings_screen(&reg),
                };
                break session::run(sys, &mut ov, root, veil, in_game);
            }
        }
    };

    // the programs see the screen as they left it, then continue; commands
    // to RetroArch only from here on, while it runs
    if !sys.screen_off {
        sys.inp.wait_released();
        sys.inp.grab(false);
    }
    sys.busy = false;
    ov.close(&mut sys.disp);
    finish(sys, after, game.map(|g| g.proc));
}

/// Log a failed command to RetroArch
fn log_send(what: &str, r: std::io::Result<()>) {
    if let Err(e) = r {
        log::log(STAGE, &format!("{}: cannot send {what}: {e}", retroarch::FIFO));
    }
}

fn finish(sys: &mut Sys, after: After, game: Option<procs::Proc>) {
    match (after, game) {
        (After::Nothing, _) => log::log(STAGE, "menu closed"),
        (After::SaveState(n), Some(p)) => {
            log::log(STAGE, &format!("menu closed: save state slot {n}"));
            log_send("the save", sys.tracker.save(p, n));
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
        (After::Reset, Some(_)) => {
            log::log(STAGE, "menu closed: reset");
            // RetroArch may ask for RESET twice (as for QUIT, a "press again"
            // setting): send it twice, apart; a second reset changes nothing
            log_send("RESET", retroarch::send("RESET"));
            std::thread::sleep(Duration::from_millis(150));
            log_send("RESET", retroarch::send("RESET"));
        }
        (After::MenuToggle, Some(_)) => {
            log::log(STAGE, "menu closed: RetroArch menu");
            log_send("MENU_TOGGLE", retroarch::send("MENU_TOGGLE"));
        }
        (After::RetroArch, _) => {
            log::log(STAGE, "menu closed: RetroArch settings");
            hand_to_frontend("retroarch\n".into());
        }
        (After::Program(argv), _) => {
            log::log(STAGE, &format!("menu closed: program {}", argv.join(" ")));
            hand_to_frontend(format!("program\t{}\n", argv.join("\t")));
        }
        (After::Run(cmd), game) => {
            log::log(STAGE, &format!("menu closed: {cmd}"));
            // the frontend shows the splash instead of starting Home again
            if let Err(e) = std::fs::write(GOING_DOWN, cmd) {
                log::log(STAGE, &format!("{GOING_DOWN}: {e}"));
            }
            let msg = going_down_message(cmd);
            if game.is_none() {
                show_splash(&mut sys.disp, msg);
            }
            if let Some(p) = game {
                // the splash at once, over the game while it quits
                sys.disp.message(Some("Saving the game…"));
                sys.disp.cover();
                // RetroArch writes the auto save state, the game resumes from it
                log::log(STAGE, "quit game first");
                if retroarch::quit_and_wait(p) {
                    log::log(STAGE, "game quit");
                } else {
                    log::log(
                        STAGE,
                        &format!("RetroArch did not quit within {} s", retroarch::QUIT_TIMEOUT.as_secs()),
                    );
                    // where it is stuck, before OpenRC kills it
                    for t in p.threads() {
                        log::log(STAGE, &format!("RetroArch thread {t}"));
                    }
                }
                show_splash(&mut sys.disp, msg);
            }
            let _ = Command::new("/bin/sh").arg("-c").arg(cmd).spawn();
        }
        // game entries exist only with a game
        (_, None) => log::log(STAGE, "menu closed"),
    }
}

/// Write the launch line for the frontend and make Home exit (C9): the
/// frontend then runs it
fn hand_to_frontend(line: String) {
    match std::fs::write(LAUNCH, line) {
        Ok(()) if procs::hand_over_home() => {}
        Ok(()) => log::log(STAGE, "Home is not running"),
        Err(e) => log::log(STAGE, &format!("{LAUNCH}: {e}")),
    }
}

/// A binary PPM (P6, 8 bits) as a canvas
fn load_ppm(path: &str) -> Option<Canvas> {
    let data = std::fs::read(path).ok()?;
    // header: "P6", width, height, maxval, each after whitespace (no comments
    // in ours), then one whitespace byte and the pixels
    let mut fields = Vec::new();
    let mut i = 0;
    while fields.len() < 4 {
        while data.get(i)?.is_ascii_whitespace() {
            i += 1;
        }
        let start = i;
        while !data.get(i)?.is_ascii_whitespace() {
            i += 1;
        }
        fields.push(std::str::from_utf8(&data[start..i]).ok()?.to_string());
    }
    i += 1;
    let (w, h): (i32, i32) = (fields[1].parse().ok()?, fields[2].parse().ok()?);
    if fields[0] != "P6" || fields[3] != "255" || data.len() < i + (w * h * 3) as usize {
        return None;
    }
    let mut c = Canvas::new(w, h);
    for (p, rgb) in c.px.iter_mut().zip(data[i..].chunks_exact(3)) {
        *p = (rgb[0] as u32) << 16 | (rgb[1] as u32) << 8 | rgb[2] as u32;
    }
    Some(c)
}

/// The system is going down (reboot / power off asked)
pub fn going_down() -> bool {
    std::path::Path::new(GOING_DOWN).exists()
}

/// The boot splash, if it can be read, with `msg` under its emblem
pub fn splash(msg: Option<&str>) -> Option<Canvas> {
    let mut img = load_ppm(SPLASH)?;
    if let Some(m) = msg {
        splash_message(&mut img, m);
    }
    Some(img)
}

/// A line of the system splash (its messages: one line in SNOW under the
/// "aArkOS" of the emblem, logical y 192, as Pegasus's loading screen puts
/// its own), drawn at 2x over the splash centred: a custom splash keeps
/// its resolution
fn splash_message(img: &mut Canvas, msg: &str) {
    use ui::pocket::{art::Face, paint, parts, H, W};
    let mut layer = Canvas::transparent(W, H);
    parts::text_c(&mut layer, W / 2, 192, msg, ui::theme::SNOW, Face::Regular, Some(ui::theme::SHADOW));
    paint::present_over(&layer, img, (img.w - 2 * W) / 2, (img.h - 2 * H) / 2);
}

/// What the splash says while the system goes down after `cmd`
fn going_down_message(cmd: &str) -> &'static str {
    if cmd == "reboot" { "Restarting…" } else { "Powering off…" }
}

/// Reboot / power off without a game: show the splash at once and keep
/// tty1 paused, so Home doesn't sit frozen on screen while OpenRC stops
/// the services. Nothing is resumed or restored: the system is going down.
/// Lease mode: the lease is revoked and the splash put on the primary
/// plane; borrow mode: the splash is drawn into Home's frame. Either way
/// also in the console's framebuffer, which the kernel shows once the last
/// DRM file is closed, with tty1 in graphics mode (console.rs).
fn show_splash(disp: &mut Display, msg: &str) {
    procs::pause_tty1(disp.leases.is_none());
    disp.message(Some(msg));
    if let Err(e) = console::hold_splash(splash(Some(msg)).as_ref()) {
        log::log(STAGE, &format!("console splash: {e}"));
    }
    if disp.splash() {
        log::log(STAGE, "display: splash on screen");
        return;
    }
    let mut screen = match ui::kms::Borrowed::open() {
        Ok(s) => s,
        Err(e) => {
            log::log(STAGE, &format!("splash: no screen to draw on: {e}"));
            return;
        }
    };
    let mut c = Canvas::new(screen.w, screen.h);
    match splash(Some(msg)) {
        Some(img) => c.blit_scaled(&img, 0, 0, screen.w, screen.h),
        None => c.clear(ui::theme::NIGHT),
    }
    screen.write(&c);
}

// --- previews on a PC ----------------------------------------------------------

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

/// What is under the menus in a preview: the wallpaper (AARKOS_WALLPAPER)
/// or a test pattern
fn preview_screen() -> Canvas {
    let mut c = Canvas::new(640, 480);
    let path = std::env::var("AARKOS_WALLPAPER").unwrap_or_default();
    match ui::image::load_png(&path) {
        Ok(img) => c.blit_scaled(&img, 0, 0, 640, 480),
        Err(_) => {
            for y in 0..480 {
                for x in 0..640 {
                    c.px[(y * 640 + x) as usize] = if (x / 40 + y / 40) % 2 == 1 { 0x406080 } else { 0xc08040 };
                }
            }
        }
    }
    c
}

/// The menus' root screens of the previews: quick, game, power, keyboard,
/// settings
fn preview_root(what: &str, store: &SharedStore, reg: &Rc<RefCell<Registry>>, slot: Option<i32>) -> Option<Box<dyn Screen<Act>>> {
    let in_game = what == "game";
    Some(match what {
        "quick" => Box::new(power::PowerMenu::new(store.clone(), false, Some(reg.clone()))),
        "game" => {
            let t = menu::now_secs() - 1200;
            let slot = slot.unwrap_or(2);
            let view = menu::GameView {
                name: "Metroid Fusion".to_string(),
                system: "Game Boy Advance".to_string(),
                folder: Some("gba".into()),
                known: true,
                slots: vec![
                    menu::Slot::new(Some(t - 86_400), Some(fake_thumb(0x10))),
                    menu::Slot::new(None, None),
                    menu::Slot::new(Some(t - 3 * 86_400), None),
                    menu::Slot::new(Some(t), Some(fake_thumb(0x400000))),
                    menu::Slot::new(None, None),
                ],
                save: slot.clamp(0, SLOTS - 1),
                load: slot.clamp(AUTO, SLOTS - 1),
            };
            Box::new(menu::GameMenu::new(view, store.clone(), reg.clone()))
        }
        "power" => Box::new(power::PowerMenu::new(store.clone(), in_game, Some(reg.clone()))),
        // the on-screen keyboard (entry: the key selected), a password half typed
        "keyboard" => {
            use ui::pocket::keyboard::{InputSpec, Keyboard};
            let spec = InputSpec { title: "Wi-Fi password".into(), prompt: "Home network".into(), text: "correct horse".into(), min: 8, max: 63 };
            Box::new(Keyboard::new(spec, Box::new(|_| ui::pocket::page::Response::None)))
        }
        "settings" => menu::settings_screen(&reg),
        _ => return None,
    })
}

/// A screen into a 640x480 PPM file: quick, game, power, settings (entry:
/// the group to open), osd, perf (entry 1: full)
fn preview(path: &str, what: &str, entry: Option<usize>, slot: Option<i32>) -> std::io::Result<()> {
    use ui::pocket::page::{Key, Ui};
    use ui::pocket::parts::Status;
    use ui::pocket::sound::Sounds;
    use ui::pocket::{paint, W};

    let screen = preview_screen();
    let mut c = Canvas::new(640, 480);
    let store: SharedStore = Rc::new(RefCell::new(Store::open()));
    let in_game = what == "game";
    let reg = registry(&store, in_game);
    let root: Box<dyn Screen<Act>> = match preview_root(what, &store, &reg, slot) {
        Some(r) => r,
        None => match what {
        // the tweaks test screen over the screen: entry 0 running, 1
        // passed, 2 failed
        "tweaks" => {
            let st = match entry {
                Some(1) => tweaks::Status::Pass,
                Some(2) => tweaks::Status::Fail("memory errors".into()),
                _ => tweaks::Status::Step("Memory and CPU load".into()),
            };
            let trial = tweaks::Tweaks { ddr: 924, cpu_max: 1608, gpu_max: 600, cpu_uv: 50, logic_uv: 0 }.describe();
            let mut l = ui::pocket::canvas();
            let chip = tweaks::Chip {
                soc_c: Some(81),
                gpu_c: Some(79),
                logic_mv: Some(1150),
                cpu_mhz: Some(1416),
                gpu_mhz: Some(600),
                ram_mhz: Some(924),
            };
            tweaks::draw(&mut l, &paint::veiled_frame(&screen, session::VEIL_GAME as i32), &trial, &st, 75, &chip, tweaks::THROTTLE_C);
            paint::present(&l, &mut c);
            return c.write_ppm(path);
        }
        "splash" => {
            let mut img = std::env::var("AARKOS_SPLASH").ok().and_then(|p| load_ppm(&p)).unwrap_or(c);
            let msg = match entry {
                Some(1) => "Saving the game…",
                Some(2) => going_down_message("reboot"),
                _ => going_down_message("poweroff"),
            };
            splash_message(&mut img, msg);
            return img.write_ppm(path);
        }
        "osd" => {
            c.copy_from(&screen);
            let v = store.borrow().values.volume;
            let mut l = Canvas::transparent(W, 36);
            ui::pocket::parts::osd(&mut l, "Volume", v);
            paint::present_over(&l, &mut c, 0, 0);
            return c.write_ppm(path);
        }
        // the performance overlay over the screen, as the cursor plane
        // blends it (premultiplied colour over); entry 1 = full
        "perf" => {
            c.copy_from(&screen);
            let mode = if entry == Some(1) { PerfOverlay::Full } else { PerfOverlay::Compact };
            let sample = perf::Sample {
                cpu_mhz: Some(1512),
                cpu_load: Some(27),
                cpu_max: Some(98),
                gpu_mhz: Some(600),
                ddr_mhz: Some(786),
                temp: Some(58),
                watts: Some(2.1),
                battery: Some(76),
                charging: false,
                ram: Some((312, 981)),
                swap: Some(0),
            };
            if let Some((h, x0, y0)) = perf::draw(mode, &sample) {
                let alpha = h.alpha.as_ref().expect("a transparent canvas");
                for y in 0..h.h {
                    for x in 0..h.w {
                        let i = (y * h.w + x) as usize;
                        let o = ((y + y0) * c.w + x + x0) as usize;
                        let a = alpha[i] as u32;
                        let d = c.px[o];
                        let mix = |sh: u32| {
                            let (sv, dv) = ((h.px[i] >> sh) & 0xff, (d >> sh) & 0xff);
                            ((sv + dv * (255 - a) / 255).min(255)) << sh
                        };
                        c.px[o] = mix(16) | mix(8) | mix(0);
                    }
                }
            }
            return c.write_ppm(path);
        }
        _ => return Err(std::io::Error::other(format!("unknown screen {what}"))),
        },
    };
    let veil = if in_game { session::VEIL_GAME } else { session::VEIL_HOME };
    let mut ui: Ui<Act> = Ui::new(root, paint::veiled_frame(&screen, veil as i32), Sounds::new(false));
    if what == "settings" {
        if let Some(e) = entry {
            ui.select(e, false);
            ui.key(Key::A);
        }
    } else if let (true, Some(e)) = (in_game, entry) {
        // moved there with a key: the game menu's hints follow the tile
        if e > 0 {
            ui.select(e - 1, false);
            ui.key(Key::Right);
        } else {
            ui.select(1, false);
            ui.key(Key::Left);
        }
    } else if let Some(e) = entry {
        ui.select(e, false);
    }
    let st = Status { battery: Some((82, false)), clock: "21:47".into() };
    let mut l = ui::pocket::canvas();
    ui.draw(&mut l, &st);
    paint::present(&l, &mut c);
    c.write_ppm(path)
}

/// A menu drawn by egui into a 640x480 PPM file, after the buttons of
/// `keys` (U D L R A B X Y: the d-pad and the face buttons, < > L1 R1)
fn gui_preview(path: &str, what: &str, keys: &str) -> std::io::Result<()> {
    use ui::gui::pages::Pages;
    use ui::gui::Gui;
    use ui::pocket::page::Key;
    use ui::pocket::parts::Status;
    use ui::pocket::sound::Sounds;

    let store: SharedStore = Rc::new(RefCell::new(Store::open()));
    let in_game = what == "game";
    let reg = registry(&store, in_game);
    let root = preview_root(what, &store, &reg, None)
        .ok_or_else(|| std::io::Error::other(format!("unknown screen {what}")))?;
    let veil = if in_game { session::VEIL_GAME } else { session::VEIL_HOME };
    let back = ui::pocket::paint::veiled_frame(&preview_screen(), veil as i32);
    let mut backdrop = Canvas::new(640, 480);
    ui::pocket::paint::present(&back, &mut backdrop);
    let mut c = Canvas::new(640, 480);
    let mut gui = Gui::new(ui::gui::pages::PPP);
    gui.warm_up();
    let mut pages: Pages<Act> = Pages::new(root, Sounds::new(false));
    let st = Status { battery: Some((82, false)), clock: "21:47".into() };
    // AARKOS_GUI_TIMES: frames and time of each step, on stderr
    let times = std::env::var_os("AARKOS_GUI_TIMES").is_some();
    let settle = |gui: &mut Gui, pages: &mut Pages<Act>, c: &mut Canvas| {
        let t0 = std::time::Instant::now();
        let mut n = 0;
        for _ in 0..10 {
            c.copy_from(&backdrop);
            n += 1;
            let (again, _) = pages.frame(gui, c, &st);
            if !again {
                break;
            }
        }
        if times {
            eprintln!("{n} frames, {:.2} ms", t0.elapsed().as_secs_f64() * 1000.0);
        }
    };
    settle(&mut gui, &mut pages, &mut c);
    for k in keys.chars() {
        let code = match k {
            'U' => input::BTN_UP,
            'D' => input::BTN_DOWN,
            'L' => input::BTN_LEFT,
            'R' => input::BTN_RIGHT,
            'A' => input::BTN_A,
            'B' => input::BTN_B,
            'X' => input::BTN_X,
            'Y' => input::BTN_Y,
            '<' => input::BTN_L1,
            '>' => input::BTN_R1,
            _ => continue,
        };
        if !pages.button(&gui, code) {
            if let Some(key) = Key::from_code(code) {
                pages.key(key);
            }
        }
        settle(&mut gui, &mut pages, &mut c);
    }
    c.write_ppm(path)
}

// --- the daemon ----------------------------------------------------------------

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
    // the menu); the suspend helper is waited for by Command itself.
    while unsafe { libc::waitpid(-1, std::ptr::null_mut(), libc::WNOHANG) } > 0 {}
}

/// The gamepad, the volume keys and the power key; None when quitting.
/// The display socket is served meanwhile: a client must never hang.
fn open_input(disp: &mut Display) -> Option<Input> {
    while !quitting() {
        disp.tick();
        if let Some(mut i) = Input::open() {
            let power = i.open_power();
            log::log(
                STAGE,
                &format!(
                    "listening to \"{}\"{}{}",
                    input::GAMEPAD,
                    if i.has_volume_keys() { " and the volume keys".to_string() } else { ", no volume keys".into() },
                    if power { ", power key" } else { ", no power key yet" }
                ),
            );
            return Some(i);
        }
        // a second, or a client on the socket
        if let Some(fd) = disp.wake_fd(false, None) {
            let mut p = libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            // SAFETY: one valid pollfd.
            unsafe { libc::poll(&mut p, 1, 1000) };
        } else {
            std::thread::sleep(Duration::from_secs(1));
        }
    }
    None
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() >= 4 && args[1] == "--gui-preview" {
        if let Err(e) = gui_preview(&args[2], &args[3], args.get(4).map_or("", |s| s)) {
            eprintln!("r36s-sysmenu: gui preview: {e}");
            std::process::exit(1);
        }
        return;
    }
    if args.len() >= 4 && args[1] == "--preview" {
        let entry = args.get(4).and_then(|a| a.parse().ok());
        let slot = args.get(5).and_then(|a| a.parse().ok());
        if let Err(e) = preview(&args[2], &args[3], entry, slot) {
            eprintln!("r36s-sysmenu: preview: {e}");
            std::process::exit(1);
        }
        return;
    }

    install_signals();
    // speaker / headphones: the codec's output follows the jack
    audio::start();
    let store = Rc::new(RefCell::new(Store::open()));
    let fifo = match cmd::Fifo::open() {
        Ok(f) => Some(f),
        Err(e) => {
            log::log(STAGE, &format!("{}: {e}", cmd::FIFO));
            None
        }
    };
    // before the gamepad (which may take a while): the frontend waits for
    // the socket to get Home's lease
    let mut disp = Display::open();
    if let Some(f) = &fifo {
        disp.add_fifo(f.fd());
    }
    let Some(inp) = open_input(&mut disp) else { return };
    let mut sys = Sys {
        inp,
        store,
        idle: Idle::new(Instant::now()),
        tracker: SlotTracker::default(),
        disp,
        fifo,
        screen_off: false,
        busy: false,
        gone: false,
        perf: perf::Perf::default(),
        gui: {
            let mut g = ui::gui::Gui::new(ui::gui::pages::PPP);
            g.warm_up();
            g
        },
    };
    let mut power_tried = Instant::now();
    while !quitting() {
        reap_children();
        if sys.gone {
            match open_input(&mut sys.disp) {
                Some(i) => sys.inp = i,
                None => break,
            }
            sys.gone = false;
            sys.screen_off = false;
        }
        // look again now and then for a power key that was not there at start
        let has_power = sys.inp.has_power_key();
        if !has_power && power_tried.elapsed() >= POWER_RETRY {
            power_tried = Instant::now();
            if sys.inp.open_power() {
                log::log(STAGE, "power key found");
            }
        }
        let timeout = if has_power { -1 } else { POWER_RETRY.as_millis() as i32 };
        match sys.next(timeout, true) {
            Ev::FnUp if !sys.inp.fn_used() => session(&mut sys, First::Menu, Instant::now()),
            Ev::Press(k @ (input::KEY_VOLUMEUP | input::KEY_VOLUMEDOWN)) => {
                let t0 = Instant::now();
                sys.volume_key(k);
                // lease mode: the pop-up is already on the cursor plane
                if sys.disp.leases.is_none() {
                    session(&mut sys, First::Osd, t0);
                }
            }
            Ev::Power(held) => {
                if held || sys.store.borrow().values.power_key == PowerKey::Menu {
                    session(&mut sys, First::Power, Instant::now());
                } else {
                    sys.suspend();
                }
            }
            Ev::Cmd(c) => match c.as_str() {
                "settings" => session(&mut sys, First::Settings, Instant::now()),
                "power" => session(&mut sys, First::Power, Instant::now()),
                // the frontend runs the test of new tweaks (rootfs/tweak-test)
                "tweak-test" => session(&mut sys, First::TweakTest, Instant::now()),
                // r36s-settings set (the launcher's Settings, scripts): the
                // value goes through the settings in memory, applied and saved
                set if set.starts_with("set ") => {
                    let (key, value) = set[4..].split_once(' ').unwrap_or((&set[4..], ""));
                    let new = sys.store.borrow().values.with(key, value.trim());
                    match new {
                        Some(new) => {
                            sys.store.borrow_mut().update(|s| *s = new);
                            log::log(STAGE, &format!("setting {key} = {}", value.trim()));
                            if key == "perf_overlay" {
                                sys.perf_tick(Instant::now());
                            }
                        }
                        None => log::log(STAGE, &format!("setting {key}: \"{}\" refused", value.trim())),
                    }
                }
                "" => {}
                other => log::log(STAGE, &format!("{}: unknown command \"{other}\"", cmd::FIFO)),
            },
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::load_ppm;

    #[test]
    fn ppm_whose_first_pixel_byte_is_whitespace() {
        // NIGHT starts with 10 = '\n': only one whitespace byte follows maxval
        let path = std::env::temp_dir().join("aarkos-test.ppm");
        let mut data = b"P6\n2 1\n255\n".to_vec();
        data.extend_from_slice(&[10, 20, 50, 255, 0, 128]);
        std::fs::write(&path, data).unwrap();
        let c = load_ppm(path.to_str().unwrap()).unwrap();
        assert_eq!((c.w, c.h), (2, 1));
        assert_eq!(c.px, vec![0x0a1432, 0xff0080]);
    }
}
