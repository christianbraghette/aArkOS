// SPDX-License-Identifier: GPL-3.0-or-later
//! Mockups of the redesigned aArkOS screens (design review, not shipped):
//!
//!   cargo run --release --example mockups -- <wallpaper.png> <out dir>
//!
//! One theme for everything, taken from the boot splash palette (see THEME).
//! Writes <out dir>/NN-<screen>.ppm. Fonts: AARKOS_FONTS.

use ui::draw::Canvas;
use ui::font::{Font, BOLD, REGULAR};
use ui::pixelfont::{PixelFont, Typeface};
use ui::image::load_png;

/// The single theme: every colour comes from the splash scene (S5)
mod theme {
    pub const NIGHT: u32 = 0x0a1432; // sky, top
    pub const INDIGO: u32 = 0x281e64; // sky
    pub const PURPLE: u32 = 0x783296; // sky, lower
    pub const LAKE: u32 = 0x161b50; // lake
    pub const SNOW: u32 = 0xfae6fa; // snow: text
    pub const LAVENDER: u32 = 0xaa96dc; // shaded snow: secondary text
    pub const PINK: u32 = 0xff96dc; // horizon line: selection
    pub const PEACH: u32 = 0xffbe96; // sunset: titles
    pub const GOLD: u32 = 0xffca64; // sun: warnings, charging
    pub const SUNSET: u32 = 0xf06ea0; // errors, low battery
    pub const SHADOW: u32 = 0x1e0032; // text shadow
}
use theme::*;

const W: i32 = 640;
const H: i32 = 480;

struct F {
    title: Box<dyn Typeface>,
    item: Box<dyn Typeface>,
    small: Box<dyn Typeface>,
    tiny: Box<dyn Typeface>,
    /// the RGUI pixel font (one size: titles drawn bold)
    pixel: bool,
    /// line heights (read while a font is borrowed for drawing)
    lh_item: i32,
    lh_small: i32,
    lh_tiny: i32,
}

fn st(c: &mut Canvas, f: &mut dyn Typeface, x: i32, y: i32, col: u32, s: &str) -> i32 {
    c.draw_text(f, x + 1, y + 1, SHADOW, s);
    c.draw_text(f, x, y, col, s)
}
fn st_r(c: &mut Canvas, f: &mut dyn Typeface, x1: i32, y: i32, col: u32, s: &str) {
    let w = f.width(s);
    st(c, f, x1 - w, y, col, s);
}
/// Title: with the pixel font (one size only) drawn twice, one pixel
/// apart, for a bold look
fn title(c: &mut Canvas, f: &mut F, cx: i32, y: i32, s: &str) {
    // DejaVu bold is taller: a little higher
    let y = if f.pixel { y } else { y - 3 };
    let w = f.title.width(s);
    let x = cx - w / 2;
    if !f.pixel {
        st(c, &mut *f.title, x, y, PEACH, s);
        return;
    }
    // shadows first, then the two copies of the text
    c.draw_text(&mut *f.title, x + 1, y + 2, SHADOW, s);
    c.draw_text(&mut *f.title, x + 2, y + 2, SHADOW, s);
    c.draw_text(&mut *f.title, x, y, PEACH, s);
    c.draw_text(&mut *f.title, x + 1, y, PEACH, s);
}

fn st_c(c: &mut Canvas, f: &mut dyn Typeface, cx: i32, y: i32, col: u32, s: &str) {
    let w = f.width(s);
    st(c, f, cx - w / 2, y, col, s);
}

fn battery(c: &mut Canvas, f: &mut F, x: i32, y: i32, pct: i32) -> i32 {
    c.rrect(x, y + 4, 28, 15, 3, LAVENDER);
    c.rrect(x + 2, y + 6, 24, 11, 2, NIGHT);
    c.fill(x + 28, y + 8, 3, 7, LAVENDER);
    c.fill(x + 3, y + 7, 22 * pct / 100, 9, SNOW);
    st(c, &mut *f.item, x + 38, y, SNOW, &format!("{pct}%"))
}

/// Header: battery, title (centre, peach), clock; purple rule
fn header(c: &mut Canvas, f: &mut F, title_text: &str) {
    battery(c, f, 20, 14, 82);
    st_r(c, &mut *f.item, W - 20, 14, SNOW, "21:47");
    title(c, f, W / 2, 14, title_text);
    c.fill(16, 50, W - 32, 2, PURPLE);
}

