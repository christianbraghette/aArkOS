// SPDX-License-Identifier: GPL-3.0-or-later
//! The on-screen keyboard: a page of keys ([`Layout::Keyboard`]) over the
//! text typed so far, for what has no other way in (a Wi-Fi password).
//!
//!   1 2 3 4 5 6 7 8 9 0       four rows of ten keys: digits, letters (or
//!   q w e r t y u i o p       capitals, or signs: every printable ASCII
//!   a s d f g h j k l -       character is on one of the three)
//!   z x c v b n m . _ @
//!   [ABC] [#+=] [ Space ] [OK]
//!
//! The d-pad moves (wrapping), A types the key; B deletes the last
//! character (on an empty text: closes, nothing typed), X capitals, Y a
//! space, START done. Done hands the text to `on_done`, whose answer is
//! given by the screen below once this one is closed.

use crate::draw::Canvas;
use crate::theme::*;

use super::art::{self, Face};
use super::page::{Cursor, Item, Layout, Outcome, Page, Response, Screen};
use super::parts::{self, Side};
use super::paint::Frame;

/// The rows of letters, digits and signs; each 10 long
const LOWER: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl-", "zxcvbnm._@"];
const SIGNS: [&str; 4] = ["1234567890", "!\"#$%&'()*", "+,/:;<=>?[", "\\]^`{|}~@_"];

/// The bottom row: (id, span in key columns)
const SPECIALS: [(&str, usize); 4] = [("shift", 2), ("signs", 2), ("space", 4), ("ok", 2)];
pub const COLS: usize = 10;
pub const ROWS: usize = 5;
/// Keys: 4 rows of COLS, then the specials
pub const KEYS: usize = 4 * COLS + SPECIALS.len();

/// Row, first column and span of key `i`
pub fn key_cell(i: usize) -> (usize, usize, usize) {
    if i < 4 * COLS {
        return (i / COLS, i % COLS, 1);
    }
    let k = i - 4 * COLS;
    let col: usize = SPECIALS[..k].iter().map(|s| s.1).sum();
    (4, col, SPECIALS[k].1)
}

/// The key at row `r` that covers column `col`
fn key_at(r: usize, col: usize) -> usize {
    if r < 4 {
        return r * COLS + col.min(COLS - 1);
    }
    (4 * COLS..KEYS).find(|&i| {
        let (_, c, s) = key_cell(i);
        col >= c && col < c + s
    })
    .unwrap_or(KEYS - 1)
}

/// Where `key` (a d-pad direction) goes from key `i`, wrapping
pub fn key_move(i: usize, up: i32, right: i32) -> usize {
    let (r, c, s) = key_cell(i.min(KEYS - 1));
    if right != 0 {
        if r < 4 {
            return r * COLS + (c as i32 + right).rem_euclid(COLS as i32) as usize;
        }
        let k = (i - 4 * COLS) as i32 + right;
        return 4 * COLS + k.rem_euclid(SPECIALS.len() as i32) as usize;
    }
    // the column under the middle of a wide key
    let col = c + (s - 1) / 2;
    let nr = (r as i32 - up).rem_euclid(ROWS as i32) as usize;
    key_at(nr, col)
}

/// What the keyboard is for
#[derive(Clone, Debug, PartialEq)]
pub struct InputSpec {
    /// the page title ("Wi-Fi password")
    pub title: String,
    /// above the text ("HOME NETWORK")
    pub prompt: String,
    /// what is typed at the start
    pub text: String,
    pub min: usize,
    pub max: usize,
}

pub struct Keyboard<A> {
    page: Page,
    spec: InputSpec,
    text: String,
    caps: bool,
    signs: bool,
    on_done: Box<dyn FnMut(String) -> Response<A>>,
}

impl<A> Keyboard<A> {
    pub fn new(spec: InputSpec, on_done: Box<dyn FnMut(String) -> Response<A>>) -> Keyboard<A> {
        let page = Page::new(&spec.title, Layout::Keyboard, Vec::new())
            .hint("B", "Delete", Side::Left)
            .hint("X", "ABC", Side::Centre)
            .hint("START", "Done", Side::Right);
        let mut k = Keyboard { page, text: spec.text.clone(), spec, caps: false, signs: false, on_done };
        k.keys();
        k
    }

