// SPDX-License-Identifier: GPL-3.0-or-later
//! Mockups of the aArkOS screens (design reference, not shipped), drawn with
//! the real widgets (ui::widgets) and theme (ui::theme):
//!
//!   cargo run --release -p ui --example mockups -- <wallpaper.png> <out dir>
//!
//! Writes <out dir>/NN-<screen>.ppm. MOCK_FONT=pixel: the RGUI pixel font,
//! otherwise DejaVu (AARKOS_FONTS = folder of the DejaVu fonts).

use ui::draw::Canvas;
use ui::image::load_png;
use ui::settings::FontStyle;
use ui::status::Battery;
use ui::style::Style;
use ui::theme::*;
use ui::widgets::{self as w, Value};

const W: i32 = 640;
const H: i32 = 480;

fn header(c: &mut Canvas, s: &mut Style, t: &str) {
    w::header_with(c, s, t, Some(Battery { percent: 82, charging: false }), "21:47");
}

/// A full-width list row at `y`
fn row(c: &mut Canvas, s: &mut Style, y: i32, label: &str, v: Value, sel: bool) {
    w::row(c, s, 12, y, W - 24, w::ROW, label, v, sel);
}

/// A fake game frame (pixel platformer) behind the overlays
fn game_frame() -> Canvas {
    let mut g = Canvas::new(W, H);
    for y in 0..H {
        let t = (y * 255 / H) as u32;
        g.fill(0, y, W, 1, (0x5c + t / 6) << 16 | (0x94 + t / 8) << 8 | 0xfc);
    }
    g.fill(0, 400, W, 80, 0xc84c0c);
    for x in (0..W).step_by(32) {
        g.fill(x, 400, 30, 6, 0x80d010);
    }
    for (bx, by) in [(200, 280), (232, 280), (264, 280), (420, 220)] {
        g.fill(bx, by, 30, 30, 0xfc9838);
        g.fill(bx + 4, by + 4, 22, 22, 0xc84c0c);
    }
    g.fill(120, 352, 28, 48, 0xd82800);
    g.fill(116, 340, 36, 14, 0xfcfcfc);
    g.fill(500, 330, 70, 70, 0x00a800);
    g.fill(492, 320, 86, 16, 0x00a800);
    g
}

fn home(bg: &Canvas, s: &mut Style) -> Canvas {
    let mut c = bg.clone();
    header(&mut c, s, "aArkOS");
    let rows = [
        ("Recently played", ""),
        ("Game Boy Advance", "12"),
        ("Super Nintendo", "48"),
        ("Mega Drive", "7"),
        ("PlayStation", "3"),
    ];
    let mut y = w::TOP;
    for (i, (l, r)) in rows.iter().enumerate() {
        let v = if r.is_empty() { Value::Arrow } else { Value::TextArrow(r) };
        row(&mut c, s, y, l, v, i == 1);
        y += w::ROW_STEP;
    }
    y += 12;
    w::separator(&mut c, 28, y - 8, W - 56);
    row(&mut c, s, y, "Settings", Value::Arrow, false);
    w::footer(&mut c, s, "5 systems", LAVENDER, &[("A", "open")]);
    c
}

fn home_system(bg: &Canvas, s: &mut Style) -> Canvas {
    let mut c = bg.clone();
    header(&mut c, s, "Game Boy Advance");
    let rows = [
        ("RPG", "folder"),
        ("Advance Wars", ""),
        ("Golden Sun", ""),
        ("Metroid Fusion", "resume"),
        ("Pokemon - Emerald Version", ""),
        ("Wario Land 4", ""),
    ];
    let mut y = w::TOP;
    for (i, (l, r)) in rows.iter().enumerate() {
        let sel = i == 3;
        row(&mut c, s, y, l, if *r == "folder" { Value::Arrow } else { Value::None }, sel);
        if *r == "resume" {
            c.rrect(W - 46, y + 11, 10, 10, 5, if sel { NIGHT } else { PINK });
        }
        y += w::ROW_STEP;
    }
    w::footer(&mut c, s, "4 / 12", LAVENDER, &[("A", "resume"), ("B", "back")]);
    c
}

