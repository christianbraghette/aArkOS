// SPDX-License-Identifier: GPL-3.0-or-later
//! aarkos-pegasus-art <out dir>: the pieces of the pocket look for the
//! aArkOS Pegasus theme (rootfs/pegasus/theme), drawn by the same kit as
//! Home and the system menu (ui::pocket), so that they match pixel for pixel.
//!
//! A build tool: build.sh runs it on the build machine. It writes
//!
//! - PNG pictures at 2x (the panel's pixels): the background, the panels
//!   (one per accent colour), tiles, the carousel, rows, scroll bars, the
//!   frames that stretch (pill, tab, bubble, scroll thumbs: 9-slice
//!   sources with 4-pixel borders, their middle a multiple of 4 wide like
//!   the Bayer dither), the button badges and the 24x24 icons;
//! - font-<face>.txt: every glyph of the pixel font as rows of "#" and "."
//!   with its advance, for tools/make-pixel-font.py (the TTF the theme uses);
//! - <sound>.wav: the menu blips.
//!
//! Measures are those of src/ui/src/pocket/page.rs and parts.rs (Home's
//! carousel and list layouts); the theme places the pictures at the same
//! logical coordinates (theme/Px.qml: one logical pixel = 2 screen pixels).

use std::fs;
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use ui::draw::Canvas;
use ui::pocket::art::{self, Face, Icon, Pixmap};
use ui::pocket::look;
use ui::pocket::paint::{self, shape, Fill, Frame};
use ui::pocket::parts::{self, TileText};
use ui::pocket::sound::{synth, Sound};
use ui::pocket::{H, W};
use ui::theme::*;

/// Info panel heights: the carousel's (page.rs carousel) and the game
/// list's (home screens.rs, Layout::List { info_h: 98 })
const PANEL_HOME: i32 = 84;
const PANEL_LIST: i32 = 98;
/// The carousel's y (page.rs carousel: parts::carousel(.., 160, ..))
const CAROUSEL_Y: i32 = 160;

fn main() {
    let out = PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| "pegasus-art".into()));
    if let Err(e) = run(&out) {
        eprintln!("aarkos-pegasus-art: {e}");
        std::process::exit(1);
    }
}