    /// The items for the page shown (letters, capitals, signs)
    fn keys(&mut self) {
        let rows = if self.signs { SIGNS } else { LOWER };
        let mut items: Vec<Item> = rows
            .iter()
            .flat_map(|r| r.chars())
            .map(|ch| {
                let ch = if self.caps && !self.signs { ch.to_ascii_uppercase() } else { ch };
                Item::new(&format!("c:{ch}"), &ch.to_string(), super::page::Control::Action)
            })
            .collect();
        for (id, _) in SPECIALS {
            let label = match id {
                "shift" if self.caps => "abc",
                "shift" => "ABC",
                "signs" if self.signs => "abc",
                "signs" => "#+=",
                "space" => "Space",
                _ => "OK",
            };
            items.push(Item::new(id, label, super::page::Control::Action));
        }
        self.page.items = items;
    }

    fn put(&mut self, ch: char) -> Response<A> {
        if self.text.chars().count() >= self.spec.max {
            return Response::Toast(format!("At most {} characters", self.spec.max), SUNSET);
        }
        self.text.push(ch);
        Response::Redraw
    }

    fn done(&mut self) -> Response<A> {
        let n = self.text.chars().count();
        if n < self.spec.min {
            return Response::Toast(format!("At least {} characters", self.spec.min), SUNSET);
        }
        let r = (self.on_done)(self.text.clone());
        Response::PopThen(Box::new(r))
    }
}

impl<A> Screen<A> for Keyboard<A> {
    fn page(&self) -> &Page {
        &self.page
    }
    fn page_mut(&mut self) -> &mut Page {
        &mut self.page
    }

    /// The text field: the prompt, the text (its end when long) and a caret,
    /// the count at the right
    fn draw_info(&mut self, c: &mut Canvas, _sel: usize, (x, y, w, _h): (i32, i32, i32, i32)) -> bool {
        parts::text(c, x + 10, y + 8, &self.spec.prompt.to_uppercase(), LAVENDER, Face::Small, None);
        let count = format!("{} / {}", self.text.chars().count(), self.spec.max);
        parts::text_r(c, x + w - 10, y + 8, &count, LAVENDER, Face::Small, None);
        let (fx, fy, fw) = (x + 8, y + 17, w - 16);
        parts::well(c, fx, fy, fw, 18, LAVENDER);
        let room = fw - 16;
        let mut shown: String = self.text.clone();
        while art::width(Face::Regular, &format!("‹{shown}_")) > room && !shown.is_empty() {
            shown.remove(0);
        }
        let shown = if shown.len() < self.text.len() { format!("‹{shown}") } else { shown };
        let end = parts::text(c, fx + 7, fy + 5, &shown, SNOW, Face::Regular, Some(SHADOW));
        parts::text(c, end, fy + 5, "_", GOLD, Face::Regular, None);
        true
    }

    fn event(&mut self, o: Outcome, _cur: &Cursor) -> Response<A> {
        use super::page::Key;
        match o {
            Outcome::Moved => Response::Redraw,
            Outcome::Back if self.text.is_empty() => Response::Pop,
            Outcome::Back => {
                self.text.pop();
                Response::Redraw
            }
            Outcome::Activate(id) => match id.as_str() {
                "shift" => {
                    self.caps = !self.caps;
                    self.signs = false;
                    self.keys();
                    Response::Redraw
                }
                "signs" => {
                    self.signs = !self.signs;
                    self.keys();
                    Response::Redraw
                }
                "space" => self.put(' '),
                "ok" => self.done(),
                k => match k.strip_prefix("c:").and_then(|s| s.chars().next()) {
                    Some(ch) => self.put(ch),
                    None => Response::None,
                },
            },
            Outcome::Key(Key::X, _) => {
                self.caps = !self.caps;
                self.signs = false;
                self.keys();
                Response::Redraw
            }
            Outcome::Key(Key::Y, _) => self.put(' '),
            Outcome::Key(Key::Start, _) => self.done(),
            _ => Response::None,
        }
    }
}

/// Top of the keys, a key's height and the gap between keys
pub const KEYS_TOP: i32 = 74;
pub const KEY_H: i32 = 24;
pub const GAP: i32 = 3;

