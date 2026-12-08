// SPDX-License-Identifier: GPL-3.0-or-later
//! The aArkOS pixel font and icons (src/ui/art/font.txt, icons.txt, turned
//! into tables by build.rs).
//!
//! Text comes in three [`Face`]s: Regular, Bold (font.txt's hand-drawn
//! bold letters, the others Regular with every pixel doubled to the right)
//! and Small (capitals, 5 rows: labels, key caps).
//! Icons are 24x24; [`Icon`] names a built-in one or holds one of a
//! plugin's own.

use std::rc::Rc;

use crate::draw::Canvas;

pub struct Glyph {
    pub ch: char,
    /// width = advance (one column of space is added between glyphs)
    pub w: u8,
    /// one entry per row, bit i = column i
    pub rows: &'static [u16],
}

pub struct IconData {
    pub name: &'static str,
    /// 24x24 indexes into [`PALETTE`], 255 = transparent
    pub px: &'static [u8],
}

include!(concat!(env!("OUT_DIR"), "/pocket_art.rs"));

/// The faces as TrueType fonts (build.rs, build/ttf.rs): families "aArkOS
/// Pixel", "aArkOS Pixel Bold", "aArkOS Pixel Small"; at 10 points (egui)
/// or pixelSize 10 one font pixel is one unit
pub static TTF_REGULAR: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/aarkos-pixel-regular.ttf"));
pub static TTF_BOLD: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/aarkos-pixel-bold.ttf"));
pub static TTF_SMALL: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/aarkos-pixel-small.ttf"));

pub const ICON: i32 = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Regular,
    Bold,
    Small,
}

impl Face {
    fn glyphs(self) -> &'static [Glyph] {
        match self {
            Face::Regular | Face::Bold => REGULAR,
            Face::Small => SMALL,
        }
    }

    /// height of a line of text (descenders included)
    pub fn height(self) -> i32 {
        match self {
            Face::Regular | Face::Bold => REGULAR_ROWS,
            Face::Small => SMALL_ROWS,
        }
    }

}

/// How `ch` is drawn in `face`: its glyph, and whether every pixel is
/// doubled to the right (Bold made from Regular). Its advance: the glyph's
/// width, plus one for a doubled one.
fn shape(face: Face, ch: char) -> (&'static Glyph, bool) {
    if face == Face::Bold {
        if let Some(g) = BOLD.iter().find(|g| g.ch == ch) {
            return (g, false);
        }
        return (glyph(face, ch), true);
    }
    (glyph(face, ch), false)
}

fn advance(face: Face, ch: char) -> i32 {
    let (g, doubled) = shape(face, ch);
    g.w as i32 + 1 + doubled as i32
}

/// The glyph of `ch`; Small has capitals only; unknown characters are "?"
fn glyph(face: Face, ch: char) -> &'static Glyph {
    let g = face.glyphs();
    let find = |c: char| g.iter().find(|x| x.ch == c);
    find(ch)
        .or_else(|| ch.to_uppercase().next().and_then(find))
        .or_else(|| find('?'))
        .or_else(|| find(' '))
        .expect("a face has a space")
}

/// Width of `s` in pixels
pub fn width(face: Face, s: &str) -> i32 {
    let mut w = 0;
    let mut n = 0;
    for ch in s.chars() {
        w += advance(face, ch);
        n += 1;
    }
    if n == 0 {
        0
    } else {
        w - 1
    }
}

/// Draw `s` with its top-left corner at x,y; returns the x after it
pub fn text(c: &mut Canvas, x: i32, y: i32, s: &str, col: u32, face: Face) -> i32 {
    let mut x = x;
    for ch in s.chars() {
        let (g, doubled) = shape(face, ch);
        for (j, bits) in g.rows.iter().enumerate() {
            for i in 0..g.w as i32 {
                if bits & 1 << i != 0 {
                    c.put(x + i, y + j as i32, col, 255);
                    if doubled {
                        c.put(x + i + 1, y + j as i32, col, 255);
                    }
                }
            }
        }
        x += advance(face, ch);
    }
    x - 1
}

