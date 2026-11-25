// SPDX-License-Identifier: GPL-3.0-or-later
//! The typefaces of the UI, chosen by the "font" setting: RetroArch's RGUI
//! pixel font (one size, at 2x) or DejaVu Sans (four sizes).

use std::io;

use crate::font::{self, Font, BOLD, REGULAR};
use crate::pixelfont::{PixelFont, Typeface};
use crate::settings::FontStyle;

pub struct Style {
    /// screen and panel titles
    pub title: Box<dyn Typeface>,
    /// list entries
    pub item: Box<dyn Typeface>,
    /// values, details, footer labels
    pub small: Box<dyn Typeface>,
    /// letters in the button badges
    pub tiny: Box<dyn Typeface>,
    pub font: FontStyle,
    /// line heights, kept apart: they are needed while a typeface is
    /// borrowed for drawing
    pub lh_title: i32,
    pub lh_item: i32,
    pub lh_small: i32,
    pub lh_tiny: i32,
}

impl Style {
    pub fn load(font: FontStyle) -> io::Result<Style> {
        let (title, item, small, tiny): (
            Box<dyn Typeface>,
            Box<dyn Typeface>,
            Box<dyn Typeface>,
            Box<dyn Typeface>,
        ) = match font {
            FontStyle::Pixel => (
                Box::new(PixelFont::new(2)),
                Box::new(PixelFont::new(2)),
                Box::new(PixelFont::new(2)),
                Box::new(PixelFont::new(2)),
            ),
            FontStyle::Smooth => {
                let regular = font::load_file(REGULAR)?;
                let bold = font::load_file(BOLD)?;
                (
                    Box::new(Font::new(&bold, 24.0)?),
                    Box::new(Font::new(&regular, 20.0)?),
                    Box::new(Font::new(&regular, 15.0)?),
                    Box::new(Font::new(&bold, 13.0)?),
                )
            }
        };
        let mut s = Style {
            lh_title: title.line_height(),
            lh_item: item.line_height(),
            lh_small: small.line_height(),
            lh_tiny: tiny.line_height(),
            title,
            item,
            small,
            tiny,
            font,
        };
        s.warm();
        Ok(s)
    }

    /// The pixel font: one size, so titles are drawn bold by hand
    pub fn pixel(&self) -> bool {
        self.font == FontStyle::Pixel
    }

    /// Render the printable ASCII glyphs now, so that the first frame of a
    /// menu doesn't wait for them
    pub fn warm(&mut self) {
        let ascii: String = (' '..='~').collect();
        for f in [&mut self.title, &mut self.item, &mut self.small, &mut self.tiny] {
            f.width(&ascii);
            f.width("›‹…·");
        }
    }
}