/// Button hint "(A) play": a snow disc with the letter, then the label
fn hint(c: &mut Canvas, f: &mut F, x: i32, y: i32, key: &str, label: &str) -> i32 {
    let kw = f.tiny.width(key).max(14) + 10;
    c.rrect(x, y, kw, 22, 11, SNOW);
    let tw = f.tiny.width(key);
    c.draw_text(&mut *f.tiny, x + (kw - tw) / 2, y + (22 - f.lh_tiny) / 2, NIGHT, key);
    st(c, &mut *f.small, x + kw + 6, y + 2, SNOW, label) + 18
}

/// Footer: purple rule, hints on the right (MinUI style), info on the left
fn footer(c: &mut Canvas, f: &mut F, left: &str, hints: &[(&str, &str)]) {
    c.fill(16, H - 40, W - 32, 2, PURPLE);
    st(c, &mut *f.small, 20, H - 29, LAVENDER, left);
    // right aligned: measure first
    let mut total = 0;
    for (k, l) in hints {
        total += f.tiny.width(k).max(14) + 10 + 6 + f.small.width(l) + 18;
    }
    let mut x = W - 20 - total + 18;
    for (k, l) in hints {
        x = hint(c, f, x, H - 31, k, l);
    }
}

/// A list row: the selected one is a pink pill with dark text (MinUI)
fn row(c: &mut Canvas, f: &mut F, y: i32, label: &str, right: &str, selected: bool, arrow: bool) {
    let (fg, dim) = if selected { (NIGHT, INDIGO) } else { (SNOW, LAVENDER) };
    if selected {
        c.rrect(12, y, W - 24, 32, 16, PINK);
        c.draw_text(&mut *f.item, 28, y + (32 - f.lh_item) / 2, fg, label);
    } else {
        st(c, &mut *f.item, 28, y + (32 - f.lh_item) / 2, fg, label);
    }
    let mut x1 = W - 30;
    if arrow {
        if selected {
            let w = f.item.width("›");
            c.draw_text(&mut *f.item, x1 - w, y + (32 - f.lh_item) / 2, dim, "›");
        } else {
            st_r(c, &mut *f.item, x1, y + (32 - f.lh_item) / 2, dim, "›");
        }
        x1 -= 22;
    }
    if !right.is_empty() {
        if selected {
            let w = f.small.width(right);
            c.draw_text(&mut *f.small, x1 - w, y + (32 - f.lh_small) / 2 + 1, dim, right);
        } else {
            st_r(c, &mut *f.small, x1, y + (32 - f.lh_small) / 2 + 1, dim, right);
        }
    }
}

