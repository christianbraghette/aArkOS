// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawing on an XRGB8888 canvas (0x00RRGGBB per pixel, row after row).

use crate::font::Font;

#[derive(Clone)]
pub struct Canvas {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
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
        Canvas { w, h, px: vec![0; (w * h) as usize] }
    }

    #[inline]
    fn put(&mut self, x: i32, y: i32, col: u32, a: u32) {
        if x < 0 || y < 0 || x >= self.w || y >= self.h || a == 0 {
            return;
        }
        let p = &mut self.px[(y * self.w + x) as usize];
        *p = if a >= 255 { col } else { blend(*p, col, a) };
    }

    pub fn clear(&mut self, col: u32) {
        self.px.fill(col);
    }

    /// Copy of `src` darkened to a quarter: the background behind a menu
    pub fn dimmed(src: &Canvas) -> Canvas {
        Canvas {
            w: src.w,
            h: src.h,
            px: src.px.iter().map(|p| (p >> 2) & 0x3f3f3f).collect(),
        }
    }

    pub fn fill(&mut self, x0: i32, y0: i32, w: i32, h: i32, col: u32) {
        for y in y0.max(0)..(y0 + h).min(self.h) {
            let row = (y * self.w) as usize;
            let (a, b) = (x0.max(0), (x0 + w).min(self.w));
            if a < b {
                self.px[row + a as usize..row + b as usize].fill(col);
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
