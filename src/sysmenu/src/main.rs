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
//!   r36s-sysmenu                  daemon (r36s-sysmenu service)
//!   r36s-sysmenu --preview <ppm>  draw the menu over a test pattern into a
//!                                 640x480 PPM file (no device needed;
//!                                 AARKOS_FONTS = folder of the DejaVu fonts)

mod procs;

use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};

use ui::draw::Canvas;
use ui::font::{Font, BOLD, REGULAR};
use ui::input::{self, Event, Input};
use ui::kms::Borrowed;
use ui::{bmp, log, palette as pal, settings, status};

const STAGE: &str = "sysmenu";
const SUSPEND: &str = "/usr/libexec/r36s/suspend";
const SHOT_DIR: &str = "/roms/screenshots";
/// volume / brightness step, percent
const STEP: i32 = 5;

static QUIT: AtomicBool = AtomicBool::new(false);

fn quitting() -> bool {
    QUIT.load(Ordering::Relaxed)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Item {
    Resume,
    Volume,
    Brightness,
    Profile,
    Screenshot,
    QuitGame,
    Sleep,
    Restart,
    PowerOff,
    Recovery,
}

const ITEMS: [Item; 10] = [
    Item::Resume,
    Item::Volume,
    Item::Brightness,
    Item::Profile,
    Item::Screenshot,
    Item::QuitGame,
    Item::Sleep,
    Item::Restart,
    Item::PowerOff,
    Item::Recovery,
];

impl Item {
    fn label(self) -> &'static str {
        match self {
            Item::Resume => "Resume",
            Item::Volume => "Volume",
            Item::Brightness => "Brightness",
            Item::Profile => "Performance",
            Item::Screenshot => "Screenshot",
            Item::QuitGame => "Quit game",
            Item::Sleep => "Sleep",
            Item::Restart => "Restart",
            Item::PowerOff => "Power off",
            Item::Recovery => "Reboot to recovery",
        }
    }

    /// Asks for a second A before acting
    fn confirms(self) -> bool {
        matches!(self, Item::QuitGame | Item::Restart | Item::PowerOff | Item::Recovery)
    }
}

const PROFILE_NAMES: [&str; 3] = ["Power saving", "Balanced", "Performance"];

struct Fonts {
    title: Font,
    item: Font,
    small: Font,
}

impl Fonts {
    fn load() -> std::io::Result<Fonts> {
        let regular = ui::font::load_file(REGULAR)?;
        let bold = ui::font::load_file(BOLD)?;
        Ok(Fonts {
            title: Font::new(&bold, 24.0)?,
            item: Font::new(&regular, 20.0)?,
            small: Font::new(&regular, 15.0)?,
        })
    }
}

struct Menu {
    items: Vec<Item>,
    sel: usize,
    values: settings::Values,
    /// item waiting for a second A
    confirm: Option<Item>,
    /// message in the footer, with its colour
    note: Option<(String, u32)>,
}

impl Menu {
    fn new(game: bool) -> Menu {
        Menu {
            items: ITEMS.iter().copied().filter(|&i| i != Item::QuitGame || game).collect(),
            sel: 0,
            values: settings::list(),
            confirm: None,
            note: None,
        }
    }
}

fn slider(c: &mut Canvas, f: &mut Font, x: i32, y: i32, w: i32, pct: Option<i32>) {
    c.rrect(x, y + 9, w, 8, 4, pal::TRACK);
    if let Some(p) = pct.filter(|&p| p > 0) {
        c.rrect(x, y + 9, w * p.min(100) / 100, 8, 4, pal::ACCENT);
    }
    let v = pct.map_or("--".to_string(), |p| format!("{p}%"));
    c.text_right(f, x + w + 62, y, pal::TEXT, &v);
}