/// Draw the keys of a keyboard page (the panel above is the screen's)
pub fn draw_keys(c: &mut Canvas, page: &Page, sel: usize) {
    let kw = (super::W - 16 - GAP * (COLS as i32 - 1)) / COLS as i32;
    let x0 = (super::W - (kw * COLS as i32 + GAP * (COLS as i32 - 1))) / 2;
    for (i, it) in page.items.iter().enumerate().take(KEYS) {
        let (r, col, span) = key_cell(i);
        let x = x0 + col as i32 * (kw + GAP);
        let y = KEYS_TOP + r as i32 * (KEY_H + GAP);
        let w = kw * span as i32 + GAP * (span as i32 - 1);
        let on = i == sel;
        if on {
            Frame::new(parts::sel_fill(y, KEY_H - 2), SNOW).lip(PINK_LIP).radius(2).gloss(SNOW).draw(c, x, y, w, KEY_H);
        } else {
            Frame::new(parts::tile_fill(y, KEY_H - 2), LAVENDER).lip(INDIGO_LIP).radius(2).draw(c, x, y, w, KEY_H);
        }
        let (fg, _) = parts::ink(on);
        let face = if it.label.chars().count() == 1 { Face::Regular } else { Face::Bold };
        parts::text_c(c, x + w / 2, y + 7, &it.label, fg, face, parts::ink_shadow(on));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pocket::page::{Key, Ui};
    use crate::pocket::sound::Sounds;

    #[test]
    fn every_printable_character_is_on_a_key() {
        for ch in ' '..='~' {
            let on = ch == ' ' || LOWER.iter().chain(SIGNS.iter()).any(|r| r.contains(ch.to_ascii_lowercase()));
            assert!(on, "{ch:?} has no key");
        }
        assert!(LOWER.iter().chain(SIGNS.iter()).all(|r| r.chars().count() == COLS));
        assert_eq!(SPECIALS.iter().map(|s| s.1).sum::<usize>(), COLS);
    }

    #[test]
    fn the_cursor_wraps_and_keeps_its_column() {
        // "p" (row 1, col 9) down twice: "-", "@"; down again: OK (cols 8-9)
        let p = COLS + 9;
        assert_eq!(key_move(p, -1, 0), 2 * COLS + 9);
        assert_eq!(key_move(key_move(p, -1, 0), -1, 0), 3 * COLS + 9);
        assert_eq!(key_move(3 * COLS + 9, -1, 0), KEYS - 1);
        // Space (cols 4-7) up: column 5
        assert_eq!(key_move(4 * COLS + 2, 1, 0), 3 * COLS + 5);
        // the top row up: the bottom one; right off the end: the first key
        assert_eq!(key_move(0, 1, 0), 4 * COLS);
        assert_eq!(key_move(9, 0, 1), 0);
        assert_eq!(key_move(KEYS - 1, 0, 1), 4 * COLS);
    }

    #[derive(Debug, PartialEq)]
    enum App {
        Typed(String),
    }

    #[test]
    fn typing_deleting_and_done() {
        let kb: Keyboard<App> = Keyboard::new(
            InputSpec { title: "T".into(), prompt: "P".into(), text: String::new(), min: 2, max: 3 },
            Box::new(|t| Response::App(App::Typed(t))),
        );
        let root = Keyboard::new(
            InputSpec { title: "R".into(), prompt: String::new(), text: String::new(), min: 0, max: 9 },
            Box::new(|_| Response::None),
        );
        let mut ui: Ui<App> = Ui::new(Box::new(root), Canvas::new(1, 1), Sounds::new(false));
        ui.push(Box::new(kb));
        ui.key(Key::A); // "1"
        assert_eq!(ui.key(Key::Start).1, None); // too short
        ui.key(Key::X); // capitals
        ui.key(Key::Down);
        ui.key(Key::A); // "Q"
        ui.key(Key::B); // deletes it
        ui.key(Key::Y); // " "
        let (_, app) = ui.key(Key::Start);
        assert_eq!(app, Some(App::Typed("1 ".into())));
        assert_eq!(ui.depth(), 1);
    }
}