fn run(out: &Path) -> io::Result<()> {
    fs::create_dir_all(out)?;
    let save = |c: &Canvas, name: &str| save2x(c, &out.join(format!("{name}.png")));

    // the background of every screen (wallpaper, floor, snow)
    save(&paint::background(), "background")?;

    // info panels, one per accent: the systems' and Home's places, and INDIGO
    let mut accents: Vec<u32> = vec![INDIGO, look::RECENT.1, look::FAVOURITES.1, look::TOOLS.1, look::OTHER.1];
    for f in SYSTEM_FOLDERS {
        let a = look::system(f).1;
        if !accents.contains(&a) {
            accents.push(a);
        }
    }
    for a in &accents {
        for h in [PANEL_HOME, PANEL_LIST] {
            let mut c = Canvas::transparent(W - 16, h + 2);
            parts::panel(&mut c, 0, 0, W - 16, h, *a);
            save(&c, &format!("panel{h}-{a:06x}"))?;
        }
    }

    // the icon tiles of the panels (page.rs home_info, page_info), no icon
    for (w, h, name) in [(36, 34, "icontile-home"), (34, 34, "icontile-list")] {
        let mut c = Canvas::transparent(w, h + 2);
        parts::tile(&mut c, 0, 0, w, h, None, TileText::default(), false, None);
        save(&c, name)?;
    }
    // the last-played card of the carousel's panel (page.rs home_info)
    let mut c = Canvas::transparent(W - 36, 30);
    Frame::new(parts::tile_fill(0, 24), LAVENDER).lip(INDIGO_LIP).radius(2).gloss(LAVENDER).draw(&mut c, 0, 0, W - 36, 28);
    save(&c, "card")?;

    // the carousel: the shelf (full width) and the selected tile, raised,
    // with "OPEN" on its lip (cropped where it stands: x 130, y 152)
    let y = CAROUSEL_Y;
    let mut c = Canvas::transparent(W, H);
    parts::carousel(&mut c, &[], 0, y, "");
    save(&c.crop(0, y + 11, W, 24), "shelf")?;
    let empty = Icon::Own(std::rc::Rc::new(Pixmap { px: vec![None; 576] }));
    let mut c = Canvas::transparent(W, H);
    parts::carousel(&mut c, &[empty], 0, y, "OPEN");
    let cx = W / 2;
    save(&c.crop(cx - 30, y - 8, 62, 62), "selected")?;
    let mut c = Canvas::transparent(32, 34);
    parts::tile(&mut c, 0, 0, 32, 32, None, TileText::default(), false, None);
    save(&c, "tile32")?;

    // the name bubble over the carousel: the frame (9-slice) and its pointer
    let mut c = Canvas::transparent(40, 28);
    Frame::new(NIGHT, SNOW).draw(&mut c, 0, 0, 40, 26);
    save(&c, "bubble")?;
    let mut c = Canvas::transparent(40, 34);
    parts::bubble(&mut c, 20, 0, 40, 26, "", None);
    save(&c.crop(14, 24, 13, 7), "bubble-pointer")?;

    // the tab of the top row (9-slice): parts::status_bar without the text
    let tw = 24;
    let mut c = Canvas::transparent(tw + 16, 15);
    shape(&mut c, 0, 1, tw + 16, 14, 3, SHADOW);
    shape(&mut c, 0, 0, tw + 16, 14, 3, SNOW);
    shape(&mut c, 1, 0, tw + 14, 13, 2, Fill::gradient(0, 13, &[PURPLE, INDIGO]));
    save(&c, "tab")?;

    // a button hint's frame (9-slice) and the badges of the buttons
    let mut c = Canvas::transparent(24, 17);
    Frame::new(Fill::gradient(0, 11, &[INDIGO, NIGHT]), LAVENDER).radius(2).gloss(PURPLE).draw(&mut c, 0, 0, 24, 15);
    save(&c, "pill")?;
    for key in ["A", "B", "X", "Y", "L", "R", "L1", "R1", "L2 R2", "FN", "START", "SELECT"] {
        let w = (art::width(Face::Small, key) + 6).max(9);
        let mut c = Canvas::transparent(w, 10);
        parts::badge(&mut c, 0, 0, key);
        save(&c, &format!("badge-{}", key.to_lowercase().replace(' ', "")))?;
    }

    // the list of the games (page.rs list with info_h 98): the well, the
    // selected row (with and without the scroll bar), the vertical bar
    let (_, _, ww, wh) = list_well(PANEL_LIST);
    let mut c = Canvas::transparent(ww, wh + 2);
    parts::well(&mut c, 0, 0, ww, wh, LAVENDER);
    save(&c, "well")?;
    for rw in [ww - 8, ww - 18] {
        let mut c = Canvas::transparent(rw, parts::ROW_H + 2);
        Frame::new(parts::sel_fill(0, 12), SNOW).lip(PINK_LIP).radius(2).gloss(SNOW).draw(&mut c, 0, 0, rw, parts::ROW_H);
        save(&c, &format!("row-{rw}"))?;
    }
    let th = wh - 12;
    let mut c = Canvas::transparent(5, th);
    shape(&mut c, 0, 0, 5, th, 2, SHADOW);
    shape(&mut c, 1, 1, 3, th - 2, 1, LAKE);
    save(&c, "vtrack")?;
    let mut c = Canvas::transparent(5, 16);
    shape(&mut c, 0, 0, 5, 16, 2, parts::hot_fill(0, 16));
    save(&c, "vthumb")?;

    // the carousel's scroll bar (parts::hscroll at 10,214, width W-20)
    let bw = W - 20 - art::width(Face::Regular, "00/00") - 8;
    let mut c = Canvas::transparent(bw, 5);
    shape(&mut c, 0, 0, bw, 5, 2, SHADOW);
    shape(&mut c, 1, 1, bw - 2, 3, 1, LAKE);
    save(&c, "htrack")?;
    let mut c = Canvas::transparent(16, 5);
    shape(&mut c, 0, 0, 16, 5, 2, parts::hot_fill(0, 5));
    save(&c, "hthumb")?;

    // the icons
    fs::create_dir_all(out.join("icons"))?;
    for d in art::ICONS {
        let mut c = Canvas::transparent(art::ICON, art::ICON);
        art::icon(&mut c, 0, 0, &Icon::named(d.name));
        save2x(&c, &out.join("icons").join(format!("{}.png", d.name)))?;
    }

    // the font, for make-pixel-font.py
    font(out, Face::Regular, "regular")?;
    font(out, Face::Bold, "bold")?;
    font(out, Face::Small, "small")?;

    // the menu sounds
    for (s, name) in [
        (Sound::Move, "move"),
        (Sound::Select, "select"),
        (Sound::Back, "back"),
        (Sound::Change, "change"),
        (Sound::Error, "error"),
        (Sound::Launch, "launch"),
    ] {
        wav(&out.join(format!("{name}.wav")), &synth(s))?;
    }

    // the theme's accents, by ROM folder (Px.qml reads it)
    let mut js = String::from("// Generated by aarkos-pegasus-art from ui::pocket::look\n.pragma library\nvar systems = {\n");
    for f in SYSTEM_FOLDERS {
        let (icon, a) = look::system(f);
        js += &format!("    \"{f}\": [\"{icon}\", \"{a:06x}\"],\n");
    }
    js += &format!(
        "}};\nvar other = [\"{}\", \"{:06x}\"];\nvar recent = [\"{}\", \"{:06x}\"];\nvar favourites = [\"{}\", \"{:06x}\"];\nvar tools = [\"{}\", \"{:06x}\"];\n",
        look::OTHER.0,
        look::OTHER.1,
        look::RECENT.0,
        look::RECENT.1,
        look::FAVOURITES.0,
        look::FAVOURITES.1,
        look::TOOLS.0,
        look::TOOLS.1
    );
    fs::write(out.join("look.js"), js)?;
    Ok(())
}

