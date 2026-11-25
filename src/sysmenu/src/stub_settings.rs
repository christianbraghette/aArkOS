// SPDX-License-Identifier: GPL-3.0-or-later
//! Stand-in for agent C's settings_ui.rs (same public API) until the merge:
//! a placeholder screen that B closes.

use ui::draw::Canvas;
use ui::input::{self, Event, Input};
use ui::settings::Store;
use ui::style::Style;
use ui::theme::LAVENDER;
use ui::widgets as w;

#[allow(dead_code)] // the stand-in uses less than C's screens
pub struct Ctx<'a> {
    pub canvas: &'a mut Canvas,
    pub present: &'a mut dyn FnMut(&Canvas),
    pub inp: &'a mut Input,
    pub style: &'a mut Style,
    pub store: &'a mut Store,
    pub wallpaper: Option<&'a Canvas>,
    pub in_game: bool,
}

pub enum Exit {
    Back,
    RetroArchSettings,
    Quit,
}

pub fn run(ctx: &mut Ctx) -> Exit {
    loop {
        w::background(ctx.canvas, ctx.wallpaper);
        w::header(ctx.canvas, ctx.style, "Settings");
        w::footer(ctx.canvas, ctx.style, "Not here yet", LAVENDER, &[("X", "RetroArch"), ("B", "back")]);
        (ctx.present)(ctx.canvas);
        match ctx.inp.next(-1) {
            Event::Gone => return Exit::Quit,
            Event::Press(input::BTN_B) => return Exit::Back,
            Event::Press(input::BTN_X) => return Exit::RetroArchSettings,
            _ => {}
        }
    }
}
