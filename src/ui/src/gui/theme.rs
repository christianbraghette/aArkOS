// SPDX-License-Identifier: GPL-3.0-or-later
//! The aArkOS pixel look for egui: the pocket kit's art on egui's widgets.
//!
//! - Fonts: the pixel faces as TrueType ([`art::TTF_REGULAR`]...), built
//!   so that at [`SIZE`] points one font pixel is one point. Proportional
//!   is Regular; the families "bold" and "small" are the other two faces.
//!   Hinting and sub-pixel placement are off: the glyphs are squares on
//!   whole pixels.
//! - Visuals: the colours of rootfs/theme/aarkos.theme, square corners, no
//!   soft shadows, no feathering (edges stay hard).
//! - [`Skin`]: the pocket parts (frames, tiles, the selected sunset, the
//!   switches, the blocks of a level, key caps) drawn by the pocket
//!   functions themselves into textures of their exact size, painted
//!   pixel for pixel (NEAREST) where a widget is. Text is egui's, with the
//!   pixel fonts, at the same places as in the pocket kit.
//!
//! Coordinates are the pocket kit's (320x240 points, two pixels each):
//! everything lands on whole points.

use std::collections::HashMap;
use std::sync::Arc;

use egui::epaint::text::{FontData, FontDefinitions, FontFamily, FontTweak};
use egui::{pos2, vec2, Color32, ColorImage, Context, FontId, Painter, Rect, TextStyle, TextureHandle, TextureOptions};

use crate::draw::Canvas;
use crate::pocket::art::{self, Face};
use crate::theme::*;

/// The size of the pixel fonts: one font pixel per point
pub const SIZE: f32 = 10.0;

pub fn col(c: u32) -> Color32 {
    Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
}

pub fn col_a(c: u32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied((c >> 16) as u8, (c >> 8) as u8, c as u8, a)
}

pub fn font(face: Face) -> FontId {
    let family = match face {
        Face::Regular => FontFamily::Proportional,
        Face::Bold => FontFamily::Name("bold".into()),
        Face::Small => FontFamily::Name("small".into()),
    };
    FontId::new(SIZE, family)
}

/// Fonts and visuals of the pixel look
pub fn install(ctx: &Context) {
    let tweak = FontTweak { hinting: Some(false), subpixel_binning: Some(false), ..FontTweak::default() };
    let mut f = FontDefinitions::empty();
    for (name, data) in [("regular", art::TTF_REGULAR), ("bold", art::TTF_BOLD), ("small", art::TTF_SMALL)] {
        f.font_data.insert(name.into(), Arc::new(FontData::from_static(data).tweak(tweak.clone())));
    }
    f.families.insert(FontFamily::Proportional, vec!["regular".into()]);
    f.families.insert(FontFamily::Monospace, vec!["regular".into()]);
    f.families.insert(FontFamily::Name("bold".into()), vec!["bold".into(), "regular".into()]);
    f.families.insert(FontFamily::Name("small".into()), vec!["small".into(), "regular".into()]);
    ctx.set_fonts(f);
    ctx.tessellation_options_mut(|t| {
        t.feathering = false;
        t.round_text_to_pixels = true;
    });
    ctx.all_styles_mut(|s| {
        s.animation_time = 0.0;
        for (style, id) in s.text_styles.iter_mut() {
            *id = match style {
                TextStyle::Heading => font(Face::Bold),
                TextStyle::Small => font(Face::Small),
                _ => font(Face::Regular),
            };
        }
        let v = &mut s.visuals;
        v.dark_mode = true;
        v.override_text_color = Some(col(SNOW));
        v.panel_fill = col(NIGHT);
        v.window_fill = col(NIGHT);
        v.extreme_bg_color = col(DEEP);
        v.faint_bg_color = col(LAKE);
        v.hyperlink_color = col(GOLD);
        v.warn_fg_color = col(GOLD);
        v.error_fg_color = col(SUNSET);
        v.selection.bg_fill = col(PINK);
        v.selection.stroke.color = col(NIGHT);
        v.window_stroke.color = col(SNOW);
        v.window_shadow = egui::Shadow::NONE;
        v.popup_shadow = egui::Shadow::NONE;
        v.window_corner_radius = egui::CornerRadius::ZERO;
        v.menu_corner_radius = egui::CornerRadius::ZERO;
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.corner_radius = egui::CornerRadius::ZERO;
            w.expansion = 0.0;
        }
        v.widgets.noninteractive.bg_fill = col(NIGHT);
        v.widgets.noninteractive.fg_stroke.color = col(SNOW);
        v.widgets.inactive.bg_fill = col(INDIGO);
        v.widgets.inactive.weak_bg_fill = col(INDIGO);
        v.widgets.inactive.fg_stroke.color = col(SNOW);
        for w in [&mut v.widgets.hovered, &mut v.widgets.active] {
            w.bg_fill = col(PINK);
            w.weak_bg_fill = col(PINK);
            w.fg_stroke.color = col(NIGHT);
            w.bg_stroke.color = col(SNOW);
        }
    });
}

