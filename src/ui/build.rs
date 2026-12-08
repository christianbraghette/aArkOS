// SPDX-License-Identifier: GPL-3.0-or-later
//! Build-time data of the UI library:
//!
//! - the colour lines of the aArkOS theme file (rootfs/theme/aarkos.theme,
//!   "NAME = 0xRRGGBB") become the constants of `ui::theme`; the comment
//!   lines just above a colour become its documentation;
//! - the pixel font and the icons (src/ui/art/font.txt, icons.txt) become
//!   the tables of `ui::pocket::art`, so the binaries carry them and the
//!   mockups (tools/make-ui-mockups.py) draw from the very same files;
//! - the pixel font also becomes three TrueType fonts (build/ttf.rs), for
//!   egui (`ui::gui`) and the Pegasus theme: `art::TTF_REGULAR`, ...

use std::collections::HashMap;
use std::fmt::Write;

#[path = "build/ttf.rs"]
mod ttf;

fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let out_dir = std::env::var("OUT_DIR").unwrap();
    let theme = theme(&format!("{dir}/../../rootfs/theme/aarkos.theme"), &out_dir);
    art(&dir, &theme, &out_dir);
}

fn theme(path: &str, out_dir: &str) -> HashMap<String, u32> {
    println!("cargo:rerun-if-changed={path}");
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut out = String::new();
    let mut doc: Vec<&str> = Vec::new();
    let mut colours = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(c) = line.strip_prefix('#') {
            doc.push(c.trim());
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            doc.clear();
            continue;
        };
        let (name, value) = (name.trim(), value.trim());
        if !name.starts_with(|c: char| c.is_ascii_uppercase()) {
            doc.clear();
            continue;
        }
        let hex = value
            .strip_prefix("0x")
            .filter(|h| h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()))
            .unwrap_or_else(|| panic!("{path}: {name}: not 0xRRGGBB: {value}"));
        // only the comment block right above the colour (section titles
        // start with "---" and are left out)
        for d in doc.iter().filter(|d| !d.starts_with("---")) {
            writeln!(out, "/// {d}").unwrap();
        }
        writeln!(out, "pub const {name}: u32 = 0x{hex};").unwrap();
        colours.insert(name.to_string(), u32::from_str_radix(hex, 16).unwrap());
        doc.clear();
    }
    std::fs::write(format!("{out_dir}/theme.rs"), out).unwrap();
    colours
}

/// font.txt and icons.txt -> pocket_art.rs (format: see the files)
type Face = (String, u32, u32, Vec<(char, usize, Vec<u16>)>);

/// The faces as TrueType fonts, as art::text draws them: Bold is the hand
/// drawn bold letters, the others Regular with every pixel doubled to the
/// right (one pixel wider); Small has capitals only, so its lower case are
/// the capitals
fn pixel_fonts(faces: &[Face], out_dir: &str) {
    let face = |n: &str| faces.iter().find(|f| f.0 == n).unwrap_or_else(|| panic!("font.txt: no face {n}"));
    let glyph = |ch: char, w: usize, bits: &[u16], doubled: bool| ttf::Glyph {
        ch,
        advance: w as i32 + 1 + doubled as i32,
        rows: bits.iter().map(|&b| if doubled { b as u32 | (b as u32) << 1 } else { b as u32 }).collect(),
    };
    let regular = face("regular");
    let bold = face("bold");
    let small = face("small");
    let reg: Vec<ttf::Glyph> = regular.3.iter().map(|(c, w, b)| glyph(*c, *w, b, false)).collect();
    let mut bld: Vec<ttf::Glyph> = bold.3.iter().map(|(c, w, b)| glyph(*c, *w, b, false)).collect();
    for (c, w, b) in &regular.3 {
        if !bold.3.iter().any(|g| g.0 == *c) {
            bld.push(glyph(*c, *w, b, true));
        }
    }
    let mut sml: Vec<ttf::Glyph> = small.3.iter().map(|(c, w, b)| glyph(*c, *w, b, false)).collect();
    for lower in 'a'..='z' {
        let up = lower.to_ascii_uppercase();
        if let Some((_, w, b)) = small.3.iter().find(|g| g.0 == up) {
            if !small.3.iter().any(|g| g.0 == lower) {
                sml.push(glyph(lower, *w, b, false));
            }
        }
    }
    let (rr, rb) = (regular.1 as i32, regular.2 as i32);
    for (file, family, is_bold, rows, base, glyphs) in [
        ("regular", "aArkOS Pixel", false, rr, rb, &reg),
        ("bold", "aArkOS Pixel Bold", true, rr, rb, &bld),
        ("small", "aArkOS Pixel Small", false, small.1 as i32, small.2 as i32, &sml),
    ] {
        let data = ttf::font(family, is_bold, rows, base, glyphs);
        std::fs::write(format!("{out_dir}/aarkos-pixel-{file}.ttf"), data).unwrap();
    }
}

