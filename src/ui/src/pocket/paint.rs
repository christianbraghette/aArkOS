// SPDX-License-Identifier: GPL-3.0-or-later
//! The drawing primitives of the pocket look, on the 320x240 logical
//! canvas: pixel-rounded shapes, dithered gradients, the frame every part
//! sits in, the background (wallpaper, vaporwave floor, snow), and the 2x
//! scale to the panel.

use crate::draw::Canvas;
use crate::image::load_png;
use crate::theme::*;

use super::{H, W};

/// Rows cut from each corner of a shape, by radius
fn corners(r: i32) -> &'static [i32] {
    match r {
        0 => &[],
        1 => &[1],
        2 => &[2, 1],
        3 => &[3, 1, 1],
        _ => &[4, 2, 1, 1],
    }
}

const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

/// What a shape is filled with
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fill {
    Solid(u32),
    /// a vertical gradient over rows y0..y0+h through 2 or 3 theme colours,
    /// ordered-dithered between neighbours: no new colours (pixel art, like
    /// the splash sky)
    Gradient { y0: i32, h: i32, stops: [u32; 3], n: usize },
}

impl Fill {
    pub fn gradient(y0: i32, h: i32, stops: &[u32]) -> Fill {
        let mut s = [stops[0]; 3];
        s[..stops.len()].copy_from_slice(stops);
        Fill::Gradient { y0, h, stops: s, n: stops.len() - 1 }
    }

    #[inline]
    pub fn at(&self, x: i32, y: i32) -> u32 {
        match *self {
            Fill::Solid(c) => c,
            Fill::Gradient { y0, h, stops, n } => {
                let t = ((y - y0) as f64 / (h - 1).max(1) as f64).clamp(0.0, 1.0) * n as f64;
                let i = (t as usize).min(n - 1);
                let f = t - i as f64;
                if f * 16.0 > BAYER[(y & 3) as usize][(x & 3) as usize] as f64 + 0.5 {
                    stops[i + 1]
                } else {
                    stops[i]
                }
            }
        }
    }
}

impl From<u32> for Fill {
    fn from(c: u32) -> Fill {
        Fill::Solid(c)
    }
}

/// A box with pixel-rounded corners of radius `r` (0-4)
pub fn shape(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, r: i32, fill: impl Into<Fill>) {
    let fill = fill.into();
    let cut = corners(r);
    let n = cut.len() as i32;
    for j in 0..h {
        let inset = if j < n {
            cut[j as usize]
        } else if h - 1 - j < n {
            cut[(h - 1 - j) as usize]
        } else {
            0
        };
        match fill {
            Fill::Solid(col) => c.fill(x + inset, y + j, w - 2 * inset, 1, col),
            _ => {
                for xx in x + inset..x + w - inset {
                    c.put(xx, y + j, fill.at(xx, y + j), 255);
                }
            }
        }
    }
}

/// The box everything sits in: a 1-px border, a 2-px lip at the bottom (it
/// looks pressed out of the screen), a hard drop shadow, and optionally a
/// highlight under the top edge (shiny plastic) and a dot texture
#[derive(Clone, Copy)]
pub struct Frame {
    pub fill: Fill,
    pub border: u32,
    pub lip: Option<u32>,
    pub r: i32,
    pub shadow: bool,
    pub gloss: Option<u32>,
    pub dots: Option<u32>,
}

impl Frame {
    pub fn new(fill: impl Into<Fill>, border: u32) -> Frame {
        Frame { fill: fill.into(), border, lip: Some(DEEP), r: 3, shadow: true, gloss: None, dots: None }
    }
    pub fn lip(mut self, lip: u32) -> Frame {
        self.lip = Some(lip);
        self
    }
    pub fn radius(mut self, r: i32) -> Frame {
        self.r = r;
        self
    }
    pub fn gloss(mut self, col: u32) -> Frame {
        self.gloss = Some(col);
        self
    }
    pub fn dots(mut self, col: u32) -> Frame {
        self.dots = Some(col);
        self
    }
    pub fn flat(mut self) -> Frame {
        self.shadow = false;
        self
    }

    pub fn draw(&self, c: &mut Canvas, x: i32, y: i32, w: i32, h: i32) {
        let r = self.r;
        if self.shadow {
            shape(c, x, y + 2, w, h, r, SHADOW);
        }
        shape(c, x, y, w, h, r, self.border);
        let inner = (r - 1).max(0);
        match self.lip {
            Some(lip) => {
                shape(c, x + 1, y + 1, w - 2, h - 2, inner, lip);
                shape(c, x + 1, y + 1, w - 2, h - 4, inner, self.fill);
            }
            None => shape(c, x + 1, y + 1, w - 2, h - 2, inner, self.fill),
        }
        if let Some(g) = self.gloss {
            c.fill(x + r + 1, y + 1, w - 2 * r - 2, 1, g);
        }
        if let Some(d) = self.dots {
            dots(c, x, y, w, h, |_| d);
        }
    }
}

