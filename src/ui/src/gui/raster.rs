// SPDX-License-Identifier: GPL-3.0-or-later
//! egui's triangles on a [`Canvas`], by the CPU: the menus go on a hardware
//! plane (or into a borrowed frame) as before, with no GPU, no Mesa and no
//! window system, so the programs stay small static binaries.
//!
//! egui hands over meshes: triangles whose vertices carry a position (in
//! points), a premultiplied sRGBA colour and a coordinate into a texture
//! (the font atlas, or an image). Each pixel whose centre is inside a
//! triangle gets the colours and texture coordinates mixed by its
//! barycentric weights, the texel multiplied in, and the result laid over
//! the canvas (premultiplied "over", in sRGB as egui's own painters do by
//! default). The pixel centre is moved by a tiny, uneven amount, so a
//! pixel on the edge two triangles share falls in exactly one of them: the
//! two halves of a translucent rectangle are never blended twice along
//! their diagonal.

use std::collections::HashMap;

use egui::epaint::textures::TexturesDelta;
use egui::epaint::{ClippedPrimitive, ImageData, Mesh, Primitive, TextureId, Vertex};
use egui::TextureFilter;

use crate::draw::Canvas;

/// A texture: premultiplied sRGBA texels, row after row
struct Texture {
    w: usize,
    h: usize,
    px: Vec<[u8; 4]>,
    linear: bool,
}

impl Texture {
    #[inline]
    fn texel(&self, x: isize, y: isize) -> [u8; 4] {
        let x = x.clamp(0, self.w as isize - 1) as usize;
        let y = y.clamp(0, self.h as isize - 1) as usize;
        self.px[y * self.w + x]
    }

    /// The texture at u,v (0-1): the nearest texel, or the four around
    /// it mixed (a linear texture)
    fn sample(&self, u: f64, v: f64) -> [u32; 4] {
        let (fx, fy) = (u * self.w as f64 - 0.5, v * self.h as f64 - 0.5);
        if !self.linear {
            let t = self.texel(fx.round() as isize, fy.round() as isize);
            return t.map(u32::from);
        }
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (((fx - x0) * 256.0) as u32, ((fy - y0) * 256.0) as u32);
        let (x0, y0) = (x0 as isize, y0 as isize);
        let (a, b) = (self.texel(x0, y0), self.texel(x0 + 1, y0));
        let (c, d) = (self.texel(x0, y0 + 1), self.texel(x0 + 1, y0 + 1));
        let mut out = [0u32; 4];
        for k in 0..4 {
            let top = a[k] as u32 * (256 - tx) + b[k] as u32 * tx;
            let bot = c[k] as u32 * (256 - tx) + d[k] as u32 * tx;
            out[k] = (top * (256 - ty) + bot * ty + (1 << 15)) >> 16;
        }
        out
    }
}

/// Paints egui's output; keeps the textures egui gave it (the font atlas
/// grows as new glyphs are needed)
#[derive(Default)]
pub struct Painter {
    textures: HashMap<TextureId, Texture>,
}

impl Painter {
    pub fn new() -> Painter {
        Painter::default()
    }

    /// Take the new and changed textures (before painting)
    pub fn set_textures(&mut self, delta: &TexturesDelta) {
        for (id, d) in delta.set.iter().flat_map(|(id, ds)| ds.iter().map(move |d| (id, d))) {
            let ImageData::Color(img) = &d.image;
            let [w, h] = img.resolution();
            let src: Vec<[u8; 4]> = img.pixels().iter().map(|c| c.to_array()).collect();
            let linear = d.options.magnification == TextureFilter::Linear;
            match d.pos {
                None => {
                    self.textures.insert(*id, Texture { w, h, px: src, linear });
                }
                Some([x0, y0]) => {
                    let Some(t) = self.textures.get_mut(id) else { continue };
                    t.linear = linear;
                    for y in 0..h.min(t.h.saturating_sub(y0)) {
                        for x in 0..w.min(t.w.saturating_sub(x0)) {
                            t.px[(y0 + y) * t.w + x0 + x] = src[y * w + x];
                        }
                    }
                }
            }
        }
    }

    /// Drop the textures egui let go of (after painting)
    pub fn free_textures(&mut self, delta: &TexturesDelta) {
        for id in &delta.free {
            self.textures.remove(id);
        }
    }

