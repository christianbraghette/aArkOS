// SPDX-License-Identifier: GPL-3.0-or-later
//! The volume pop-up (docs/mockups 11, risk R1 in plan-phase2): the volume
//! keys outside the menus. Drawing into the frame of a running program
//! would last until its next page flip, so the pop-up borrows the screen
//! like the menus (tty1 paused) and closes 1 s after the last press.

use std::time::{Duration, Instant};

use ui::draw::Canvas;
use ui::input;
use ui::widgets as w;

use crate::overlay::Overlay;
use crate::{Ev, Sys};

const SHOW: Duration = Duration::from_secs(1);

/// How the pop-up ended
pub enum End {
    Done,
    /// FN tapped meanwhile: the menu opens on the same borrowed screen
    Menu,
    /// the power key meanwhile (held or not)
    Power(bool),
}

/// The pop-up (its first key already applied), until it times out
pub fn run(sys: &mut Sys, ov: &mut Overlay) -> End {
    let mut bright = sys.inp.fn_held();
    let mut last = Instant::now();
    let mut canvas = Canvas::new(ov.orig.w, ov.orig.h);
    loop {
        if crate::quitting() || sys.gone {
            return End::Done;
        }
        canvas.px.copy_from_slice(&ov.orig.px);
        let v = &sys.store.values;
        let (label, pct) = if bright { ("Brightness", v.brightness) } else { ("Volume", v.volume) };
        w::osd(&mut canvas, &mut sys.style, label, pct);
        ov.show(&canvas);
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