/// The ROM folders that have their own look (look::system's matches)
const SYSTEM_FOLDERS: &[&str] = &[
    "gba", "gb", "sgb", "gameandwatch", "pokemonmini", "gbc", "snes", "sfc", "satellaview", "sufami", "snesmsu1",
    "snes-hacks", "nes", "famicom", "fds", "megadrive", "genesis", "msumd", "segacd", "sega32x", "mastersystem",
    "gamegear", "sg-1000", "pico", "psx", "arcade", "cps1", "cps2", "cps3", "neogeo", "atomiswave", "naomi",
];

/// page.rs list_well
fn list_well(info_h: i32) -> (i32, i32, i32, i32) {
    let y = 17 + info_h + 6;
    (8, y, W - 16, 217 - y)
}

/// A logical canvas as an RGBA PNG at 2x
fn save2x(c: &Canvas, path: &Path) -> io::Result<()> {
    let (w, h) = (c.w as usize * 2, c.h as usize * 2);
    let mut data = vec![0u8; w * h * 4];
    for y in 0..c.h as usize {
        for x in 0..c.w as usize {
            let i = y * c.w as usize + x;
            let a = c.alpha.as_ref().map_or(255, |al| al[i] as u32);
            let p = c.px[i];
            // the canvas is premultiplied: PNG wants plain colours
            let un = |s: u32| if a == 0 { 0 } else { ((p >> s & 255) * 255 / a).min(255) as u8 };
            let px = [un(16), un(8), un(0), a as u8];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let o = ((2 * y + dy) * w + 2 * x + dx) * 4;
                data[o..o + 4].copy_from_slice(&px);
            }
        }
    }
    let mut enc = png::Encoder::new(BufWriter::new(fs::File::create(path)?), w as u32, h as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().map_err(io::Error::other)?;
    wr.write_image_data(&data).map_err(io::Error::other)
}

/// font-<name>.txt: "rows <n> baseline <b>", then one glyph a line:
/// "<code point, hex> <advance> <rows>" with the rows from the top,
/// separated by "/", "#" ink and "." paper. The advance includes the column
/// of space after each glyph (art::width adds it between glyphs).
fn font(out: &Path, face: Face, name: &str) -> io::Result<()> {
    let (rows, base) = match face {
        Face::Small => (art::SMALL_ROWS, art::SMALL_BASELINE),
        _ => (art::REGULAR_ROWS, art::REGULAR_BASELINE),
    };
    let mut chars: Vec<char> = match face {
        Face::Small => art::SMALL.iter().map(|g| g.ch).chain('a'..='z').collect(),
        Face::Bold => art::REGULAR.iter().chain(art::BOLD.iter()).map(|g| g.ch).collect(),
        Face::Regular => art::REGULAR.iter().map(|g| g.ch).collect(),
    };
    chars.sort_unstable();
    chars.dedup();
    let mut f = BufWriter::new(fs::File::create(out.join(format!("font-{name}.txt")))?);
    writeln!(f, "rows {rows} baseline {base}")?;
    for ch in chars {
        let s = ch.to_string();
        let adv = art::width(face, &s) + 1;
        let mut c = Canvas::transparent(adv + 2, rows);
        art::text(&mut c, 0, 0, &s, SNOW, face);
        let al = c.alpha.as_ref().expect("transparent canvas");
        let rows_s: Vec<String> = (0..rows)
            .map(|y| (0..c.w).map(|x| if al[(y * c.w + x) as usize] > 0 { '#' } else { '.' }).collect())
            .collect();
        writeln!(f, "{:04x} {adv} {}", ch as u32, rows_s.join("/"))?;
    }
    f.flush()
}

/// 16-bit stereo 44.1 kHz samples as a WAV file
fn wav(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut f = BufWriter::new(fs::File::create(path)?);
    let n = data.len() as u32;
    f.write_all(b"RIFF")?;
    f.write_all(&(36 + n).to_le_bytes())?;
    f.write_all(b"WAVEfmt ")?;
    f.write_all(&16u32.to_le_bytes())?;
    f.write_all(&1u16.to_le_bytes())?; // PCM
    f.write_all(&2u16.to_le_bytes())?; // channels
    f.write_all(&44100u32.to_le_bytes())?;
    f.write_all(&(44100u32 * 4).to_le_bytes())?;
    f.write_all(&4u16.to_le_bytes())?;
    f.write_all(&16u16.to_le_bytes())?;
    f.write_all(b"data")?;
    f.write_all(&n.to_le_bytes())?;
    f.write_all(data)?;
    f.flush()
}
