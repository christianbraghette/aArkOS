// SPDX-License-Identifier: GPL-3.0-or-later
//! The menus over the borrowed screen: one loop for all of them (the quick
//! menu, the game menu, Settings, Power). egui draws the pages in the
//! aArkOS pixel look ([`ui::gui::pages`]), egui-pad moves the focus with
//! the d-pad, A and B; this loop adds what only the daemon knows: FN
//! closes, the volume keys, the power key, the clock.
//!
//! Drawing: a 640x480 page (320x240 points at 2x), centred. Lease mode: a
//! transparent layer on the overlay plane over the paused program, veiled;
//! borrow mode: the paused frame, scaled down and veiled, under the menu.

use std::cell::RefCell;
use std::rc::Rc;

use ui::draw::Canvas;
use ui::gui::pages::Pages;
use ui::input;
use ui::log;
use ui::pocket::page::{Key, Screen};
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
    let mut pages: Pages<Act> = Pages::new(root, Sounds::new(sounds_on));
    // the menus are drawn at 2x into a 640x480 page, centred on the screen
    let page = |plane| if plane { Canvas::transparent(2 * W, 2 * H) } else { Canvas::new(2 * W, 2 * H) };
    let mut back = page(plane);
    paint::present(&backdrop(ov, veil), &mut back);
    let mut work = page(plane);
    let mut out = if plane { Canvas::transparent(ov.w, ov.h) } else { Canvas::new(ov.w, ov.h) };
    let mut dirty = true;
    let mut status = pocket::status_now();
    ov.stage("view");
    loop {
        if crate::quitting() || sys.gone {
            return After::Nothing;
        }
        if dirty {
            dirty = false;
            // egui answers a button in the frame after it; a frame that
            // moves the focus or opens a screen asks for another
            let mut act = None;
            for _ in 0..10 {
                work.copy_from(&back);
                let (again, a) = pages.frame(&mut sys.gui, &mut work, &status);
                act = act.or(a);
                if !again {
                    break;
                }
            }
            if pages.left_root() {
                return After::Nothing;
            }
            if let Some(a) = act {
                if let Some(after) = answer(sys, &mut pages, a, in_game) {
                    return after;
                }
                dirty = true;
                continue;
            }
            centre(&work, &mut out);
            ov.show(&mut sys.disp, &out);
        }
        let ev = sys.next(1000, false);
        // the menu sounds setting may have just changed
        let on = sys.store.borrow().values.menu_sounds;
        if pages.sounds.on != on {
            pages.sounds = Sounds::new(on);
        }
        match ev {
            Ev::Gone => return After::Nothing,
            Ev::FnUp if !sys.inp.fn_used() => return After::Nothing,
            Ev::Power(held) => {
                let menu = held || sys.store.borrow().values.power_key == PowerKey::Menu;
                if !menu {
                    sys.suspend();
                    return After::Nothing;
                }
                if pages.top().state_id().as_deref() == Some(crate::power::ID) {
                    pages.select(crate::power::SLEEP);
                } else {
                    pages.push(Box::new(crate::power::PowerMenu::new(sys.store.clone(), in_game, None)));
                }
                dirty = true;
            }
            Ev::Timeout => {
                // the clock, the About page
                let now = pocket::status_now();
                dirty |= pages.tick() || now.clock != status.clock || now.battery != status.battery;
                status = now;
            }
            Ev::Press(k @ (input::KEY_VOLUMEUP | input::KEY_VOLUMEDOWN)) => {
                sys.volume_key(k);
                dirty = true;
            }
            // the d-pad, A and B: egui-pad's, for the next frame
            Ev::Press(k) if pages.button(&sys.gui, k) => dirty = true,
            Ev::Press(k) => {
                let Some(key) = Key::from_code(k) else { continue };
                let (redraw, act) = pages.key(key);
                dirty |= redraw;
                if pages.left_root() {
                    return After::Nothing;
                }
                if let Some(a) = act {
                    if let Some(after) = answer(sys, &mut pages, a, in_game) {
                        return after;
                    }
                    dirty = true;
                }
            }
            _ => {}
        }
    }
}

/// Do what a screen asked; Some: the menus close, then this
fn answer(sys: &mut Sys, pages: &mut Pages<Act>, act: Act, in_game: bool) -> Option<After> {
    Some(match act {
        Act::Close(a) => a,
        Act::Suspend => {
            sys.suspend();
            After::Nothing
        }
        Act::Req(Request::Action(a)) if a == "retroarch-settings" => {
            if in_game {
                After::MenuToggle
            } else {
                After::RetroArch
            }
        }
        // Settings > Tweaks wrote new values: restart to test them
        Act::Req(Request::Action(a)) if a == "reboot" => After::Run("reboot"),
        Act::Req(Request::CloseMenu) => After::Nothing,
        // a plugin's program: over Home only (the frontend runs it once
        // Home has exited); a game keeps the screen
        Act::Req(Request::Run(argv)) if !in_game => After::Program(argv),
        Act::Req(r) => {
            log::log(crate::STAGE, &format!("menu: request not handled: {r:?}"));
            let why = if in_game { "Not possible during a game" } else { "Not possible from here" };
            pages.toast(why, ui::theme::SUNSET);
            pages.play(ui::pocket::sound::Sound::Error);
            return None;
        }
    })
}

/// The 640x480 page in the middle of the screen (the same size: as it is)
fn centre(page: &Canvas, out: &mut Canvas) {
    if page.w == out.w && page.h == out.h {
        out.copy_from(page);
        return;
    }
    let (ox, oy) = ((out.w - page.w) / 2, (out.h - page.h) / 2);
    for y in 0..page.h {
        let qy = oy + y;
        if qy < 0 || qy >= out.h {
            continue;
        }
        for x in 0..page.w {
            let qx = ox + x;
            if qx < 0 || qx >= out.w {
                continue;
            }
            let (i, o) = ((y * page.w + x) as usize, (qy * out.w + qx) as usize);
            out.px[o] = page.px[i];
            if let Some(oa) = &mut out.alpha {
                oa[o] = page.alpha.as_ref().map_or(255, |a| a[i]);
            }
        }
    }
}
