// SPDX-License-Identifier: GPL-3.0-or-later
//! The menus over the borrowed screen, with the pocket kit: one loop for
//! all of them (the quick menu, the game menu, Settings, Power). The kit
//! moves on the pages and plays their sounds; this loop adds what only the
//! daemon knows: FN closes, the volume keys, the power key, the clock.
//!
//! Drawing: a 320x240 logical canvas shown at 2x. Lease mode: a
//! transparent layer on the overlay plane over the paused program, veiled;
//! borrow mode: the paused frame, scaled down and veiled, under the menu.

use std::cell::RefCell;
use std::rc::Rc;

use ui::draw::Canvas;
use ui::input;
use ui::log;
use ui::pocket::page::{Key, Screen, Ui};
use ui::pocket::paint;
use ui::pocket::registry::Request;
use ui::pocket::sound::Sounds;
use ui::pocket::{self, H, W};
use ui::settings::{PowerKey, Store};

use crate::overlay::Overlay;
use crate::{After, Ev, Sys};

/// Veils of the backdrop, as in the mockups
pub const VEIL_HOME: u32 = 170;
pub const VEIL_GAME: u32 = 150;

/// What the screens of a menu ask of the daemon
#[derive(Debug)]
pub enum Act {
    /// close the menus, then do this
    Close(After),
    /// sleep now (the menus close)
    Suspend,
    /// a provider's request (Settings, plugins)
    Req(Request),
}

impl From<Request> for Act {
    fn from(r: Request) -> Act {
        Act::Req(r)
    }
}

/// The settings shared by the screens of a session (Settings changes them
/// in place)
pub type SharedStore = Rc<RefCell<Store>>;

/// The backdrop of a menu: the paused frame veiled (borrow mode) or a
/// veil on the plane
pub fn backdrop(ov: &Overlay, veil: u32) -> Canvas {
    match ov.orig() {
        Some(frame) => paint::veiled_frame(frame, veil as i32),
        None => paint::veil_layer(veil),
    }
}

/// Run the menus from `root` until they close; what to do then
pub fn run(sys: &mut Sys, ov: &mut Overlay, root: Box<dyn Screen<Act>>, veil: u32, in_game: bool) -> After {
    let plane = ov.orig().is_none();
    let sounds_on = sys.store.borrow().values.menu_sounds;
    let mut ui: Ui<Act> = Ui::new(root, backdrop(ov, veil), Sounds::new(sounds_on));
    let mut logical = if plane { Canvas::transparent(W, H) } else { pocket::canvas() };
    let mut out = if plane { Canvas::transparent(ov.w, ov.h) } else { Canvas::new(ov.w, ov.h) };
    let mut dirty = true;
    let mut status = pocket::status_now();
    ov.stage("view");
    loop {
        if crate::quitting() || sys.gone {
            return After::Nothing;
        }
        if dirty {
            ui.draw(&mut logical, &status);
            paint::present(&logical, &mut out);
            ov.show(&mut sys.disp, &out);
            dirty = false;
        }
        let ev = sys.next(1000, false);
        // the menu sounds setting may have just changed
        let on = sys.store.borrow().values.menu_sounds;
        if ui.sounds.on != on {
            ui.sounds = Sounds::new(on);
        }
        let key = match ev {
            Ev::Gone => return After::Nothing,
            Ev::FnUp if !sys.inp.fn_used() => return After::Nothing,
            Ev::Power(held) => {
                let menu = held || sys.store.borrow().values.power_key == PowerKey::Menu;
                if !menu {
                    sys.suspend();
                    return After::Nothing;
                }
                if ui.top().state_id().as_deref() == Some(crate::power::ID) {
                    ui.select(crate::power::SLEEP, false);
                } else {
                    ui.push(Box::new(crate::power::PowerMenu::new(sys.store.clone(), in_game, None)));
                }
                dirty = true;
                continue;
            }
            Ev::Timeout => {
                // the clock, the About page
                let now = pocket::status_now();
                dirty |= ui.tick() || now.clock != status.clock || now.battery != status.battery;
                status = now;
                continue;
            }
            Ev::Press(k @ (input::KEY_VOLUMEUP | input::KEY_VOLUMEDOWN)) => {
                sys.volume_key(k);
                dirty = true;
                continue;
            }
            Ev::Press(k) => match Key::from_code(k) {
                Some(key) => key,
                None => continue,
            },
            _ => continue,
        };
        let (redraw, act) = ui.key(key);
        dirty |= redraw;
        if ui.left_root() {
            return After::Nothing;
        }
        match act {
            None => {}
            Some(Act::Close(a)) => return a,
            Some(Act::Suspend) => {
                sys.suspend();
                return After::Nothing;
            }
            Some(Act::Req(Request::Action(a))) if a == "retroarch-settings" => {
                return if in_game { After::MenuToggle } else { After::RetroArch };
            }
            // Settings > Tweaks wrote new values: restart to test them
            Some(Act::Req(Request::Action(a))) if a == "reboot" => return After::Run("reboot"),
            Some(Act::Req(Request::CloseMenu)) => return After::Nothing,
            // a plugin's program: over Home only (the frontend runs it once
            // Home has exited); a game keeps the screen
            Some(Act::Req(Request::Run(argv))) if !in_game => return After::Program(argv),
            Some(Act::Req(r)) => {
                log::log(crate::STAGE, &format!("menu: request not handled: {r:?}"));
                let why = if in_game { "Not possible during a game" } else { "Not possible from here" };
                ui.toast(why, ui::theme::SUNSET);
                ui.play(ui::pocket::sound::Sound::Error);
                dirty = true;
            }
        }
    }
}