/// FN outside a game: quick sliders, Settings, Power
fn quick_menu(bg: &Canvas, s: &mut Style) -> Canvas {
    let mut c = home(bg, s);
    w::veil(&mut c, 210);
    let (pw, ph) = (380, 276);
    let (px, py) = ((W - pw) / 2, (H - ph) / 2);
    w::panel(&mut c, px, py, pw, ph, 16);
    w::title(&mut c, s, W / 2, py + 16, "Menu");
    let (rx, rw) = (px + 12, pw - 24);
    let mut y = py + 54;
    w::row(&mut c, s, rx, y, rw, w::PILL, "Brightness", Value::Slider(80), true);
    y += 38;
    w::row(&mut c, s, rx, y, rw, w::PILL, "Volume", Value::Slider(60), false);
    y += 42;
    w::separator(&mut c, px + 24, y - 4, pw - 48);
    w::row(&mut c, s, rx, y + 2, rw, w::PILL, "Settings", Value::Arrow, false);
    y += 38;
    w::row(&mut c, s, rx, y + 2, rw, w::PILL, "Power", Value::Arrow, false);
    // hints inside the panel: Home's own footer stays under the veil
    w::hints_c(&mut c, s, W / 2, py + ph - 36, &[("<>", "change"), ("A", "open"), ("B", "close")]);
    c
}

/// FN in a game: the quick sliders on top, the game entries, then
/// Settings / Power / Quit; the save slot preview on the right
fn game_menu(s: &mut Style) -> Canvas {
    let mut c = game_frame();
    w::veil(&mut c, 200);
    let tw = s.title.width("Metroid Fusion");
    w::title(&mut c, s, 20 + tw / 2, 16, "Metroid Fusion");
    w::text_r(&mut c, &mut *s.small, W - 20, 20, LAVENDER, "Game Boy Advance");
    c.fill(16, w::HEADER_RULE, W - 32, 2, PURPLE);
    let (lx, lw) = (12, 272);
    let mut y = 60;
    w::row(&mut c, s, lx, y, lw, w::PILL, "Brightness", Value::Slider(80), false);
    y += 36;
    w::row(&mut c, s, lx, y, lw, w::PILL, "Volume", Value::Slider(60), false);
    y += 42;
    w::separator(&mut c, lx + 12, y - 5, lw - 24);
    for (i, it) in ["Continue", "Save", "Load", "Options"].iter().enumerate() {
        w::row(&mut c, s, lx, y, lw, w::PILL, it, Value::None, i == 1);
        y += 36;
    }
    y += 6;
    w::separator(&mut c, lx + 12, y - 5, lw - 24);
    w::row(&mut c, s, lx, y, lw, w::PILL, "Settings", Value::Arrow, false);
    y += 36;
    w::row(&mut c, s, lx, y, lw, w::PILL, "Power", Value::Arrow, false);
    y += 36;
    w::row(&mut c, s, lx, y, lw, w::PILL, "Quit game", Value::None, false);
    // slot preview (right), shown on Save / Load
    let (px, py, pw, ph) = (300, 62, 320, 240);
    c.rrect(px - 3, py - 3, pw + 6, ph + 6, 6, PURPLE);
    c.blit_scaled(&game_frame(), px, py, pw, ph);
    let dots = 4;
    let dx = px + pw / 2 - (dots * 22) / 2;
    for i in 0..dots {
        c.rrect(dx + i * 22, py + ph + 18, 12, 12, 6, if i == 2 { PINK } else { LAVENDER });
    }
    w::text_c(&mut c, &mut *s.small, px + pw / 2, py + ph + 38, SNOW, "Slot 3   ·   today 21:40");
    w::footer(&mut c, s, "", LAVENDER, &[("<>", "slot"), ("A", "save"), ("B", "back")]);
    c
}

fn power(bg: &Canvas, s: &mut Style) -> Canvas {
    let mut c = home(bg, s);
    w::veil(&mut c, 170);
    let (pw, ph) = (300, 230);
    let (px, py) = ((W - pw) / 2, (H - ph) / 2);
    w::panel(&mut c, px, py, pw, ph, 16);
    w::title(&mut c, s, W / 2, py + 16, "Power");
    let mut y = py + 56;
    for (i, it) in ["Sleep", "Reboot", "Power off", "Cancel"].iter().enumerate() {
        w::choice(&mut c, s, px + 14, y, pw - 28, w::PILL, it, i == 2);
        y += 40;
    }
    w::text_c(&mut c, &mut *s.small, W / 2, py + ph + 14, LAVENDER, "Hold POWER to open this menu anywhere");
    c
}

fn settings(bg: &Canvas, s: &mut Style) -> Canvas {
    let mut c = bg.clone();
    header(&mut c, s, "Settings");
    let rows = [
        ("Display", "Brightness 80%"),
        ("Sound", "Volume 60%"),
        ("System", "Balanced"),
        ("Emulation", "RetroArch"),
        ("About", "aArkOS 8cb823d"),
    ];
    let mut y = w::TOP;
    for (i, (l, r)) in rows.iter().enumerate() {
        row(&mut c, s, y, l, Value::TextArrow(r), i == 0);
        y += w::ROW_STEP;
    }
    w::footer(&mut c, s, "", LAVENDER, &[("A", "open"), ("B", "back")]);
    c
}

