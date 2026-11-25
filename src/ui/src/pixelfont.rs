// SPDX-License-Identifier: GPL-3.0-or-later
//! Text in RetroArch's RGUI bitmap font (pixel art, 5x10 glyphs) drawn at
//! an integer scale: at 2x on the 640x480 screen it looks exactly like RGUI
//! (320x240) shown full screen.
//!
//! [`Typeface`] lets the same drawing code use either this font or the
//! DejaVu fonts ([`Font`]).

use crate::draw::Canvas;
use crate::font::Font;
use crate::pixelfont_data::{BASELINE, BITMAP, BYTES, HEIGHT, WIDTH};

/// A font that can measure and draw a string
pub trait Typeface {
    /// width of `s` in pixels
    fn width(&mut self, s: &str) -> i32;
    /// height of a line (top of the tallest glyph to the bottom of the lowest)
    fn line_height(&self) -> i32;
    /// draw `s` with its top-left corner at x,y; returns the pen position
    fn draw(&mut self, c: &mut Canvas, x: i32, y: i32, col: u32, s: &str) -> i32;
}

impl Typeface for Font {
    fn width(&mut self, s: &str) -> i32 {
        Font::width(self, s)
    }
    fn line_height(&self) -> i32 {
        self.height
    }
    fn draw(&mut self, c: &mut Canvas, x: i32, y: i32, col: u32, s: &str) -> i32 {
        c.text(self, x, y, col, s)
    }
}

/// The RGUI font at `scale` (2 on the R36S)
pub struct PixelFont {
    pub scale: i32,
}

/// Latin-1 code of a character; the few others the UI uses are mapped to
/// look-alikes
fn code(ch: char) -> usize {
    match ch {
        '›' => b'>' as usize,
        '‹' => b'<' as usize,
        '…' => b'.' as usize,
        '–' | '—' => b'-' as usize,
        c if (c as u32) < 256 => c as usize,
        _ => b'?' as usize,
    }
}

impl PixelFont {
    pub fn new(scale: i32) -> PixelFont {
        PixelFont { scale }
    }

    /// distance from the top of a line to the baseline
    pub fn ascent(&self) -> i32 {
        BASELINE * self.scale
    }
}

impl Typeface for PixelFont {
    fn width(&mut self, s: &str) -> i32 {
        // one empty column between glyphs, none after the last
        let n = s.chars().count() as i32;
        if n == 0 {
            0
        } else {
            (n * (WIDTH + 1) - 1) * self.scale
        }
    }

    fn line_height(&self) -> i32 {
        HEIGHT * self.scale
    }

    fn draw(&mut self, c: &mut Canvas, x: i32, y: i32, col: u32, s: &str) -> i32 {
        let k = self.scale;
        let mut pen = x;
        for ch in s.chars() {
            let g = &BITMAP[code(ch) * BYTES..][..BYTES];
            for gy in 0..HEIGHT {
                for gx in 0..WIDTH {
                    let bit = (gx + gy * WIDTH) as usize;
                    if g[bit >> 3] & (1 << (bit & 7)) != 0 {
                        c.fill(pen + gx * k, y + gy * k, k, k, col);
                    }
                }
            }
            pen += (WIDTH + 1) * k;
        }
        pen - k
    }
}

impl Canvas {
    /// Draw `s` with any [`Typeface`]; returns the pen position after it
    pub fn draw_text(&mut self, f: &mut dyn Typeface, x: i32, y: i32, col: u32, s: &str) -> i32 {
        f.draw(self, x, y, col, s)
    }
}
