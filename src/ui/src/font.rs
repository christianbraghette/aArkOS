// SPDX-License-Identifier: GPL-3.0-or-later
//! Anti-aliased text with the DejaVu fonts, rasterized by fontdue and
//! cached per glyph.
//!
//! The fonts are read from /usr/share/aarkos/fonts (installed by build.sh);
//! the environment variable AARKOS_FONTS points elsewhere (previews on a PC,
//! e.g. /usr/share/fonts/truetype/dejavu).

use std::collections::HashMap;
use std::io;

pub const FONT_DIR: &str = "/usr/share/aarkos/fonts";
pub const REGULAR: &str = "DejaVuSans.ttf";
pub const BOLD: &str = "DejaVuSans-Bold.ttf";

pub struct Glyph {
    pub w: i32,
    pub h: i32,
    /// left side bearing
    pub xmin: i32,
    /// top of the bitmap above the baseline
    pub ymax: i32,
    pub adv: i32,
    pub alpha: Vec<u8>,
}

pub struct Font {
    font: fontdue::Font,
    size: f32,
    /// line height and baseline position from the top of the line
    pub height: i32,
    pub ascent: i32,
    cache: HashMap<char, Glyph>,
}

/// Bytes of one of the font files (REGULAR, BOLD)
pub fn load_file(name: &str) -> io::Result<Vec<u8>> {
    let dir = std::env::var("AARKOS_FONTS").unwrap_or_else(|_| FONT_DIR.to_string());
    std::fs::read(format!("{dir}/{name}"))
}

impl Font {
    /// `size` in pixels (em size)
    pub fn new(data: &[u8], size: f32) -> io::Result<Font> {
        let font = fontdue::Font::from_bytes(data, fontdue::FontSettings::default())
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        let lm = font
            .horizontal_line_metrics(size)
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "no line metrics"))?;
        Ok(Font {
            font,
            size,
            height: (lm.ascent - lm.descent).ceil() as i32,
            ascent: lm.ascent.round() as i32,
            cache: HashMap::new(),
        })
    }

    /// Load REGULAR or BOLD at `size` pixels
    pub fn open(name: &str, size: f32) -> io::Result<Font> {
        Font::new(&load_file(name)?, size)
    }

    pub fn glyph(&mut self, ch: char) -> &Glyph {
        let (font, size) = (&self.font, self.size);
        self.cache.entry(ch).or_insert_with(|| {
            let (m, alpha) = font.rasterize(ch, size);
            Glyph {
                w: m.width as i32,
                h: m.height as i32,
                xmin: m.xmin,
                ymax: m.ymin + m.height as i32,
                adv: m.advance_width.round() as i32,
                alpha,
            }
        })
    }

    pub fn width(&mut self, s: &str) -> i32 {
        s.chars().map(|c| self.glyph(c).adv).sum()
    }
}