/// `s` cut with "…" to fit `max` pixels
pub fn fit(s: &str, max: i32, face: Face) -> String {
    if width(face, s) <= max {
        return s.to_string();
    }
    let mut t: String = s.to_string();
    while !t.is_empty() && width(face, &format!("{t}…")) > max {
        t.pop();
    }
    format!("{}…", t.trim_end())
}

/// Lines of `s` no wider than `max`, broken between words
pub fn wrap(s: &str, max: i32, face: Face) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in s.split_whitespace() {
        let t = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if width(face, &t) > max && !cur.is_empty() {
            lines.push(std::mem::replace(&mut cur, word.to_string()));
        } else {
            cur = t;
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// A 24x24 icon of a plugin: 0x00RRGGBB per pixel, None = transparent
pub struct Pixmap {
    pub px: Vec<Option<u32>>,
}

impl Pixmap {
    /// From the icons.txt notation: 24 rows of 24 letters, with the
    /// letters of the built-in palette ("." transparent)
    pub fn parse(rows: &str) -> Result<Pixmap, String> {
        let rows: Vec<&str> = rows.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        if rows.len() != 24 || rows.iter().any(|r| r.len() != 24) {
            return Err("an icon is 24 rows of 24 letters".into());
        }
        let mut px = Vec::with_capacity(576);
        for r in rows {
            for b in r.bytes() {
                px.push(match b {
                    b'.' => None,
                    _ => Some(*PALETTE.get(letter(b).ok_or(format!("no colour {}", b as char))?).unwrap()),
                });
            }
        }
        Ok(Pixmap { px })
    }
}

/// The palette index of an icons.txt letter
fn letter(b: u8) -> Option<usize> {
    LETTERS.iter().position(|l| *l == b)
}

/// An icon: built in (by name) or a plugin's own
#[derive(Clone)]
pub enum Icon {
    Named(&'static str),
    Own(Rc<Pixmap>),
}

impl Icon {
    pub fn named(name: &str) -> Icon {
        // the name of a built-in one, "cart" when there is none
        Icon::Named(ICONS.iter().find(|i| i.name == name).map_or("cart", |i| i.name))
    }
}

/// Draw `icon` with its top-left corner at x,y
pub fn icon(c: &mut Canvas, x: i32, y: i32, icon: &Icon) {
    match icon {
        Icon::Named(n) => {
            let d = ICONS.iter().find(|i| i.name == *n).unwrap_or(&ICONS[0]);
            for (k, p) in d.px.iter().enumerate() {
                if *p != 255 {
                    c.put(x + k as i32 % ICON, y + k as i32 / ICON, PALETTE[*p as usize], 255);
                }
            }
        }
        Icon::Own(p) => {
            for (k, col) in p.px.iter().enumerate() {
                if let Some(col) = col {
                    c.put(x + k as i32 % ICON, y + k as i32 / ICON, *col, 255);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_icon_uses_the_built_in_letters() {
        let rows = format!("{}\n", "k".repeat(24)).repeat(24);
        assert_eq!(Pixmap::parse(&rows).unwrap().px[0], Some(crate::theme::SHADOW));
        assert!(Pixmap::parse("k").is_err());
    }

    #[test]
    fn text_measures() {
        assert_eq!(width(Face::Regular, ""), 0);
        assert_eq!(width(Face::Regular, "A"), 5);
        assert_eq!(width(Face::Regular, "AA"), 11);
        assert_eq!(width(Face::Bold, "AA"), 13);
        // a hand-drawn bold letter: its own width, nothing doubled
        assert_eq!(width(Face::Bold, "m"), 7);
        assert_eq!(width(Face::Bold, "mA"), 14);
        assert_eq!(width(Face::Small, "ok"), width(Face::Small, "OK"));
        assert_eq!(fit("Game Boy Advance", width(Face::Regular, "Game B…"), Face::Regular), "Game B…");
        assert_eq!(wrap("one two three", width(Face::Regular, "one two"), Face::Regular), ["one two", "three"]);
    }

    #[test]
    fn every_system_icon_exists_or_falls_back() {
        assert!(matches!(Icon::named("gba"), Icon::Named("gba")));
        assert!(matches!(Icon::named("no-such-system"), Icon::Named("cart")));
    }
}
