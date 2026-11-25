// SPDX-License-Identifier: GPL-3.0-or-later
//! Turns the colour lines of the aArkOS theme file (rootfs/theme/aarkos.theme,
//! "NAME = 0xRRGGBB") into the constants of `ui::theme`; the comment lines
//! just above a colour become its documentation.

use std::fmt::Write;

fn main() {
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let path = format!("{dir}/../../rootfs/theme/aarkos.theme");
    println!("cargo:rerun-if-changed={path}");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let mut out = String::new();
    let mut doc: Vec<&str> = Vec::new();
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
        doc.clear();
    }
    let dest = format!("{}/theme.rs", std::env::var("OUT_DIR").unwrap());
    std::fs::write(dest, out).unwrap();
}