/// The dot texture of a panel: one pixel every 4, colour by row
pub fn dots(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, col: impl Fn(i32) -> u32) {
    let mut yy = y + 4;
    while yy < y + h - 5 {
        let mut xx = x + 4;
        while xx < x + w - 4 {
            c.put(xx, yy, col(yy), 255);
            xx += 4;
        }
        yy += 4;
    }
}

/// A 9-px sparkle (a plus with longer arms) centred on x,y
pub fn shine(c: &mut Canvas, x: i32, y: i32, col: u32) {
    for (dx, dy) in [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1), (0, -2), (0, 2), (-2, 0), (2, 0)] {
        c.put(x + dx, y + dy, col, 255);
    }
}

/// Mix a rectangle toward `col`, `a` = 0-255 (veils)
pub fn veil(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, col: u32, a: i32) {
    for yy in y.max(0)..(y + h).min(c.h) {
        for xx in x.max(0)..(x + w).min(c.w) {
            let i = (yy * c.w + xx) as usize;
            let p = c.px[i];
            let mix = |s: u32| {
                let (d, t) = ((p >> s & 255) as i32, (col >> s & 255) as i32);
                (d + ((t - d) * a).div_euclid(255)) as u32
            };
            c.px[i] = mix(16) << 16 | mix(8) << 8 | mix(0);
        }
    }
}

/// The wallpaper (RetroArch's, 320x240 pixel art)
pub const WALLPAPER: &str = "/usr/share/r36s/rgui/aarkos-wallpaper.png";
/// The horizon of the wallpaper's lake: the vaporwave floor starts there
pub const HORIZON: i32 = 150;
/// How much the wallpaper is pulled toward NIGHT
pub const VEIL: i32 = 60;

/// The background of every full screen, drawn once and kept: the wallpaper
/// (AARKOS_WALLPAPER: another file; plain NIGHT if it can't be read)
/// lightly veiled, the vaporwave floor from the horizon down and a few
/// snowflakes (as in RetroArch's menu theme)
pub fn background() -> Canvas {
    let mut c = Canvas::new(W, H);
    let path = std::env::var("AARKOS_WALLPAPER").unwrap_or_else(|_| WALLPAPER.to_string());
    match load_png(&path) {
        Ok(img) => c.blit_scaled(&img, 0, 0, W, H),
        Err(_) => c.clear(NIGHT),
    }
    veil(&mut c, 0, 0, W, H, NIGHT, VEIL);
    floor(&mut c, HORIZON);
    snow(&mut c);
    c
}

/// The vaporwave floor (the same as the splash's and RetroArch's
/// wallpaper, tools/make-splash.py floor()): a perspective wireframe from
/// the horizon down, horizontal lines closer together toward it, 33 lines
/// fanning out from under it; PINK lines fading smoothly into PURPLE
/// toward the horizon (fade()), over INDIGO into NIGHT
pub fn floor(c: &mut Canvas, horizon: i32) {
    let fh = H - horizon;
    shape(c, 0, horizon, W, fh, 0, Fill::gradient(horizon, fh, &[INDIGO, NIGHT, NIGHT]));
    let col = |y: i32| fade(horizon, y);
    for i in 1..30 {
        let y = horizon + (f64::from(i * i) * 0.55) as i32;
        if y >= H {
            break;
        }
        c.fill(0, y, W, 1, col(y));
    }
    c.fill(0, horizon, W, 1, col(horizon));
    let cx = W / 2;
    for i in -16..=16 {
        line(c, cx + i * 6, horizon, cx + i * 60, H, &col);
    }
}

/// The colour of the floor's lines at row y: PURPLE at the horizon into
/// PINK_LIP, then PINK at the bottom (as tools/make-splash.py fade(), the
/// same rounding, so that the splash and Home match pixel for pixel)
fn fade(horizon: i32, y: i32) -> u32 {
    let t = f64::from(y - horizon) / f64::from(H - horizon);
    let (a, b, f) = if t < 0.45 { (PURPLE, PINK_LIP, t / 0.45) } else { (PINK_LIP, PINK, (t - 0.45) / 0.55) };
    let f = f.clamp(0.0, 1.0);
    let ch = |c: u32, s: u32| f64::from(c >> s & 255);
    [16u32, 8, 0]
        .iter()
        .map(|&s| ((ch(a, s) + (ch(b, s) - ch(a, s)) * f + 0.5) as u32) << s)
        .sum()
}

/// A line from x0,y0 to x1,y1 (Bresenham), each pixel coloured by its row
fn line(c: &mut Canvas, mut x0: i32, mut y0: i32, x1: i32, y1: i32, col: &dyn Fn(i32) -> u32) {
    let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
    let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
    let mut err = dx + dy;
    loop {
        c.put(x0, y0, col(y0), 255);
        if x0 == x1 && y0 == y1 {
            return;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x0 += sx;
        }
        if e2 <= dx {
            err += dx;
            y0 += sy;
        }
    }
}

