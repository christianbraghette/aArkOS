// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Christian Braghette
//! r36s-sysmenu: the aArkOS system menu daemon, drawn over whatever is on
//! screen (docs/plan-phase2.md, docs/plan-phase3.md).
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
//!   r36s-sysmenu --preview <ppm> <quick|game|power|osd|perf> [<entry> [<slot>]]
//!                                 draw a screen into a 640x480 PPM file
//!                                 (no device needed). Background:
//!                                 AARKOS_WALLPAPER, else a test pattern;
//!                                 AARKOS_FONT=smooth: DejaVu (AARKOS_FONTS
//!                                 = their folder), else the pixel font.
//!                                 game: entry 3 = Save (default), 4 = Load,
//!                                 <slot> 0-3 chosen; perf: entry 1 = full

mod audio;
mod clock;
mod cmd;
mod console;
mod display;
mod idle;
mod menu;
mod osd;
mod overlay;
mod perf;
mod power;
mod procs;
mod retroarch;
mod settings_ui;
mod tweak_test;
mod tweaks;

use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ui::draw::Canvas;
use ui::input::{self, Event, Input};
use ui::settings::{Apply, FontStyle, PerfOverlay, PowerKey, Settings, Store};
use ui::style::Style;
use ui::{log, widgets};

use display::Display;
use idle::{Action, Idle};
use overlay::Overlay;
use retroarch::{Game, SlotTracker, AUTO, SLOTS};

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
    pub store: Store,
    pub style: Style,
    pub idle: Idle,
    pub tracker: SlotTracker,
    pub wallpaper: Option<Canvas>,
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
            if self.perf.deadline().is_none() && self.store.values.perf_overlay != PerfOverlay::Off {
                self.perf.schedule(now, true);
            }
            let mut t: i64 = if timeout_ms < 0 {
                -1
            } else {
                (timeout_ms as i64 - start.elapsed().as_millis() as i64).max(0)
            };
            let due = [
                self.idle.next_deadline(now, &self.store.values),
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
        let mode = self.store.values.perf_overlay;
        self.perf.schedule(now, mode != PerfOverlay::Off);
        let pid = self.disp.lessee_pid();
        let show = mode != PerfOverlay::Off
            && !self.perf.failed
            && !self.busy
            && !self.screen_off
            && self.perf.is_game(pid);
        if show {
            let s = self.perf.sampler.sample();
            if let Some(hud) = perf::draw(&mut self.style, mode, &s) {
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
            let Some(a) = self.idle.tick(now, &self.store.values) else { break };
            self.idle_action(a);
        }
    }

    fn idle_action(&mut self, a: Action) {
        let b = self.store.values.brightness;
        match a {
            Action::Dim => {
                log::log(STAGE, "idle: dim");
                self.store.apply_now(Apply::Brightness((b / 2).max(1)));
            }
            Action::ScreenOff => {
                log::log(STAGE, "idle: screen off");
                self.store.apply_now(Apply::Backlight(false));
                // the press that wakes it must not reach the game
                self.inp.grab(true);
                self.screen_off = true;
            }
            Action::Wake => {
                log::log(STAGE, "idle: wake");
                self.store.apply_now(Apply::Backlight(true));
                self.store.apply_now(Apply::Brightness(b));
                if std::mem::take(&mut self.screen_off) && !self.busy {
                    self.inp.wait_released();
                    self.inp.grab(false);
                }
            }
            Action::Sleep => {
                log::log(STAGE, "idle: sleep");
                self.suspend();
            }
        }
    }

    /// Suspend to RAM now (whatever is paused stays paused)
    pub fn suspend(&mut self) {
        log::log(STAGE, "sleep");
        self.disp.popup_off();
        if let Err(e) = Command::new(SUSPEND).status() {
            log::log(STAGE, &format!("{SUSPEND}: {e}"));
        }
        // waking up counts as a press: the idle timers start again
        let now = Instant::now();
        let _ = self.idle.input(now);
        self.idle_tick(now);
    }

    /// VOLUME UP / DOWN: volume, or brightness with FN held. In lease mode
    /// with its pop-up on the cursor plane (also over the menus).
    pub fn volume_key(&mut self, k: u16) {
        let t0 = Instant::now();
        let d = if k == input::KEY_VOLUMEUP { STEP } else { -STEP };
        let bright = self.inp.fn_held();
        if bright {
            self.store.step_brightness(d);
        } else {
            self.store.step_volume(d);
        }
        if self.disp.leases.is_some() {
            let v = &self.store.values;
            let (label, pct) = if bright { ("Brightness", v.brightness) } else { ("Volume", v.volume) };
            osd::popup(&mut self.disp, &mut self.style, label, pct, t0);
        }
    }

    /// The typefaces of the font setting (it may have changed in the file)
    fn ensure_style(&mut self) {
        if self.style.font == self.store.values.font {
            return;
        }
        match Style::load(self.store.values.font) {
            Ok(s) => self.style = s,
            Err(e) => log::log(STAGE, &format!("cannot load the {} font: {e}", self.store.values.font.name())),
        }
    }
}

