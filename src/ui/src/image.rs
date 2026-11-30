// SPDX-License-Identifier: GPL-3.0-or-later
//! PNG images (save state thumbnails, box art) into a [`Canvas`], and
//! scaled drawing.

use std::fs::File;
use std::io::{self, BufReader};

use crate::draw::Canvas;

fn invalid<E: std::fmt::Display>(e: E) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}

/// Save a canvas as an RGB PNG file (previews, mockups)
pub fn save_png(c: &Canvas, path: &str) -> io::Result<()> {
    let mut enc = png::Encoder::new(io::BufWriter::new(File::create(path)?), c.w as u32, c.h as u32);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(invalid)?;
    let data: Vec<u8> = c.px.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
    w.write_image_data(&data).map_err(invalid)
}

/// A PNG file as an XRGB8888 canvas (transparency blended over black)
pub fn load_png(path: &str) -> io::Result<Canvas> {
    let mut dec = png::Decoder::new(BufReader::new(File::open(path)?));
    // palette/16-bit/low bit depth -> 8-bit gray/RGB(A)
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info().map_err(invalid)?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).map_err(invalid)?;
    let (w, h) = (info.width as i32, info.height as i32);
    let mut c = Canvas::new(w, h);
    let ch = info.color_type.samples();
    for y in 0..h as usize {
        let row = &buf[y * info.line_size..][..info.line_size];
        for x in 0..w as usize {
            let p = &row[x * ch..][..ch];
            let (r, g, b, a) = match ch {
                1 => (p[0], p[0], p[0], 255),
                2 => (p[0], p[0], p[0], p[1]),
                3 => (p[0], p[1], p[2], 255),
                _ => (p[0], p[1], p[2], p[3]),
            };
            let a = a as u32;
            c.px[y * w as usize + x] =
                (r as u32 * a / 255) << 16 | (g as u32 * a / 255) << 8 | (b as u32 * a / 255);
        }
    }
    Ok(c)
}

impl Canvas {
    /// Draw `src` scaled into the rectangle x,y,w,h (box filter when
    /// shrinking, nearest pixel when enlarging)
    pub fn blit_scaled(&mut self, src: &Canvas, x0: i32, y0: i32, w: i32, h: i32) {
        if w <= 0 || h <= 0 || src.w <= 0 || src.h <= 0 {
            return;
        }
        for dy in 0..h {
            let y = y0 + dy;
            if y < 0 || y >= self.h {
                continue;
            }
            let (sy0, sy1) = (dy * src.h / h, ((dy + 1) * src.h / h).max(dy * src.h / h + 1));
            for dx in 0..w {
                let x = x0 + dx;
                if x < 0 || x >= self.w {
                    continue;
                }
                let (sx0, sx1) = (dx * src.w / w, ((dx + 1) * src.w / w).max(dx * src.w / w + 1));
                let (mut r, mut g, mut b, mut n) = (0u32, 0u32, 0u32, 0u32);
                for sy in sy0..sy1.min(src.h) {
                    for sx in sx0..sx1.min(src.w) {
                        let p = src.px[(sy * src.w + sx) as usize];
                        r += p >> 16 & 0xff;
                        g += p >> 8 & 0xff;
                        b += p & 0xff;
                        n += 1;
                    }
                }
                if n > 0 {
                    self.px[(y * self.w + x) as usize] = (r / n) << 16 | (g / n) << 8 | (b / n);
                }
            }
        }
    }
}