/// 70 snowflakes at fixed places (the same every time)
pub fn snow(c: &mut Canvas) {
    let mut seed: u64 = 7;
    for _ in 0..70 {
        seed = (seed * 1103515245 + 12345) & 0x7fff_ffff;
        let (x, y) = ((seed % W as u64) as i32, ((seed >> 9) % H as u64) as i32);
        c.put(x, y, if seed & 0x100 != 0 { SNOW } else { LAVENDER }, 255);
        if seed & 0x600 == 0 {
            c.put(x + 1, y, SNOW, 255);
        }
    }
}

/// An image in a SNOW 1-px frame with a shadow, scaled into w x h
pub fn framed_image(c: &mut Canvas, x: i32, y: i32, w: i32, h: i32, img: &Canvas) {
    shape(c, x - 1, y + 1, w + 2, h + 2, 1, SHADOW);
    shape(c, x - 1, y - 1, w + 2, h + 2, 1, SNOW);
    c.blit_scaled(img, x, y, w, h);
}

/// Copy the logical canvas to the panel at 2x, centred (alpha too: a layer
/// over a game stays a layer)
pub fn present(logical: &Canvas, out: &mut Canvas) {
    let (ox, oy) = ((out.w - 2 * logical.w) / 2, (out.h - 2 * logical.h) / 2);
    for y in 0..logical.h {
        for x in 0..logical.w {
            let i = (y * logical.w + x) as usize;
            let p = logical.px[i];
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (qx, qy) = (ox + 2 * x + dx, oy + 2 * y + dy);
                if qx < 0 || qy < 0 || qx >= out.w || qy >= out.h {
                    continue;
                }
                let o = (qy * out.w + qx) as usize;
                out.px[o] = p;
                if let (Some(oa), Some(la)) = (&mut out.alpha, &logical.alpha) {
                    oa[o] = la[i];
                } else if let Some(oa) = &mut out.alpha {
                    oa[o] = 255;
                }
            }
        }
    }
}

/// Draw a small logical layer at 2x onto `out` at x,y (screen pixels):
/// its transparent pixels leave `out` as it is (a pop-up over a frame)
pub fn present_over(layer: &Canvas, out: &mut Canvas, x: i32, y: i32) {
    for ly in 0..layer.h {
        for lx in 0..layer.w {
            let i = (ly * layer.w + lx) as usize;
            let a = layer.alpha.as_ref().map_or(255, |al| al[i] as u32);
            if a == 0 {
                continue;
            }
            // un-premultiply for Canvas::put (which mixes a plain colour)
            let p = layer.px[i];
            let un = |s: u32| ((p >> s & 255) * 255 / a).min(255);
            let col = un(16) << 16 | un(8) << 8 | un(0);
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                out.put(x + 2 * lx + dx, y + 2 * ly + dy, col, a);
            }
        }
    }
}

/// A logical canvas holding `frame` (any size) scaled down to 320x240 and
/// veiled toward NIGHT by `a` (0-255): the backdrop of a menu over a game
pub fn veiled_frame(frame: &Canvas, a: i32) -> Canvas {
    let mut c = Canvas::new(W, H);
    c.blit_scaled(frame, 0, 0, W, H);
    veil(&mut c, 0, 0, W, H, NIGHT, a);
    c
}

/// A transparent logical layer, NIGHT at coverage `a`: the backdrop of a
/// menu on a hardware plane over the running program
pub fn veil_layer(a: u32) -> Canvas {
    let mut c = Canvas::transparent(W, H);
    c.fill_blend(0, 0, W, H, NIGHT, a);
    c
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers_go_over_frames() {
        let mut l = Canvas::transparent(2, 1);
        l.fill(1, 0, 1, 1, 0xffffff);
        let mut o = Canvas::new(4, 2);
        o.clear(0x123456);
        present_over(&l, &mut o, 0, 0);
        assert_eq!(o.px, vec![0x123456, 0x123456, 0xffffff, 0xffffff, 0x123456, 0x123456, 0xffffff, 0xffffff]);
    }

    #[test]
    fn shapes_have_stepped_corners() {
        let mut c = Canvas::new(8, 8);
        shape(&mut c, 0, 0, 8, 8, 2, 0xffffff);
        assert_eq!(c.px[0], 0); // corner cut
        assert_eq!(c.px[1], 0);
        assert_eq!(c.px[2], 0xffffff);
        assert_eq!(c.px[8], 0); // row 1: one pixel cut
        assert_eq!(c.px[9], 0xffffff);
        assert_eq!(c.px[(7 * 8 + 1) as usize], 0);
    }

    #[test]
    fn gradients_only_use_their_colours() {
        let g = Fill::gradient(0, 10, &[1, 2, 3]);
        assert_eq!(g.at(0, 0), 1);
        assert_eq!(g.at(3, 9), 3);
        for y in 0..10 {
            for x in 0..4 {
                assert!([1, 2, 3].contains(&g.at(x, y)));
            }
        }
    }

    #[test]
    fn present_doubles_pixels() {
        let mut l = Canvas::new(2, 1);
        l.px[1] = 5;
        let mut o = Canvas::new(4, 2);
        present(&l, &mut o);
        assert_eq!(o.px, vec![0, 0, 5, 5, 0, 0, 5, 5]);
    }
}
