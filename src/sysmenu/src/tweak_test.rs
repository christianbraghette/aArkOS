// SPDX-License-Identifier: GPL-3.0-or-later
//! The screen of the tweaks test (tweaks.rs): opened by "tweak-test" on the
//! command FIFO while rootfs/tweak-test runs, closed a few seconds after the
//! test ended. A failed test restarts the device (the last good values are
//! back in config.txt by then).

use std::time::Instant;

use ui::draw::Canvas;
use ui::input;
use ui::pocket::{self, paint, H, W};

use crate::overlay::Overlay;
use crate::session;
use crate::tweaks::{self, Status, Tweaks};
use crate::{After, Ev, Sys};

pub fn run(sys: &mut Sys, ov: &mut Overlay) -> After {
    let trial = std::fs::read_to_string(tweaks::TRIAL)
        .map(|t| Tweaks::parse(&t).describe())
        .unwrap_or_default();
    let t0 = Instant::now();
    let mut ended: Option<Instant> = None;
    let mut chip = tweaks::ChipReader::default();
    // as session::run: a transparent layer on the plane (lease mode) or the
    // paused frame under it (borrow mode)
    let plane = ov.orig().is_none();
    let bg = session::backdrop(ov, session::VEIL_GAME);
    let mut logical = if plane { Canvas::transparent(W, H) } else { pocket::canvas() };
    let mut out = if plane { Canvas::transparent(ov.w, ov.h) } else { Canvas::new(ov.w, ov.h) };
    loop {
        if crate::quitting() {
            return After::Nothing;
        }
        let st = tweaks::status();
        if !matches!(st, Status::Step(_)) && ended.is_none() {
            ended = Some(Instant::now());
            ui::log::log("sysmenu", &format!("tweaks test: {st:?}"));
        }
        if ended.is_some_and(|e| e.elapsed().as_secs() >= tweaks::RESULT_SECS) {
            return match st {
                Status::Fail(_) => After::Run("reboot"),
                _ => After::Nothing,
            };
        }
        tweaks::draw(&mut logical, &bg, &trial, &st, t0.elapsed().as_secs(), &chip.read(), tweaks::THROTTLE_C);
        paint::present(&logical, &mut out);
        ov.show(&mut sys.disp, &out);
        // no key does anything here but the volume
        if let Ev::Press(k @ (input::KEY_VOLUMEUP | input::KEY_VOLUMEDOWN)) = sys.next(500, false) {
            sys.volume_key(k);
        }
    }
}