/// Settings (agent C's screens) over the borrowed screen; None: back to
/// the menu below
pub fn settings(sys: &mut Sys, ov: &mut Overlay, in_game: bool) -> Option<After> {
    // Settings covers the whole screen: an opaque canvas
    let mut canvas = Canvas::new(ov.w, ov.h);
    let disp = &mut sys.disp;
    let mut present = |c: &Canvas| ov.show(disp, c);
    let exit = {
        let mut ctx = settings_ui::Ctx {
            canvas: &mut canvas,
            present: &mut present,
            inp: &mut sys.inp,
            style: &mut sys.style,
            store: &mut sys.store,
            wallpaper: sys.wallpaper.as_ref(),
            in_game,
        };
        settings_ui::run(&mut ctx)
    };
    // presses in Settings did not go through Sys::next
    let _ = sys.idle.input(Instant::now());
    match exit {
        settings_ui::Exit::Back => None,
        settings_ui::Exit::RetroArchSettings => Some(if in_game { After::MenuToggle } else { After::RetroArch }),
        settings_ui::Exit::Restart => Some(After::Run("reboot")),
        settings_ui::Exit::Quit => {
            if !quitting() {
                sys.gone = true;
            }
            Some(After::Nothing)
        }
    }
}

/// The first screen of a session over the borrowed screen
enum Screen {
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
fn session(sys: &mut Sys, first: Screen, t0: Instant) {
    let what = if matches!(first, Screen::Osd) { "pop-up" } else { "menu" };
    let Some(mut ov) = Overlay::open(&sys.disp, t0, what) else { return };
    sys.inp.grab(true);
    sys.busy = true;
    // never over our menus (it comes back within a second of closing)
    sys.perf_hide();
    if sys.store.reload_if_changed() {
        log::log(STAGE, "settings file changed, read again");
    }
    sys.ensure_style();
    ov.stage("settings");
    let font = sys.store.values.font;
    let game = ov.game.map(Game::new);
    if !matches!(first, Screen::Osd) {
        log_open(&ov, &game, &mut sys.tracker);
    }

    let mut screen = first;
    let after = loop {
        match screen {
            Screen::Osd => match osd::run(sys, &mut ov) {
                osd::End::Done => break After::Nothing,
                osd::End::Menu => {
                    log_open(&ov, &game, &mut sys.tracker);
                    screen = Screen::Menu;
                }
                osd::End::Power(held) => break power::key(sys, &mut ov, held).unwrap_or(After::Nothing),
            },
            Screen::Menu => break menu::run(sys, &mut ov, game.as_ref()),
            Screen::Power => break power::run(sys, &mut ov).unwrap_or(After::Nothing),
            Screen::Settings => break settings(sys, &mut ov, game.is_some()).unwrap_or(After::Nothing),
            Screen::TweakTest => break tweak_test::run(sys, &mut ov),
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
    if sys.store.values.font != font {
        log::log(STAGE, "font changed: Home reloads it");
        procs::signal_home(libc::SIGUSR1);
    }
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
            match std::fs::write(LAUNCH, "retroarch\n") {
                Ok(()) if procs::signal_home(libc::SIGUSR2) => {}
                Ok(()) => log::log(STAGE, "Home is not running"),
                Err(e) => log::log(STAGE, &format!("{LAUNCH}: {e}")),
            }
        }
        (After::Run(cmd), game) => {
            log::log(STAGE, &format!("menu closed: {cmd}"));
            // the frontend shows the splash instead of starting Home again
            if let Err(e) = std::fs::write(GOING_DOWN, cmd) {
                log::log(STAGE, &format!("{GOING_DOWN}: {e}"));
            }
            if game.is_none() {
                show_splash(&mut sys.disp);
            }
            if let Some(p) = game {
                // the splash at once, over the game while it quits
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
                show_splash(&mut sys.disp);
            }
            let _ = Command::new("/bin/sh").arg("-c").arg(cmd).spawn();
        }
        // game entries exist only with a game
        (_, None) => log::log(STAGE, "menu closed"),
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

/// The boot splash, if it can be read
pub fn splash() -> Option<Canvas> {
    load_ppm(SPLASH)
}

/// Reboot / power off without a game: show the splash at once and keep
/// tty1 paused, so Home doesn't sit frozen on screen while OpenRC stops
/// the services. Nothing is resumed or restored: the system is going down.
/// Lease mode: the lease is revoked and the splash put on the primary
/// plane; borrow mode: the splash is drawn into Home's frame. Either way
/// also in the console's framebuffer, which the kernel shows once the last
/// DRM file is closed, with tty1 in graphics mode (console.rs).
fn show_splash(disp: &mut Display) {
    procs::pause_tty1(disp.leases.is_none());
    if let Err(e) = console::hold_splash(splash().as_ref()) {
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
    match splash() {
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

fn preview(path: &str, what: &str, entry: Option<usize>, slot: Option<i32>) -> std::io::Result<()> {
    let font = match std::env::var("AARKOS_FONT").as_deref() {
        Ok("smooth") => FontStyle::Smooth,
        _ => FontStyle::Pixel,
    };
    let mut s = Style::load(font)?;
    let screen = widgets::load_wallpaper(640, 480).unwrap_or_else(|| {
        let mut c = Canvas::new(640, 480);
        for y in 0..480 {
            for x in 0..640 {
                c.px[(y * 640 + x) as usize] = if (x / 40 + y / 40) % 2 == 1 { 0x406080 } else { 0xc08040 };
            }
        }
        c
    });
    let values = Settings::default();
    let mut c = Canvas::new(640, 480);
    let veiled = |a: u32| {
        let mut b = screen.clone();
        widgets::veil(&mut b, a);
        b
    };
    match what {
        "quick" | "game" => {
            let view = (what == "game").then(|| {
                let t = menu::now_secs() - 1200;
                let slot = slot.unwrap_or(2);
                menu::GameView {
                    name: "Metroid Fusion".to_string(),
                    system: "Game Boy Advance".to_string(),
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
                }
            });
            let mut m = menu::Menu::new(view);
            if m.game.is_some() {
                m.sel = entry.unwrap_or(3);
            } else if let Some(e) = entry {
                m.sel = e;
            }
            m.sel = m.sel.min(m.items.len() - 1);
            let veil = if m.game.is_some() { menu::VEIL_GAME } else { menu::VEIL_QUICK };
            menu::draw(&mut c, &mut s, &veiled(veil), &mut m, &values);
        }
        "power" => power::draw(&mut c, &mut s, &veiled(power::VEIL), entry.unwrap_or(0)),
        "osd" => {
            c.copy_from(&screen);
            widgets::osd(&mut c, &mut s, "Volume", values.volume);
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
                gpu_mhz: Some(520),
                ddr_mhz: Some(528),
                temp: Some(58),
                watts: Some(2.1),
                battery: Some(76),
                charging: false,
                ram: Some((312, 981)),
                swap: Some(0),
            };
            if let Some((h, x0, y0)) = perf::draw(&mut s, mode, &sample) {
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
        }
        _ => return Err(std::io::Error::other(format!("unknown screen {what}"))),
    }
    c.write_ppm(path)
}

// --- the daemon ----------------------------------------------------------------

extern "C" fn on_signal(_: libc::c_int) {
    QUIT.store(true, Ordering::Relaxed);
    // Settings runs its own input loop: tell it to stop too
    settings_ui::STOP.store(true, Ordering::Relaxed);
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
    let store = Store::open();
    let style = match Style::load(store.values.font) {
        Ok(s) => s,
        Err(e) => {
            log::log(STAGE, &format!("cannot load the fonts: {e}"));
            std::process::exit(1);
        }
    };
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
        style,
        idle: Idle::new(Instant::now()),
        tracker: SlotTracker::default(),
        wallpaper: widgets::load_wallpaper(640, 480),
        disp,
        fifo,
        screen_off: false,
        busy: false,
        gone: false,
        perf: perf::Perf::default(),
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
            Ev::FnUp if !sys.inp.fn_used() => session(&mut sys, Screen::Menu, Instant::now()),
            Ev::Press(k @ (input::KEY_VOLUMEUP | input::KEY_VOLUMEDOWN)) => {
                let t0 = Instant::now();
                sys.volume_key(k);
                // lease mode: the pop-up is already on the cursor plane
                if sys.disp.leases.is_none() {
                    session(&mut sys, Screen::Osd, t0);
                }
            }
            Ev::Power(held) => {
                if held || sys.store.values.power_key == PowerKey::Menu {
                    session(&mut sys, Screen::Power, Instant::now());
                } else {
                    sys.suspend();
                }
            }
            Ev::Cmd(c) => match c.as_str() {
                "settings" => session(&mut sys, Screen::Settings, Instant::now()),
                "power" => session(&mut sys, Screen::Power, Instant::now()),
                // the frontend runs the test of new tweaks (rootfs/tweak-test)
                "tweak-test" => session(&mut sys, Screen::TweakTest, Instant::now()),
                // r36s-settings set (the launcher's Settings, scripts): the
                // value goes through the settings in memory, applied and saved
                set if set.starts_with("set ") => {
                    let (key, value) = set[4..].split_once(' ').unwrap_or((&set[4..], ""));
                    match sys.store.values.with(key, value.trim()) {
                        Some(new) => {
                            sys.store.update(|s| *s = new);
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
