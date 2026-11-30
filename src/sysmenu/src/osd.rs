// SPDX-License-Identifier: GPL-3.0-or-later
//! The volume pop-up (docs/mockups/pocket 07): the volume keys outside the
//! menus.
//!
//! Lease mode: the pop-up is drawn on the cursor plane over whatever runs,
//! which is not paused, and taken away 1 s after the last key
//! (display.rs). Inside the menus it shows over them the same way.
//!
//! Borrow mode (risk R1 in plan-phase2): drawing into the frame of a
//! running program would last until its next page flip, so the pop-up
//! borrows the screen like the menus (tty1 paused) and closes 1 s after the
//! last press.

use std::time::{Duration, Instant};

use ui::draw::Canvas;
use ui::input;
use ui::pocket::{paint, parts, W};

use crate::display::Display;
use crate::overlay::Overlay;
use crate::{Ev, Sys};

const SHOW: Duration = Duration::from_secs(1);

/// Where parts::osd draws, in logical pixels: its frame and the shadow
/// under it
const RECT: (i32, i32, i32, i32) = ((W - 150) / 2, 8, 150, 28);

/// The pop-up as a small transparent layer (logical pixels) and its place
/// on the screen (screen pixels, for a `sw` x `sh` screen)
fn layer(label: &str, pct: i32, sw: i32, sh: i32) -> (Canvas, i32, i32) {
    let (x, y, w, h) = RECT;
    let mut c = Canvas::transparent(W, y + h);
    parts::osd(&mut c, label, pct);
    let l = c.crop(x, y, w, h);
    // the logical screen is centred at 2x on the panel
    let (ox, oy) = ((sw - 2 * W) / 2, (sh - 2 * ui::pocket::H) / 2);
    (l, ox + 2 * x, oy + 2 * y)
}

/// Lease mode: show the pop-up on the cursor plane (its key already
/// applied); `t0`: the key press, for the timing line
pub fn popup(disp: &mut Display, label: &str, pct: i32, t0: Instant) {
    let Some((sw, sh)) = disp.leases.as_ref().map(|l| (l.master.w, l.master.h)) else { return };
    let (l, x, y) = layer(label, pct, sw, sh);
    let mut c = Canvas::transparent(2 * l.w, 2 * l.h);
    paint::present(&l, &mut c);
    let drawn = t0.elapsed().as_millis();
    match disp.popup(&c, x, y) {
        Ok(()) => ui::log::log(
            crate::STAGE,
            &format!("pop-up timing (ms): drawn {drawn}, shown {}", t0.elapsed().as_millis()),
        ),
        Err(e) => ui::log::log(crate::STAGE, &format!("display: cursor plane: {e}")),
    }
}

/// How the pop-up ended
pub enum End {
    Done,
    /// FN tapped meanwhile: the menu opens on the same borrowed screen
    Menu,
    /// the power key meanwhile (held or not)
    Power(bool),
}

/// Borrow mode: the pop-up (its first key already applied), until it
/// times out
pub fn run(sys: &mut Sys, ov: &mut Overlay) -> End {
    let mut bright = sys.inp.fn_held();
    let mut last = Instant::now();
    let mut canvas = Canvas::new(ov.w, ov.h);
    loop {
        if crate::quitting() || sys.gone {
            return End::Done;
        }
        if let Some(orig) = ov.orig() {
            canvas.copy_from(orig);
        }
        let (label, pct) = {
            let v = &sys.store.borrow().values;
            if bright {
                ("Brightness", v.brightness)
            } else {
                ("Volume", v.volume)
            }
        };
        let (l, x, y) = layer(label, pct, ov.w, ov.h);
        paint::present_over(&l, &mut canvas, x, y);
        ov.show(&mut sys.disp, &canvas);
        let left = SHOW.saturating_sub(last.elapsed());
        if left.is_zero() {
            return End::Done;
        }
        match sys.next(left.as_millis() as i32 + 1, false) {
            Ev::Press(k @ (input::KEY_VOLUMEUP | input::KEY_VOLUMEDOWN)) => {
                bright = sys.inp.fn_held();
                sys.volume_key(k);
                last = Instant::now();
            }
            Ev::FnUp if !sys.inp.fn_used() => return End::Menu,
            Ev::Power(held) => return End::Power(held),
            // another button: the pop-up is in the way
            Ev::Press(_) | Ev::Gone => return End::Done,
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn popup_sits_at_the_top_centre() {
        let (l, x, y) = layer("Volume", 60, 640, 480);
        assert_eq!((l.w, l.h, x, y), (150, 28, 170, 16));
        // the frame is opaque, the corners are not
        assert_eq!(l.argb(0) >> 24, 0);
        assert_eq!(l.argb(10 * 150 + 5) >> 24, 255);
    }
}
