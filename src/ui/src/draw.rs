// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawing on an XRGB8888 canvas (0x00RRGGBB per pixel, row after row).
//!
//! A canvas can also have an alpha channel ([`Canvas::transparent`]): it is
//! then drawn on as a layer over something the display controller blends
//! in (a hardware plane). `px` holds **premultiplied** colour and `alpha`
//! the coverage; every method here keeps both. Code that writes `px`
//! directly (image blits, wallpaper copies) only belongs on parts that are
//! already opaque.

use crate::font::Font;

#[derive(Clone)]
pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
    /// coverage per pixel (0 = transparent); None: opaque everywhere
    pub alpha: Option<Vec<u8>>,
}

/// `a` + `da` * (1 - `a`), the coverage of a mix (0-255)
#[inline]
fn cover(da: u8, a: u32) -> u8 {
    (a + (da as u32 * (255 - a) + 127) / 255) as u8
}

/// Mix `src` over `dst` with coverage `a` (0-255)
#[inline]
pub fn blend(dst: u32, src: u32, a: u32) -> u32 {
    let rb = ((src & 0xff00ff) * a + (dst & 0xff00ff) * (255 - a)) >> 8;
    let g = ((src & 0x00ff00) * a + (dst & 0x00ff00) * (255 - a)) >> 8;
    (rb & 0xff00ff) | (g & 0x00ff00)
}

impl Canvas {
    pub fn new(w: i32, h: i32) -> Canvas {
        Canvas { w, h, px: vec![0; (w * h) as usize], alpha: None }
    }

    /// A fully transparent layer (see the module notes)
    pub fn transparent(w: i32, h: i32) -> Canvas {
        Canvas { w, h, px: vec![0; (w * h) as usize], alpha: Some(vec![0; (w * h) as usize]) }
    }

    /// One pixel of `col` with coverage `a` (0-255); outside the canvas,
    /// nothing
    #[inline]
    pub fn put(&mut self, x: i32, y: i32, col: u32, a: u32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || a == 0 {
            return;
        }
        let i = (y * self.w + x) as usize;
        let p = &mut self.px[i];
        // premultiplied "over" is the same mix as the opaque one
        *p = if a >= 255 { col } else { blend(*p, col, a) };
        if let Some(al) = &mut self.alpha {
            al[i] = if a >= 255 { 255 } else { cover(al[i], a) };
        }
    }

    /// Fill everything with an opaque colour
    pub fn clear(&mut self, col: u32) {
        self.px.fill(col);
        if let Some(al) = &mut self.alpha {
            al.fill(255);
        }
    }

    /// Make `self` a copy of `src`, alpha included (same size)
    pub fn copy_from(&mut self, src: &Canvas) {
        self.px.copy_from_slice(&src.px);
        match (&mut self.alpha, &src.alpha) {
            (Some(d), Some(s)) => d.copy_from_slice(s),
            (d, s) => *d = s.clone(),
        }
    }

    /// The rectangle x,y,w,h of the canvas (inside it) as a new canvas
    pub fn crop(&self, x0: i32, y0: i32, w: i32, h: i32) -> Canvas {
        let (x0, y0) = (x0.clamp(0, self.w), y0.clamp(0, self.h));
        let (w, h) = (w.min(self.w - x0).max(0), h.min(self.h - y0).max(0));
        let mut c = Canvas::new(w, h);
        let mut al = self.alpha.as_ref().map(|_| vec![0u8; (w * h) as usize]);
        for y in 0..h {
            let s = ((y0 + y) * self.w + x0) as usize;
            let d = (y * w) as usize;
            c.px[d..d + w as usize].copy_from_slice(&self.px[s..s + w as usize]);
            if let (Some(da), Some(sa)) = (&mut al, &self.alpha) {
                da[d..d + w as usize].copy_from_slice(&sa[s..s + w as usize]);
            }
        }
        c.alpha = al;
        c
    }

    /// Pixel `i` as premultiplied ARGB8888 (opaque when there is no alpha)
    #[inline]
    pub fn argb(&self, i: usize) -> u32 {
        let a = self.alpha.as_ref().map_or(255, |al| al[i] as u32);
        a << 24 | (self.px[i] & 0xffffff)
    }

    /// Copy of `src` darkened to a quarter: the background behind a menu
    pub fn dimmed(src: &Canvas) -> Canvas {
        Canvas {
            w: src.w,
            h: src.h,
            px: src.px.iter().map(|p| (p >> 2) & 0x3f3f3f).collect(),
            alpha: None,
        }
    }