    /// Paint the primitives on `c`, `ppp` pixels per point
    pub fn paint(&self, c: &mut Canvas, prims: &[ClippedPrimitive], ppp: f32) {
        for p in prims {
            let s = ppp as f64;
            let clip = (
                ((p.clip_rect.min.x as f64 * s).round() as i32).max(0),
                ((p.clip_rect.min.y as f64 * s).round() as i32).max(0),
                ((p.clip_rect.max.x as f64 * s).round() as i32).min(c.w),
                ((p.clip_rect.max.y as f64 * s).round() as i32).min(c.h),
            );
            if clip.0 >= clip.2 || clip.1 >= clip.3 {
                continue;
            }
            match &p.primitive {
                Primitive::Mesh(m) => self.mesh(c, m, s, clip),
                Primitive::Clear(r) => {
                    let x0 = ((r.min.x as f64 * s).round() as i32).max(clip.0);
                    let y0 = ((r.min.y as f64 * s).round() as i32).max(clip.1);
                    let x1 = ((r.max.x as f64 * s).round() as i32).min(clip.2);
                    let y1 = ((r.max.y as f64 * s).round() as i32).min(clip.3);
                    for y in y0..y1 {
                        for x in x0..x1 {
                            let i = (y * c.w + x) as usize;
                            c.px[i] = 0;
                            if let Some(al) = &mut c.alpha {
                                al[i] = 0;
                            }
                        }
                    }
                }
                // no callbacks: nothing of ours paints with the GPU
                Primitive::Callback(_) => {}
            }
        }
    }

    fn mesh(&self, c: &mut Canvas, m: &Mesh, s: f64, clip: (i32, i32, i32, i32)) {
        let tex = self.textures.get(&m.texture_id);
        let mut i = 0;
        let ix = &m.indices;
        while i + 3 <= ix.len() {
            // egui's rectangles (Mesh::add_rect_with_uv: glyphs, images,
            // filled boxes): drawn as one box, no triangles
            if i + 6 <= ix.len() {
                let a = ix[i];
                if ix[i + 1] == a + 1
                    && ix[i + 2] == a + 2
                    && ix[i + 3] == a + 2
                    && ix[i + 4] == a + 1
                    && ix[i + 5] == a + 3
                    && rect(c, &m.vertices[a as usize..a as usize + 4], s, clip, tex)
                {
                    i += 6;
                    continue;
                }
            }
            let t = &ix[i..i + 3];
            let v = [&m.vertices[t[0] as usize], &m.vertices[t[1] as usize], &m.vertices[t[2] as usize]];
            triangle(c, v, s, clip, tex);
            i += 3;
        }
    }
}

/// The texel columns (or rows) of the pixels `p0..p1` of a box whose edges
/// `e0`, `e1` (pixels) map to `t0`, `t1` (0-1) in a texture `n` texels
/// wide: the nearest texel of each pixel's sample point. None: not one
/// texel per whole pixels step (a scaled linear texture: mixed per pixel)
fn texels(p0: i32, p1: i32, e0: f64, e1: f64, t0: f64, t1: f64, n: usize, nudge: f64, linear: bool) -> Option<Vec<usize>> {
    let d = (t1 - t0) / (e1 - e0);
    let at = |p: i32| ((t0 + (p as f64 + nudge - e0) * d) * n as f64 - 0.5).max(-0.5);
    if linear {
        // linear on whole texels at their centres is the nearest texel
        let f = at(p0);
        if (d * n as f64 - 1.0).abs() > 1e-6 || (f - f.round()).abs() > 1e-3 {
            return None;
        }
    }
    Some((p0..p1).map(|p| (at(p).round().max(0.0) as usize).min(n - 1)).collect())
}

