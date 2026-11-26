// SPDX-License-Identifier: GPL-3.0-or-later
//! The volume pop-up (docs/mockups 11): the volume keys outside the menus.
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
use ui::style::Style;
use ui::widgets as w;

use crate::display::Display;
use crate::overlay::Overlay;
use crate::{Ev, Sys};

const SHOW: Duration = Duration::from_secs(1);

/// The rectangle widgets::osd draws on a `sw` wide screen: the 320x46
/// pill at y 16 and its 2 px border
fn rect(sw: i32) -> (i32, i32, i32, i32) {
    ((sw - 320) / 2 - 2, 14, 324, 50)
}

/// Lease mode: show the pop-up on the cursor plane (its key already
/// applied); `t0`: the key press, for the timing line
pub fn popup(disp: &mut Display, s: &mut Style, label: &str, pct: i32, t0: Instant) {
    let Some(sw) = disp.leases.as_ref().map(|l| l.master.w) else { return };
    let (x, y, pw, ph) = rect(sw);
    // drawn where widgets::osd puts it, then only its rectangle is kept
    let mut c = Canvas::transparent(sw, y + ph);
    w::osd(&mut c, s, label, pct);
    let c = c.crop(x, y, pw, ph);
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
        let v = &sys.store.values;
        let (label, pct) = if bright { ("Brightness", v.brightness) } else { ("Volume", v.volume) };
        w::osd(&mut canvas, &mut sys.style, label, pct);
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
    fn popup_rectangle_holds_the_osd_panel() {
        // widgets::osd: 320x46 at ((640-320)/2, 16), border 2 px
        assert_eq!(rect(640), (158, 14, 324, 50));
    }
}
