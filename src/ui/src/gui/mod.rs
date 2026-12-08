// SPDX-License-Identifier: GPL-3.0-or-later
//! The egui front end (feature `gui`): egui draws the menus, egui-pad
//! moves the focus with the R36S buttons, [`raster`] puts the result on a
//! [`Canvas`] (a hardware plane, or a borrowed frame).
//!
//! The buttons come from [`crate::input`] as before (with its key repeat,
//! and the gamepad grabbed while a menu is open): [`Gui::button`] turns the
//! ones egui-pad knows into its actions. egui-pad's own gamepad support
//! (gilrs) is left out: it would open the gamepad a second time, and the
//! grab would keep it from seeing anything.
//!
//! A frame is drawn only when something happened (a button, a tick):
//! animations are off, so nothing runs while the screen stands still.

pub mod pages;
pub mod raster;
pub mod theme;

use std::time::Instant;

use egui::{Context, RawInput, Rect, Vec2, ViewportId, ViewportInfo};
use egui_pad::{Action, Direction, EguiPad, PadConfig};

use crate::draw::Canvas;
use crate::input::*;
use crate::pocket::art::Face;

pub use egui;
pub use egui_pad;

pub struct Gui {
    pub ctx: Context,
    painter: raster::Painter,
    /// screen pixels per egui point
    ppp: f32,
    start: Instant,
    /// the pocket parts as textures, kept from one menu to the next
    skin: theme::Skin,
    /// passes not painted in a row (see [`Gui::frame`])
    skipped: u8,
}

/// What a frame asks for
pub struct Frame {
    /// egui wants another frame at once (a layout that settles, focus
    /// moved by egui-pad after the pass)
    pub again: bool,
    /// this pass was painted (a pass egui runs again at once is not)
    pub painted: bool,
}

impl Gui {
    /// A front end for a screen of w x h pixels, `ppp` pixels per point
    pub fn new(ppp: f32) -> Gui {
        let ctx = Context::default();
        let mut pad = PadConfig::default();
        // the pages scroll their rows themselves, a row at a time
        pad.injector.scroll_to_focus = false;
        pad.injector.tooltip_on_focus = false;
        // LEFT/RIGHT change a row's value at once (as the pocket kit did),
        // not after an A that starts adjusting
        pad.injector.slider_mode = egui_pad::SliderMode::Direct;
        EguiPad::install(&ctx, pad);
        theme::install(&ctx);
        Gui { ctx, painter: raster::Painter::new(), ppp, start: Instant::now(), skin: theme::Skin::default(), skipped: 0 }
    }

    /// The egui-pad action of an R36S button, if it has one
    pub fn action(code: u16) -> Option<Action> {
        Some(match code {
            BTN_UP => Action::Navigate(Direction::Up),
            BTN_DOWN => Action::Navigate(Direction::Down),
            BTN_LEFT => Action::Navigate(Direction::Left),
            BTN_RIGHT => Action::Navigate(Direction::Right),
            BTN_A => Action::Activate,
            BTN_B => Action::Back,
            _ => return None,
        })
    }

    /// A button pressed: queued for the next frame. False: not one of
    /// egui-pad's (the program handles it)
    pub fn button(&self, code: u16) -> bool {
        match Gui::action(code) {
            Some(a) => {
                EguiPad::push_action(&self.ctx, a);
                true
            }
            None => false,
        }
    }

    /// Lay out every character of the pixel faces once: egui draws a
    /// glyph into its atlas the first time it is used, and the first menu
    /// would wait for all of them
    pub fn warm_up(&mut self) {
        let all: String = (' '..='~').chain("‹›…°×".chars()).collect();
        let mut c = Canvas::new(2, 2);
        self.frame(&mut c, |ui, _| {
            for face in [Face::Regular, Face::Bold, Face::Small] {
                ui.painter().text(egui::Pos2::ZERO, egui::Align2::LEFT_TOP, &all, theme::font(face), egui::Color32::WHITE);
            }
        });
    }

    /// Run `ui` for one frame and paint it on `c` (its whole size); `ui`
    /// gets the [`theme::Skin`] to paint the pocket parts with
    pub fn frame(&mut self, c: &mut Canvas, mut ui: impl FnMut(&mut egui::Ui, &mut theme::Skin)) -> Frame {
        let size = Vec2::new(c.w as f32 / self.ppp, c.h as f32 / self.ppp);
        let mut raw = RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)),
            time: Some(self.start.elapsed().as_secs_f64()),
            focused: true,
            ..RawInput::default()
        };
        raw.viewports.insert(
            ViewportId::ROOT,
            ViewportInfo { native_pixels_per_point: Some(self.ppp), focused: Some(true), ..ViewportInfo::default() },
        );
        let skin = &mut self.skin;
        let before = self.ctx.memory(|m| m.focused());
        let mut out = self.ctx.run_ui(raw, |u| ui(u, skin));
        self.skin.sweep();
        self.painter.set_textures(&out.textures_delta);
        // egui-pad moves the focus at the end of a pass: a pass that moved
        // it drew the focus where it was, and runs again
        let moved = self.ctx.memory(|m| m.focused()) != before;
        let again = moved || out.viewport_output.get(&ViewportId::ROOT).is_some_and(|v| v.repaint_delay.is_zero());
        // a pass that runs again at once is not painted: the next one is
        // (never two in a row)
        if again && self.skipped == 0 {
            self.skipped = 1;
        } else {
            self.skipped = 0;
            let prims = self.ctx.tessellate(std::mem::take(&mut out.shapes), out.pixels_per_point);
            self.painter.paint(c, &prims, out.pixels_per_point);
        }
        self.painter.free_textures(&out.textures_delta);
        // handled (egui checks that nobody drops it unread)
        out.textures_delta.clear();
        Frame { again, painted: self.skipped == 0 }
    }
}