fn art(dir: &str, theme: &HashMap<String, u32>, out_dir: &str) {
    let mut out = String::new();

    let path = format!("{dir}/art/font.txt");
    println!("cargo:rerun-if-changed={path}");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    // face name -> (rows, baseline, glyphs (char, width, row bits))
    let mut faces: Vec<Face> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.is_empty() || line == "#" || line.starts_with("# ") {
            continue;
        }
        let (tok, rest) = line.split_once(' ').unwrap_or_else(|| panic!("{path}:{}: no rows", n + 1));
        if tok == "face" {
            let f: Vec<&str> = rest.split_whitespace().collect();
            faces.push((f[0].to_string(), f[1].parse().unwrap(), f[2].parse().unwrap(), Vec::new()));
            continue;
        }
        let ch = match tok {
            "space" => ' ',
            "hash" => '#',
            t if t.chars().count() == 1 => t.chars().next().unwrap(),
            t => panic!("{path}:{}: not a character: {t}", n + 1),
        };
        let face = faces.last_mut().unwrap_or_else(|| panic!("{path}: glyph before a face"));
        let rows: Vec<&str> = rest.split('/').collect();
        let w = rows[0].len();
        assert!(w <= 16 && rows.iter().all(|r| r.len() == w), "{path}:{}: rows differ in width", n + 1);
        assert!(rows.len() as u32 <= face.1, "{path}:{}: more than {} rows", n + 1, face.1);
        let bits = (0..face.1 as usize)
            .map(|j| {
                rows.get(j).map_or(0, |r| {
                    r.bytes().enumerate().filter(|(_, b)| *b == b'#').fold(0u16, |a, (i, _)| a | 1 << i)
                })
            })
            .collect();
        face.3.push((ch, w, bits));
    }
    pixel_fonts(&faces, out_dir);
    for (name, rows, base, glyphs) in &faces {
        let up = name.to_uppercase();
        writeln!(out, "pub const {up}_ROWS: i32 = {rows};\npub const {up}_BASELINE: i32 = {base};").unwrap();
        writeln!(out, "pub static {up}: &[Glyph] = &[").unwrap();
        for (ch, w, bits) in glyphs {
            writeln!(out, "    Glyph {{ ch: {ch:?}, w: {w}, rows: &{bits:?} }},").unwrap();
        }
        writeln!(out, "];").unwrap();
    }

    let path = format!("{dir}/art/icons.txt");
    println!("cargo:rerun-if-changed={path}");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut letters: Vec<(u8, u32)> = Vec::new();
    let mut icons: Vec<(String, Vec<u8>)> = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("colour ") {
            let f: Vec<&str> = rest.split_whitespace().collect();
            let col = match f[1].strip_prefix("0x") {
                Some(h) => u32::from_str_radix(h, 16).unwrap(),
                None => *theme.get(f[1]).unwrap_or_else(|| panic!("{path}: no theme colour {}", f[1])),
            };
            letters.push((f[0].as_bytes()[0], col));
        } else if let Some(name) = line.strip_prefix("icon ") {
            icons.push((name.trim().to_string(), Vec::new()));
        } else if !line.is_empty() && !line.starts_with('#') {
            let (name, px) = icons.last_mut().unwrap_or_else(|| panic!("{path}: pixels before an icon"));
            assert!(line.len() == 24, "{path}: icon {name}: a row of {} pixels", line.len());
            for b in line.bytes() {
                px.push(if b == b'.' {
                    255
                } else {
                    letters.iter().position(|l| l.0 == b).unwrap_or_else(|| panic!("{path}: icon {name}: colour {}", b as char))
                        as u8
                });
            }
        }
    }
    let pal: Vec<String> = letters.iter().map(|l| format!("0x{:06x}", l.1)).collect();
    writeln!(out, "pub static PALETTE: &[u32] = &[{}];", pal.join(", ")).unwrap();
    let names: String = letters.iter().map(|l| l.0 as char).collect();
    writeln!(out, "/// the letter of each PALETTE colour in icons.txt").unwrap();
    writeln!(out, "pub static LETTERS: &[u8] = b{names:?};").unwrap();
    writeln!(out, "pub static ICONS: &[IconData] = &[").unwrap();
    for (name, px) in &icons {
        assert!(px.len() == 576, "{path}: icon {name}: {} rows", px.len() / 24);
        writeln!(out, "    IconData {{ name: {name:?}, px: &{px:?} }},").unwrap();
    }
    writeln!(out, "];").unwrap();
    std::fs::write(format!("{out_dir}/pocket_art.rs"), out).unwrap();
}