fn settings_display(bg: &Canvas, s: &mut Style) -> Canvas {
    let mut c = bg.clone();
    header(&mut c, s, "Display");
    let font = if s.pixel() { "<  Pixel  >" } else { "<  Smooth  >" };
    let rows = [
        ("Brightness", Value::Level(80)),
        ("Screen off after", Value::Text("<  5 min  >")),
        ("Dim before screen off", Value::Text("<  On  >")),
        ("Font", Value::Text(font)),
    ];
    let mut y = w::TOP;
    for (i, (l, v)) in rows.into_iter().enumerate() {
        row(&mut c, s, y, l, v, i == 0);
        y += w::ROW_STEP;
    }
    w::footer(&mut c, s, "", LAVENDER, &[("<>", "change"), ("B", "back")]);
    c
}

fn settings_system(bg: &Canvas, s: &mut Style) -> Canvas {
    let mut c = bg.clone();
    header(&mut c, s, "System");
    let rows = [
        ("Performance", Value::Text("<  Balanced  >")),
        ("Sleep after", Value::Text("<  10 min  >")),
        ("Power key", Value::Text("<  Sleep  >")),
        ("Date and time", Value::TextArrow("25 Nov 2026  21:47")),
    ];
    let mut y = w::TOP;
    for (i, (l, v)) in rows.into_iter().enumerate() {
        row(&mut c, s, y, l, v, i == 0);
        y += w::ROW_STEP;
    }
    w::text(&mut c, &mut *s.small, 28, y + 16, LAVENDER, "Balanced: the speed follows the game.");
    w::text(&mut c, &mut *s.small, 28, y + 38, LAVENDER, "Performance: full speed, shorter battery.");
    w::footer(&mut c, s, "", LAVENDER, &[("<>", "change"), ("B", "back")]);
    c
}

fn settings_emulation(bg: &Canvas, s: &mut Style) -> Canvas {
    let mut c = bg.clone();
    header(&mut c, s, "Emulation");
    row(&mut c, s, w::TOP, "RetroArch settings", Value::TextArrow("video, audio, input"), true);
    row(&mut c, s, w::TOP + w::ROW_STEP, "Reset RetroArch settings", Value::None, false);
    w::text(&mut c, &mut *s.small, 28, 154, LAVENDER, "Opens RetroArch's own menu. Leave it with Quit RetroArch.");
    w::footer(&mut c, s, "", LAVENDER, &[("A", "open"), ("B", "back")]);
    c
}

fn about(bg: &Canvas, s: &mut Style) -> Canvas {
    let mut c = bg.clone();
    header(&mut c, s, "About");
    let rows = [
        ("Version", "aArkOS alpha 8cb823d7d11d"),
        ("Kernel", "Linux 7.3.6"),
        ("Games card", "21.4 GB free of 58.2 GB"),
        ("Battery", "82%, discharging"),
        ("Memory", "312 / 981 MB, zram 40 MB"),
        ("Temperature", "52 °C"),
    ];
    let mut y = 70;
    for (l, r) in rows {
        w::text(&mut c, &mut *s.item, 28, y, LAVENDER, l);
        w::text_r(&mut c, &mut *s.item, W - 28, y, SNOW, r);
        y += w::ROW_STEP;
    }
    w::footer(&mut c, s, "", LAVENDER, &[("B", "back")]);
    c
}

fn volume_osd(s: &mut Style) -> Canvas {
    let mut c = game_frame();
    w::osd(&mut c, s, "Volume", 60);
    c
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: mockups <wallpaper.png> <out dir>");
        std::process::exit(2);
    }
    let wall = load_png(&args[1]).expect("wallpaper");
    let mut bg = Canvas::new(W, H);
    bg.blit_scaled(&wall, 0, 0, W, H);
    let font = if std::env::var("MOCK_FONT").as_deref() == Ok("pixel") {
        FontStyle::Pixel
    } else {
        FontStyle::Smooth
    };
    let mut s = Style::load(font).expect("fonts");
    let screens: Vec<(&str, Canvas)> = vec![
        ("home", home(&bg, &mut s)),
        ("home-system", home_system(&bg, &mut s)),
        ("quick-menu", quick_menu(&bg, &mut s)),
        ("game-menu", game_menu(&mut s)),
        ("power", power(&bg, &mut s)),
        ("settings", settings(&bg, &mut s)),
        ("settings-display", settings_display(&bg, &mut s)),
        ("settings-system", settings_system(&bg, &mut s)),
        ("settings-emulation", settings_emulation(&bg, &mut s)),
        ("about", about(&bg, &mut s)),
        ("volume", volume_osd(&mut s)),
    ];
    for (i, (name, c)) in screens.iter().enumerate() {
        c.write_ppm(&format!("{}/{:02}-{name}.ppm", args[2], i + 1)).expect("write");
    }
}