fn slider(c: &mut Canvas, x: i32, y: i32, w: i32, pct: i32, selected: bool) {
    c.rrect(x, y, w, 8, 4, if selected { INDIGO } else { LAKE });
    c.rrect(x, y, w * pct / 100, 8, 4, if selected { NIGHT } else { PINK });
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

fn with_bg(bg: &Canvas) -> Canvas {
    bg.clone()
}

/// Darken a frame toward the night blue (behind overlays)
fn veil(c: &mut Canvas, a: u32) {
    c.fill_blend(0, 0, W, H, NIGHT, a);
}

fn home(bg: &Canvas, f: &mut F) -> Canvas {
    let mut c = with_bg(bg);
    header(&mut c, f, "aArkOS");
    let rows = [
        ("Recently played", "", true),
        ("Game Boy Advance", "12", true),
        ("Super Nintendo", "48", true),
        ("Mega Drive", "7", true),
        ("PlayStation", "3", true),
    ];
    let mut y = 66;
    for (i, (l, r, a)) in rows.iter().enumerate() {
        row(&mut c, f, y, l, r, i == 1, *a);
        y += 36;
    }
    y += 12;
    c.fill(28, y - 8, W - 56, 1, INDIGO);
    row(&mut c, f, y, "Settings", "", false, true);
    footer(&mut c, f, "5 systems", &[("A", "open")]);
    c
}

fn home_system(bg: &Canvas, f: &mut F) -> Canvas {
    let mut c = with_bg(bg);
    header(&mut c, f, "Game Boy Advance");
    let rows = [
        ("RPG", "folder"),
        ("Advance Wars", ""),
        ("Golden Sun", ""),
        ("Metroid Fusion", "resume"),
        ("Pokemon - Emerald Version", ""),
        ("Wario Land 4", ""),
    ];
    let mut y = 66;
    for (i, (l, r)) in rows.iter().enumerate() {
        let sel = i == 3;
        row(&mut c, f, y, l, "", sel, *r == "folder");
        if *r == "resume" {
            let col = if sel { NIGHT } else { PINK };
            c.rrect(W - 46, y + 11, 10, 10, 5, col);
        }
        y += 36;
    }
    footer(&mut c, f, "4 / 12", &[("A", "resume"), ("B", "back")]);
    c
}

/// A pill row at x..x+w: label on the left, then a slider (pct >= 0) or a
/// value / arrow on the right
fn pill_row(c: &mut Canvas, f: &mut F, x: i32, y: i32, w: i32, label: &str, pct: i32, right: &str, sel: bool) {
    let h = 34;
    let (fg, dim) = if sel { (NIGHT, INDIGO) } else { (SNOW, LAVENDER) };
    let ty = y + (h - f.lh_item) / 2;
    if sel {
        c.rrect(x, y, w, h, h / 2, PINK);
        c.draw_text(&mut *f.item, x + 16, ty, fg, label);
    } else {
        st(c, &mut *f.item, x + 16, ty, fg, label);
    }
    let x1 = x + w - 16;
    if pct >= 0 {
        let sw = 96;
        slider(c, x1 - sw, y + h / 2 - 4, sw, pct, sel);
    } else if !right.is_empty() {
        if sel {
            let rw = f.item.width(right);
            c.draw_text(&mut *f.item, x1 - rw, ty, dim, right);
        } else {
            st_r(c, &mut *f.item, x1, ty, dim, right);
        }
    }
}

/// FN outside a game: quick sliders, Settings, Power
fn quick_menu(bg: &Canvas, f: &mut F) -> Canvas {
    let mut c = home(bg, f);
    veil(&mut c, 210);
    let (pw, ph) = (380, 276);
    let (px, py) = ((W - pw) / 2, (H - ph) / 2);
    c.rrect(px - 2, py - 2, pw + 4, ph + 4, 18, PURPLE);
    c.rrect(px, py, pw, ph, 16, NIGHT);
    title(&mut c, f, W / 2, py + 16, "Menu");
    let mut y = py + 54;
    pill_row(&mut c, f, px + 12, y, pw - 24, "Brightness", 80, "", true);
    y += 38;
    pill_row(&mut c, f, px + 12, y, pw - 24, "Volume", 60, "", false);
    y += 42;
    c.fill(px + 24, y - 4, pw - 48, 2, LAKE);
    pill_row(&mut c, f, px + 12, y + 2, pw - 24, "Settings", -1, "›", false);
    y += 38;
    pill_row(&mut c, f, px + 12, y + 2, pw - 24, "Power", -1, "›", false);
    // hints inside the panel: Home's own footer stays under the veil
    let hints = [("<>", "change"), ("A", "open"), ("B", "close")];
    let mut total = 0;
    for (k, l) in hints {
        total += f.tiny.width(k).max(14) + 10 + 6 + f.small.width(l) + 18;
    }
    let mut x = W / 2 - (total - 18) / 2;
    for (k, l) in hints {
        x = hint(&mut c, f, x, py + ph - 36, k, l);
    }
    c
}

/// FN in a game: the quick sliders on top, the game entries, then
/// Settings / Power / Quit; the save slot preview on the right
fn game_menu(f: &mut F) -> Canvas {
    let mut c = game_frame();
    veil(&mut c, 200);
    let tw = f.title.width("Metroid Fusion");
    title(&mut c, f, 20 + tw / 2, 16, "Metroid Fusion");
    st_r(&mut c, &mut *f.small, W - 20, 20, LAVENDER, "Game Boy Advance");
    c.fill(16, 50, W - 32, 2, PURPLE);
    let (lx, lw) = (12, 272);
    let mut y = 60;
    pill_row(&mut c, f, lx, y, lw, "Brightness", 80, "", false);
    y += 36;
    pill_row(&mut c, f, lx, y, lw, "Volume", 60, "", false);
    y += 42;
    c.fill(lx + 12, y - 5, lw - 24, 2, LAKE);
    for (i, it) in ["Continue", "Save", "Load", "Options"].iter().enumerate() {
        pill_row(&mut c, f, lx, y, lw, it, -1, "", i == 1);
        y += 36;
    }
    y += 6;
    c.fill(lx + 12, y - 5, lw - 24, 2, LAKE);
    pill_row(&mut c, f, lx, y, lw, "Settings", -1, "›", false);
    y += 36;
    pill_row(&mut c, f, lx, y, lw, "Power", -1, "›", false);
    y += 36;
    pill_row(&mut c, f, lx, y, lw, "Quit game", -1, "", false);
    // slot preview (right), shown on Save / Load
    let (px, py, pw, ph) = (300, 62, 320, 240);
    c.rrect(px - 3, py - 3, pw + 6, ph + 6, 6, PURPLE);
    let thumb = game_frame();
    c.blit_scaled(&thumb, px, py, pw, ph);
    let dots = 4;
    let dx = px + pw / 2 - (dots * 22) / 2;
    for i in 0..dots {
        let col = if i == 2 { PINK } else { LAVENDER };
        c.rrect(dx + i * 22, py + ph + 18, 12, 12, 6, col);
    }
    st_c(&mut c, &mut *f.small, px + pw / 2, py + ph + 38, SNOW, "Slot 3   ·   today 21:40");
    footer(&mut c, f, "", &[("<>", "slot"), ("A", "save"), ("B", "back")]);
    c
}

fn power(bg: &Canvas, f: &mut F) -> Canvas {
    let mut c = home(bg, f);
    veil(&mut c, 170);
    let (pw, ph) = (300, 230);
    let (px, py) = ((W - pw) / 2, (H - ph) / 2);
    c.rrect(px - 2, py - 2, pw + 4, ph + 4, 18, PURPLE);
    c.rrect(px, py, pw, ph, 16, NIGHT);
    title(&mut c, f, W / 2, py + 16, "Power");
    let items = ["Sleep", "Reboot", "Power off", "Cancel"];
    let mut y = py + 56;
    for (i, it) in items.iter().enumerate() {
        if i == 2 {
            c.rrect(px + 14, y, pw - 28, 34, 17, PINK);
            let w = f.item.width(it);
            c.draw_text(&mut *f.item, W / 2 - w / 2, y + (34 - f.lh_item) / 2, NIGHT, it);
        } else {
            st_c(&mut c, &mut *f.item, W / 2, y + (34 - f.lh_item) / 2, SNOW, it);
        }
        y += 40;
    }
    st_c(&mut c, &mut *f.small, W / 2, py + ph + 14, LAVENDER, "Hold POWER to open this menu anywhere");
    c
}

fn settings(bg: &Canvas, f: &mut F) -> Canvas {
    let mut c = with_bg(bg);
    header(&mut c, f, "Settings");
    let rows = [
        ("Display", "Brightness 80%"),
        ("Sound", "Volume 60%"),
        ("System", "Balanced"),
        ("Emulation", "RetroArch"),
        ("About", "aArkOS 8cb823d"),
    ];
    let mut y = 66;
    for (i, (l, r)) in rows.iter().enumerate() {
        row(&mut c, f, y, l, r, i == 0, true);
        y += 36;
    }
    footer(&mut c, f, "", &[("A", "open"), ("B", "back")]);
    c
}

fn settings_display(bg: &Canvas, f: &mut F) -> Canvas {
    let mut c = with_bg(bg);
    header(&mut c, f, "Display");
    // brightness: slider row
    row(&mut c, f, 66, "Brightness", "", true, false);
    slider(&mut c, 330, 66 + 12, 200, 80, true);
    c.draw_text(&mut *f.small, 548, 66 + 8, INDIGO, "80%");
    row(&mut c, f, 102, "Screen off after", "<  5 min  >", false, false);
    row(&mut c, f, 138, "Dim before screen off", "<  On  >", false, false);
    let font = if f.pixel { "<  Pixel  >" } else { "<  Smooth  >" };
    row(&mut c, f, 174, "Font", font, false, false);
    footer(&mut c, f, "", &[("<>", "change"), ("B", "back")]);
    c
}

fn settings_system(bg: &Canvas, f: &mut F) -> Canvas {
    let mut c = with_bg(bg);
    header(&mut c, f, "System");
    row(&mut c, f, 66, "Performance", "<  Balanced  >", true, false);
    row(&mut c, f, 102, "Sleep after", "<  10 min  >", false, false);
    row(&mut c, f, 138, "Power key", "<  Sleep  >", false, false);
    row(&mut c, f, 174, "Date and time", "25 Nov 2026  21:47", false, true);
    st(&mut c, &mut *f.small, 28, 226, LAVENDER, "Balanced: the speed follows the game.");
    st(&mut c, &mut *f.small, 28, 248, LAVENDER, "Performance: full speed, shorter battery.");
    footer(&mut c, f, "", &[("<>", "change"), ("B", "back")]);
    c
}

fn settings_emulation(bg: &Canvas, f: &mut F) -> Canvas {
    let mut c = with_bg(bg);
    header(&mut c, f, "Emulation");
    row(&mut c, f, 66, "RetroArch settings", "video, audio, input", true, true);
    row(&mut c, f, 102, "Reset RetroArch settings", "", false, false);
    st(&mut c, &mut *f.small, 28, 154, LAVENDER, "Opens RetroArch's own menu. Leave it with Quit RetroArch.");
    footer(&mut c, f, "", &[("A", "open"), ("B", "back")]);
    c
}

fn about(bg: &Canvas, f: &mut F) -> Canvas {
    let mut c = with_bg(bg);
    header(&mut c, f, "About");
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
        st(&mut c, &mut *f.item, 28, y, LAVENDER, l);
        st_r(&mut c, &mut *f.item, W - 28, y, SNOW, r);
        y += 36;
    }
    footer(&mut c, f, "", &[("B", "back")]);
    c
}

