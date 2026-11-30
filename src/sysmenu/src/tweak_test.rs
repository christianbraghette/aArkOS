// SPDX-License-Identifier: GPL-3.0-or-later
//! The screen of the tweaks test (tweaks.rs): opened by "tweak-test" on the
//! command FIFO while rootfs/tweak-test runs, closed a few seconds after the
//! test ended. A failed test restarts the device (the last good values are
//! back in config.txt by then).

use std::time::Instant;

use ui::draw::Canvas;
use ui::input;

use crate::overlay::Overlay;
use crate::tweaks::{self, Status, Tweaks};
use crate::{After, Ev, Sys};

pub fn run(sys: &mut Sys, ov: &mut Overlay) -> After {
    let trial = std::fs::read_to_string(tweaks::TRIAL)
        .map(|t| Tweaks::parse(&t).describe())
        .unwrap_or_default();
    let t0 = Instant::now();
    let mut ended: Option<Instant> = None;
    let mut canvas = Canvas::new(ov.w, ov.h);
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
        tweaks::draw(&mut canvas, &mut sys.style, ov.veiled(crate::power::VEIL), &trial, &st, t0.elapsed().as_secs());
        ov.show(&mut sys.disp, &canvas);
        // no key does anything here but the volume
        if let Ev::Press(k @ (input::KEY_VOLUMEUP | input::KEY_VOLUMEDOWN)) = sys.next(500, false) {
            sys.volume_key(k);
        }
    }
}