    pub fn fill(&mut self, x0: i32, y0: i32, w: i32, h: i32, col: u32) {
        for y in y0.max(0)..(y0 + h).min(self.h) {
            let row = (y * self.w) as usize;
            let (a, b) = (x0.max(0), (x0 + w).min(self.w));
            if a < b {
                self.px[row + a as usize..row + b as usize].fill(col);
                if let Some(al) = &mut self.alpha {
                    al[row + a as usize..row + b as usize].fill(255);
                }
            }
        }
    }

    /// Rectangle mixed over what is below: `a` = opacity 0-255 (panels over
    /// a wallpaper or a game)
    pub fn fill_blend(&mut self, x0: i32, y0: i32, w: i32, h: i32, col: u32, a: u32) {
        for y in y0.max(0)..(y0 + h).min(self.h) {
            for x in x0.max(0)..(x0 + w).min(self.w) {
                self.put(x, y, col, a);
            }
        }
    }

    /// Rectangle with anti-aliased corners of radius `r`
    pub fn rrect(&mut self, x0: i32, y0: i32, w: i32, h: i32, r: i32, col: u32) {
        let r = r.min(w / 2).min(h / 2).max(0);
        for y in 0..h {
            for x in 0..w {
                let dx = if x < r { r - x } else if x >= w - r { x - (w - r - 1) } else { 0 };
                let dy = if y < r { r - y } else if y >= h - r { y - (h - r - 1) } else { 0 };
                let mut a = 255;
                if dx != 0 && dy != 0 {
                    // edge coverage from the squared distance to the corner centre
                    let (d2, rr) = (dx * dx + dy * dy, r * r);
                    if d2 > rr + r {
                        continue;
                    }
                    if d2 > rr - r {
                        a = 255 * (rr + r - d2) / (2 * r);
                    }
                }
                self.put(x0 + x, y0 + y, col, a as u32);
            }
        }
    }

    /// Text with its top-left corner at x,y; returns the pen position after it
    pub fn text(&mut self, f: &mut Font, x: i32, y: i32, col: u32, s: &str) -> i32 {
        let mut pen = x;
        let ascent = f.ascent;
        for ch in s.chars() {
            let g = f.glyph(ch);
            let top = y + ascent - g.ymax;
            for gy in 0..g.h {
                for gx in 0..g.w {
                    let a = g.alpha[(gy * g.w + gx) as usize] as u32;
                    self.put(pen + g.xmin + gx, top + gy, col, a);
                }
            }
            pen += g.adv;
        }
        pen
    }

    pub fn text_right(&mut self, f: &mut Font, x1: i32, y: i32, col: u32, s: &str) {
        let w = f.width(s);
        self.text(f, x1 - w, y, col, s);
    }

    pub fn text_centre(&mut self, f: &mut Font, cx: i32, y: i32, col: u32, s: &str) {
        let w = f.width(s);
        self.text(f, cx - w / 2, y, col, s);
    }

    /// 640x480 PPM (P6) file: previews and tests
    pub fn write_ppm(&self, path: &str) -> std::io::Result<()> {
        let mut out = format!("P6\n{} {}\n255\n", self.w, self.h).into_bytes();
        for p in &self.px {
            out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
        }
        std::fs::write(path, out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_keeps_premultiplied_colour_and_coverage() {
        let mut c = Canvas::transparent(4, 1);
        // a translucent veil, then an opaque panel on part of it
        c.fill_blend(0, 0, 4, 1, 0xff0000, 128);
        c.fill(2, 0, 1, 1, 0x00ff00);
        assert_eq!(c.argb(0) >> 24, 128);
        assert_eq!(c.argb(0) & 0xffffff, 0x7f0000);
        assert_eq!(c.argb(2), 0xff00ff00);
        // anti-aliased text over the opaque panel stays opaque
        c.fill_blend(2, 0, 1, 1, 0x0000ff, 100);
        assert_eq!(c.argb(2) >> 24, 255);
        // over the veil it adds coverage
        c.fill_blend(0, 0, 1, 1, 0x0000ff, 128);
        assert_eq!(c.argb(0) >> 24, 128 + 64);
        let k = c.crop(1, 0, 2, 1);
        assert_eq!((k.w, k.argb(1)), (2, c.argb(2)));
    }

    #[test]
    fn opaque_canvas_is_opaque_argb() {
        let mut c = Canvas::new(2, 1);
        c.clear(0x123456);
        assert_eq!(c.argb(1), 0xff123456);
    }
}