fn volume_osd(f: &mut F) -> Canvas {
    let mut c = game_frame();
    // the quick menu's panel and slider, small, at the top of the screen
    let (pw, ph) = (320, 46);
    let (px, py) = ((W - pw) / 2, 16);
    c.rrect(px - 2, py - 2, pw + 4, ph + 4, ph / 2 + 2, PURPLE);
    c.rrect(px, py, pw, ph, ph / 2, NIGHT);
    let ty = py + (ph - f.lh_item) / 2;
    st(&mut c, &mut *f.item, px + 20, ty, SNOW, "Volume");
    let pct = "60%";
    let tw = f.small.width(pct);
    st(&mut c, &mut *f.small, px + pw - 20 - tw, py + (ph - f.lh_small) / 2 + 1, LAVENDER, pct);
    let sx = px + 20 + f.item.width("Volume") + 16;
    slider(&mut c, sx, py + ph / 2 - 4, px + pw - 20 - tw - 14 - sx, 60, false);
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
    // MOCK_FONT=pixel: RetroArch's RGUI font at 2x (one size, as in RGUI);
    // otherwise DejaVu Sans
    let mut f = if std::env::var("MOCK_FONT").as_deref() == Ok("pixel") {
        F {
            title: Box::new(PixelFont::new(2)),
            item: Box::new(PixelFont::new(2)),
            small: Box::new(PixelFont::new(2)),
            tiny: Box::new(PixelFont::new(2)),
            pixel: true,
            lh_item: 0,
            lh_small: 0,
            lh_tiny: 0,
        }
    } else {
        let regular = ui::font::load_file(REGULAR).expect("fonts");
        let bold = ui::font::load_file(BOLD).expect("fonts");
        F {
            title: Box::new(Font::new(&bold, 24.0).unwrap()),
            item: Box::new(Font::new(&regular, 20.0).unwrap()),
            small: Box::new(Font::new(&regular, 15.0).unwrap()),
            tiny: Box::new(Font::new(&bold, 13.0).unwrap()),
            pixel: false,
            lh_item: 0,
            lh_small: 0,
            lh_tiny: 0,
        }
    };
    f.lh_item = f.item.line_height();
    f.lh_small = f.small.line_height();
    f.lh_tiny = f.tiny.line_height();
    let screens: Vec<(&str, Canvas)> = vec![
        ("home", home(&bg, &mut f)),
        ("home-system", home_system(&bg, &mut f)),
        ("quick-menu", quick_menu(&bg, &mut f)),
        ("game-menu", game_menu(&mut f)),
        ("power", power(&bg, &mut f)),
        ("settings", settings(&bg, &mut f)),
        ("settings-display", settings_display(&bg, &mut f)),
        ("settings-system", settings_system(&bg, &mut f)),
        ("settings-emulation", settings_emulation(&bg, &mut f)),
        ("about", about(&bg, &mut f)),
        ("volume", volume_osd(&mut f)),
    ];
    for (i, (name, c)) in screens.iter().enumerate() {
        c.write_ppm(&format!("{}/{:02}-{name}.ppm", args[2], i + 1)).expect("write");
    }
}