fn draw(c: &mut Canvas, bg: &Canvas, m: &Menu, f: &mut Fonts) {
    const PW: i32 = 480;
    const ROW: i32 = 31;
    let ph = 58 + m.items.len() as i32 * ROW + 56;
    let (px, py) = ((c.w - PW) / 2, (c.h - ph) / 2);

    c.px.copy_from_slice(&bg.px);
    c.rrect(px - 1, py - 1, PW + 2, ph + 2, 13, pal::BORDER);
    c.rrect(px, py, PW, ph, 12, pal::PANEL);

    // header: title, battery, clock
    c.text(&mut f.title, px + 20, py + 14, pal::TITLE, "aArkOS");
    let clock = status::clock();
    let mut x = px + PW - 20;
    c.text_right(&mut f.item, x, py + 17, pal::TEXT, &clock);
    x -= f.item.width(&clock) + 20;
    if let Some(b) = status::battery() {
        let pct = format!("{}%", b.percent);
        let low = b.percent <= 15 && !b.charging;
        c.text_right(&mut f.item, x, py + 17, if low { pal::BAD } else { pal::TEXT }, &pct);
        let bx = x - f.item.width(&pct) - 38;
        c.rrect(bx, py + 21, 28, 15, 3, pal::DIM);
        c.rrect(bx + 2, py + 23, 24, 11, 2, pal::PANEL);
        c.fill(bx + 28, py + 25, 3, 7, pal::DIM);
        if b.percent > 0 {
            let col = if b.charging { pal::TITLE } else if low { pal::BAD } else { pal::TEXT };
            c.fill(bx + 3, py + 24, 22 * b.percent.min(100) / 100, 9, col);
        }
    }
    c.fill(px + 16, py + 50, PW - 32, 1, pal::RULE);

    // items
    let mut y = py + 58;
    for (i, &it) in m.items.iter().enumerate() {
        let selected = i == m.sel;
        if selected {
            c.rrect(px + 10, y, PW - 20, ROW - 2, 7, pal::SEL);
        }
        let (label, col) = if selected && m.confirm == Some(it) {
            (format!("{}? Press A again", it.label()), pal::WARN)
        } else {
            (it.label().to_string(), pal::TEXT)
        };
        c.text(&mut f.item, px + 24, y + 3, col, &label);
        match it {
            Item::Volume => slider(c, &mut f.item, px + PW - 262, y + 2, 170, m.values.volume),
            Item::Brightness => {
                slider(c, &mut f.item, px + PW - 262, y + 2, 170, m.values.brightness)
            }
            Item::Profile => {
                let v = format!("<  {}  >", PROFILE_NAMES[m.values.profile]);
                c.text_right(&mut f.item, px + PW - 30, y + 3, if selected { pal::TEXT } else { pal::DIM }, &v);
            }
            _ => {}
        }
        if selected {
            c.fill(px + 10, y + 6, 3, ROW - 14, pal::ACCENT);
        }
        y += ROW;
    }

    // footer: status or message, buttons
    c.fill(px + 16, py + ph - 52, PW - 32, 1, pal::RULE);
    let (text, col) = match &m.note {
        Some((t, col)) => (t.clone(), *col),
        None => (status::line(), pal::DIM),
    };
    c.text_centre(&mut f.small, px + PW / 2, py + ph - 45, col, &text);
    c.text_centre(
        &mut f.small,
        px + PW / 2,
        py + ph - 25,
        pal::DIM,
        "A: select    B / FN: close    Left / Right: change",
    );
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
    QuitGame,
    Run(&'static str),
}

fn run_menu(inp: &mut Input, fonts: &mut Fonts) {
    let paused = procs::pause_tty1();
    let mut screen = match Borrowed::open() {
        Ok(s) => s,
        Err(e) => {
            log::log(STAGE, &format!("no screen to draw on: {e}"));
            procs::resume(&paused);
            return;
        }
    };
    let orig = screen.read();
    let bg = Canvas::dimmed(&orig);
    let mut canvas = Canvas::new(screen.w, screen.h);
    inp.grab(true);
    let game = procs::find_game(&paused);
    let mut m = Menu::new(!game.is_empty());
    log::log(STAGE, &format!("menu open ({} paused, {} game)", paused.len(), game.len()));

    let mut after = After::Nothing;
    let mut done = false;
    while !done && !quitting() {
        draw(&mut canvas, &bg, &m, fonts);
        screen.write(&canvas);
        // refresh the clock and the status line now and then
        let ev = inp.next(5000);
        let key = match ev {
            Event::Gone => break,
            Event::Timeout => continue,
            Event::FnUp => {
                // FN alone (not used with VOLUME) closes the menu
                done = !inp.fn_used();
                continue;
            }
            Event::Press(k) => k,
        };
        let it = m.items[m.sel];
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
                    m.values.brightness = settings::step("brightness", d);
                } else {
                    m.values.volume = settings::step("volume", d);
                }
            }
            input::BTN_LEFT | input::BTN_RIGHT => {
                let d = if key == input::BTN_RIGHT { 1 } else { -1 };
                match it {
                    Item::Volume => m.values.volume = settings::step("volume", d * STEP),
                    Item::Brightness => m.values.brightness = settings::step("brightness", d * STEP),
                    Item::Profile => {
                        let p = m.values.profile as i32 + d;
                        if (0..3).contains(&p) && settings::set("profile", settings::PROFILES[p as usize]) {
                            m.values.profile = p as usize;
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
                    Item::Resume => done = true,
                    Item::Screenshot => {
                        m.note = Some(match screenshot(&orig) {
                            Ok(name) => (format!("Saved screenshots/{name}"), pal::ACCENT),
                            Err(_) => ("Screenshot failed (is the games card mounted?)".into(), pal::BAD),
                        })
                    }
                    Item::Sleep => suspend_now(),
                    Item::QuitGame => {
                        after = After::QuitGame;
                        done = true;
                    }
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

    // the game sees the screen as it left it, then continues (or quits)
    inp.wait_released();
    inp.grab(false);
    screen.write(&orig);
    drop(screen);
    procs::resume(&paused);
    match after {
        After::Nothing => log::log(STAGE, "menu closed"),
        After::QuitGame => {
            log::log(STAGE, "menu closed: quit game");
            procs::quit_game(&game);
        }
        After::Run(cmd) => {
            log::log(STAGE, &format!("menu closed: {cmd}"));
            let _ = Command::new("/bin/sh").arg("-c").arg(cmd).spawn();
        }
    }
}

fn preview(path: &str) -> std::io::Result<()> {
    let mut fonts = Fonts::load()?;
    let mut bg = Canvas::new(640, 480);
    for y in 0..480 {
        for x in 0..640 {
            bg.px[(y * 640 + x) as usize] = if (x / 40 + y / 40) % 2 == 1 { 0x406080 } else { 0xc08040 };
        }
    }
    let bg = Canvas::dimmed(&bg);
    let mut m = Menu {
        items: ITEMS.to_vec(),
        sel: 1,
        values: settings::Values { volume: Some(60), brightness: Some(80), profile: 1 },
        confirm: None,
        note: None,
    };
    m.sel = 1;
    let mut c = Canvas::new(640, 480);
    draw(&mut c, &bg, &m, &mut fonts);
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
    if args.len() == 3 && args[1] == "--preview" {
        if let Err(e) = preview(&args[2]) {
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
            Event::FnUp if !i.fn_used() => run_menu(i, &mut fonts),
            Event::Press(k) if k == input::KEY_VOLUMEUP || k == input::KEY_VOLUMEDOWN => {
                let d = if k == input::KEY_VOLUMEUP { STEP } else { -STEP };
                settings::step(if i.fn_held() { "brightness" } else { "volume" }, d);
            }
            _ => {}
        }
    }
}