/// An axis-aligned box of one colour, its texture straight on it; false:
/// not such a box (drawn as triangles)
fn rect(c: &mut Canvas, v: &[Vertex], s: f64, clip: (i32, i32, i32, i32), tex: Option<&Texture>) -> bool {
    let (a, b, d, e) = (&v[0], &v[1], &v[2], &v[3]);
    let aligned = a.pos.y == b.pos.y
        && a.pos.x == d.pos.x
        && e.pos.x == b.pos.x
        && e.pos.y == d.pos.y
        && a.uv.y == b.uv.y
        && a.uv.x == d.uv.x
        && e.uv.x == b.uv.x
        && e.uv.y == d.uv.y;
    if !aligned || a.color != b.color || a.color != d.color || a.color != e.color {
        return false;
    }
    let (ex0, ex1) = (a.pos.x as f64 * s, e.pos.x as f64 * s);
    let (ey0, ey1) = (a.pos.y as f64 * s, e.pos.y as f64 * s);
    if !(ex0 < ex1 && ey0 < ey1) {
        return ex0.is_finite() && ey0.is_finite() && (ex0 >= ex1 || ey0 >= ey1);
    }
    // the pixels whose sample point is inside, as for the triangles
    let x0 = ((ex0 - NUDGE.0).ceil() as i32).max(clip.0);
    let x1 = ((ex1 - NUDGE.0).ceil() as i32).min(clip.2);
    let y0 = ((ey0 - NUDGE.1).ceil() as i32).max(clip.1);
    let y1 = ((ey1 - NUDGE.1).ceil() as i32).min(clip.3);
    if x0 >= x1 || y0 >= y1 {
        return true;
    }
    let col = a.color.to_array().map(u32::from);
    let white = col == [255; 4];
    let Some(t) = tex else {
        for y in y0..y1 {
            for x in x0..x1 {
                over(c, x, y, col);
            }
        }
        return true;
    };
    let cols = texels(x0, x1, ex0, ex1, a.uv.x as f64, e.uv.x as f64, t.w, NUDGE.0, t.linear);
    let rows = texels(y0, y1, ey0, ey1, a.uv.y as f64, e.uv.y as f64, t.h, NUDGE.1, t.linear);
    let (Some(cols), Some(rows)) = (cols, rows) else {
        return false;
    };
    for (y, ty) in (y0..y1).zip(rows) {
        let line = &t.px[ty * t.w..(ty + 1) * t.w];
        for (x, &tx) in (x0..x1).zip(&cols) {
            let tp = line[tx];
            if tp[3] == 0 && tp[0] == 0 && tp[1] == 0 && tp[2] == 0 {
                continue;
            }
            let px = if white {
                tp.map(u32::from)
            } else {
                let mut o = [0u32; 4];
                for k in 0..4 {
                    o[k] = (col[k] * tp[k] as u32 + 127) / 255;
                }
                o
            };
            over(c, x, y, px);
        }
    }
    true
}

/// Twice the signed area of a,b,p: which side of a→b the point p is on
#[inline]
fn edge(a: (f64, f64), b: (f64, f64), p: (f64, f64)) -> f64 {
    (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
}

/// Where in a pixel it is sampled: its centre, moved a little and unevenly
/// (see the module notes)
const NUDGE: (f64, f64) = (0.5 + 1.17e-4, 0.5 + 0.73e-4);

fn triangle(c: &mut Canvas, v: [&Vertex; 3], s: f64, clip: (i32, i32, i32, i32), tex: Option<&Texture>) {
    let p: [(f64, f64); 3] = v.map(|v| (v.pos.x as f64 * s, v.pos.y as f64 * s));
    let area = edge(p[0], p[1], p[2]);
    if area == 0.0 || !area.is_finite() {
        return;
    }
    let x0 = (p.iter().map(|q| q.0).fold(f64::INFINITY, f64::min).floor() as i32).max(clip.0);
    let x1 = (p.iter().map(|q| q.0).fold(f64::NEG_INFINITY, f64::max).ceil() as i32).min(clip.2);
    let y0 = (p.iter().map(|q| q.1).fold(f64::INFINITY, f64::min).floor() as i32).max(clip.1);
    let y1 = (p.iter().map(|q| q.1).fold(f64::NEG_INFINITY, f64::max).ceil() as i32).min(clip.3);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let col = v.map(|v| v.color.to_array().map(|k| k as f64));
    // one colour and one texel for the whole triangle: no mixing per pixel
    let flat_col = v[0].color == v[1].color && v[1].color == v[2].color;
    let flat_uv = v[0].uv == v[1].uv && v[1].uv == v[2].uv;
    let flat = flat_col && flat_uv;
    let flat_px = if flat { Some(shade(col[0], tex, v[0].uv.x as f64, v[0].uv.y as f64)) } else { None };
    let inv = 1.0 / area;
    for y in y0..y1 {
        for x in x0..x1 {
            let q = (x as f64 + NUDGE.0, y as f64 + NUDGE.1);
            let w0 = edge(p[1], p[2], q) * inv;
            let w1 = edge(p[2], p[0], q) * inv;
            let w2 = edge(p[0], p[1], q) * inv;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                continue;
            }
            let px = match flat_px {
                Some(px) => px,
                None => {
                    let mix = |k: usize| col[0][k] * w0 + col[1][k] * w1 + col[2][k] * w2;
                    let u = v[0].uv.x as f64 * w0 + v[1].uv.x as f64 * w1 + v[2].uv.x as f64 * w2;
                    let vv = v[0].uv.y as f64 * w0 + v[1].uv.y as f64 * w1 + v[2].uv.y as f64 * w2;
                    shade([mix(0), mix(1), mix(2), mix(3)], tex, u, vv)
                }
            };
            over(c, x, y, px);
        }
    }
}

