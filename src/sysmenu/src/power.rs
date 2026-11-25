// SPDX-License-Identifier: GPL-3.0-or-later
//! The power key and the power menu (docs/mockups 05).
//!
//! A short press does what the "Power key" setting says (sleep, or this
//! menu); holding the key for a second opens the menu from anywhere. The
//! press that wakes the device up is delivered after the resume: it is
//! ignored until the uptime that /usr/libexec/r36s/suspend writes to
//! /run/r36s-resumed.

use ui::draw::Canvas;
use ui::input::{self, BTN_A};
use ui::settings::PowerKey;
use ui::style::Style;
use ui::theme::*;
use ui::widgets as w;

use crate::overlay::Overlay;
use crate::{After, Ev, Sys};

const RESUMED: &str = "/run/r36s-resumed";
pub const VEIL: u32 = 170;
const ITEMS: [&str; 4] = ["Sleep", "Reboot", "Power off", "Cancel"];

fn first_num(path: &str) -> Option<f64> {
    std::fs::read_to_string(path).ok()?.split_whitespace().next()?.parse().ok()
}

/// The press belongs to the wake-up (see suspend)
pub fn waking_press() -> bool {
    match (first_num("/proc/uptime"), first_num(RESUMED)) {
        (Some(now), Some(until)) => now < until,
        _ => false,
    }
}

/// The power key while a menu is open: the power menu (None: it was
/// cancelled, the menu below stays), or sleep (the menus close)
pub fn key(sys: &mut Sys, ov: &mut Overlay, held: bool) -> Option<After> {
    if held || sys.store.values.power_key == PowerKey::Menu {
        run(sys, ov)
    } else {
        sys.suspend();
        Some(After::Nothing)
    }
}

pub fn draw(c: &mut Canvas, s: &mut Style, bg: &Canvas, sel: usize) {
    c.px.copy_from_slice(&bg.px);
    let (pw, ph) = (300, 230);
    let (px, py) = ((c.w - pw) / 2, (c.h - ph) / 2);
    let cx = c.w / 2;
    w::panel(c, px, py, pw, ph, 16);
    w::title(c, s, cx, py + 16, "Power");
    let mut y = py + 56;
    for (i, it) in ITEMS.iter().enumerate() {
        w::choice(c, s, px + 14, y, pw - 28, w::PILL, it, i == sel);
        y += 40;
    }
    w::text_c(c, &mut *s.small, cx, py + ph + 14, LAVENDER, "Hold POWER to open this menu anywhere");
}

/// The power menu until a choice; None: Cancel (back to what was below)
pub fn run(sys: &mut Sys, ov: &mut Overlay) -> Option<After> {
    let mut sel = 0;
    let mut canvas = Canvas::new(ov.orig.w, ov.orig.h);
    loop {
        if crate::quitting() || sys.gone {
            return Some(After::Nothing);
        }
        draw(&mut canvas, &mut sys.style, ov.veiled(VEIL), sel);
        ov.show(&canvas);
        let key = match sys.next(-1, false) {
            Ev::Gone => return Some(After::Nothing),
            Ev::FnUp if !sys.inp.fn_used() => return None,
            // held again: already here; short: sleep if that is its job
            Ev::Power(false) if sys.store.values.power_key == PowerKey::Sleep => {
                sys.suspend();
                return Some(After::Nothing);
            }
            Ev::Press(k) => k,
            _ => continue,
        };
        match key {
            input::BTN_B => return None,
            input::BTN_UP => sel = (sel + ITEMS.len() - 1) % ITEMS.len(),
            input::BTN_DOWN => sel = (sel + 1) % ITEMS.len(),
            input::KEY_VOLUMEUP | input::KEY_VOLUMEDOWN => sys.volume_key(key),
            BTN_A => {
                return match sel {
                    0 => {
                        // the game stays paused while the device sleeps
                        sys.suspend();
                        Some(After::Nothing)
                    }
                    1 => Some(After::Run("reboot")),
                    2 => Some(After::Run("poweroff")),
                    _ => None,
                }
            }
            _ => {}
        }
    }
}