// --- text ---------------------------------------------------------------------

/// Text with its top-left corner at x,y (as [`art::text`]) and an optional
/// shadow one point below; returns the x after it
pub fn text(p: &Painter, x: i32, y: i32, s: &str, c: u32, face: Face, shadow: Option<u32>) -> i32 {
    if s.is_empty() {
        return x;
    }
    if let Some(sh) = shadow {
        p.text(pos2(x as f32, y as f32 + 1.0), egui::Align2::LEFT_TOP, s, font(face), col(sh));
    }
    p.text(pos2(x as f32, y as f32), egui::Align2::LEFT_TOP, s, font(face), col(c));
    x + art::width(face, s)
}

pub fn text_c(p: &Painter, cx: i32, y: i32, s: &str, c: u32, face: Face, shadow: Option<u32>) {
    text(p, cx - art::width(face, s) / 2, y, s, c, face, shadow);
}

pub fn text_r(p: &Painter, x1: i32, y: i32, s: &str, c: u32, face: Face, shadow: Option<u32>) {
    text(p, x1 - art::width(face, s), y, s, c, face, shadow);
}

// --- the parts ------------------------------------------------------------------

/// Room around a part for what it draws outside its box (drop shadows,
/// sparkles)
const MARGIN: i32 = 4;

/// Frames a part is kept without being painted (a menu opened again soon
/// finds its parts)
pub const KEEP: u64 = 600;

/// The pocket parts as textures, made once and kept while they are used
/// (a part not painted for [`KEEP`] frames is let go)
#[derive(Default)]
pub struct Skin {
    parts: HashMap<String, (TextureHandle, u64)>,
    /// frames painted so far
    frame: u64,
    layers: HashMap<String, TextureHandle>,
}

impl Skin {
    /// Paint the part `key` with its box at x,y,w,h: `draw` draws it on a
    /// canvas of its own, with the box at the x,y it is given. The
    /// texture starts on a multiple of 4 (the dither of the gradients and
    /// the dots of the panels follow the screen grid), so the same part at
    /// another place mod 4 is another texture.
    pub fn part(&mut self, p: &Painter, key: &str, x: i32, y: i32, w: i32, h: i32, draw: impl FnOnce(&mut Canvas, i32, i32)) {
        let (x0, y0) = ((x - MARGIN).div_euclid(4) * 4, (y - MARGIN).div_euclid(4) * 4);
        let (lx, ly) = (x - x0, y - y0);
        let (tw, th) = (lx + w + MARGIN, ly + h + MARGIN);
        let key = format!("{key}@{lx},{ly},{w},{h}");
        let ctx = p.ctx().clone();
        let entry = self.parts.entry(key.clone()).or_insert_with(|| {
            let mut c = Canvas::transparent(tw, th);
            draw(&mut c, lx, ly);
            (ctx.load_texture(key, image(&c), TextureOptions::NEAREST), 0)
        });
        entry.1 = self.frame;
        let r = Rect::from_min_size(pos2(x0 as f32, y0 as f32), vec2(tw as f32, th as f32));
        p.image(entry.0.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }

    /// A whole-screen layer drawn by the pocket kit (it changes every
    /// time: one texture per name, written again)
    pub fn layer(&mut self, p: &Painter, name: &str, c: &Canvas) {
        let img = image(c);
        let t = match self.layers.get_mut(name) {
            Some(t) => {
                t.set(img, TextureOptions::NEAREST);
                t.clone()
            }
            None => {
                let t = p.ctx().load_texture(name, img, TextureOptions::NEAREST);
                self.layers.insert(name.to_string(), t.clone());
                t
            }
        };
        let r = Rect::from_min_size(pos2(0.0, 0.0), vec2(c.w as f32, c.h as f32));
        p.image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }

    /// After a frame: the parts not painted lately are let go
    pub fn sweep(&mut self) {
        self.frame += 1;
        let now = self.frame;
        self.parts.retain(|_, (_, last)| now - *last <= KEEP);
    }
}

/// A transparent canvas as an egui image (premultiplied, as the canvas is)
pub fn image(c: &Canvas) -> ColorImage {
    let px = match &c.alpha {
        Some(al) => c
            .px
            .iter()
            .zip(al)
            .map(|(p, a)| Color32::from_rgba_premultiplied((p >> 16) as u8, (p >> 8) as u8, *p as u8, *a))
            .collect(),
        None => c.px.iter().map(|p| Color32::from_rgb((p >> 16) as u8, (p >> 8) as u8, *p as u8)).collect(),
    };
    ColorImage::new([c.w as usize, c.h as usize], px)
}