/// A vertex colour times the texel at u,v: premultiplied RGBA, 0-255
#[inline]
fn shade(col: [f64; 4], tex: Option<&Texture>, u: f64, v: f64) -> [u32; 4] {
    let t = tex.map_or([255; 4], |t| t.sample(u, v));
    let mut out = [0u32; 4];
    for k in 0..4 {
        out[k] = ((col[k] * t[k] as f64) / 255.0 + 0.5).clamp(0.0, 255.0) as u32;
    }
    out
}

/// Lay the premultiplied colour `s` over pixel x,y
#[inline]
fn over(c: &mut Canvas, x: i32, y: i32, s: [u32; 4]) {
    let a = s[3];
    if a == 0 && s[0] == 0 && s[1] == 0 && s[2] == 0 {
        return;
    }
    let i = (y * c.w + x) as usize;
    if a >= 255 {
        c.px[i] = s[0].min(255) << 16 | s[1].min(255) << 8 | s[2].min(255);
        if let Some(al) = &mut c.alpha {
            al[i] = 255;
        }
        return;
    }
    let d = c.px[i];
    let keep = 255 - a;
    let ch = |src: u32, sh: u32| (src + ((d >> sh & 0xff) * keep + 127) / 255).min(255);
    c.px[i] = ch(s[0], 16) << 16 | ch(s[1], 8) << 8 | ch(s[2], 0);
    if let Some(al) = &mut c.alpha {
        al[i] = (a + (al[i] as u32 * keep + 127) / 255).min(255) as u8;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::epaint::{Color32, Pos2, Rect};

    fn quad(color: Color32) -> ClippedPrimitive {
        let mut m = Mesh::default();
        m.add_colored_rect(Rect::from_min_max(Pos2::new(2.0, 2.0), Pos2::new(8.0, 6.0)), color);
        ClippedPrimitive { clip_rect: Rect::from_min_max(Pos2::ZERO, Pos2::new(100.0, 100.0)), primitive: Primitive::Mesh(m) }
    }

    #[test]
    fn a_rectangle_covers_its_pixels_once() {
        let mut c = Canvas::transparent(10, 10);
        // half transparent white: a pixel blended twice would be brighter
        Painter::new().paint(&mut c, &[quad(Color32::from_white_alpha(128))], 1.0);
        let al = c.alpha.as_ref().unwrap();
        for y in 0..10 {
            for x in 0..10 {
                let inside = (2..8).contains(&x) && (2..6).contains(&y);
                assert_eq!(al[y * 10 + x], if inside { 128 } else { 0 }, "pixel {x},{y}");
            }
        }
    }

    #[test]
    fn pixels_per_point_scales() {
        let mut c = Canvas::new(20, 20);
        Painter::new().paint(&mut c, &[quad(Color32::from_rgb(255, 0, 0))], 2.0);
        assert_eq!(c.px[(4 * 20 + 4) as usize], 0xff0000);
        assert_eq!(c.px[(11 * 20 + 15) as usize], 0xff0000);
        assert_eq!(c.px[(12 * 20 + 16) as usize], 0);
    }
}
