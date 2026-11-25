// SPDX-License-Identifier: GPL-3.0-or-later
//! The borrowed screen: everything on tty1 paused, the frame it was showing
//! saved, our frames written over it, and all of it put back on close.

use std::time::Instant;

use ui::draw::Canvas;
use ui::kms::Borrowed;
use ui::widgets;

use crate::procs::{self, Proc};

pub struct Overlay {
    paused: Vec<i32>,
    screen: Borrowed,
    /// what was on screen: restored on close
    pub orig: Canvas,
    /// the game among the paused processes
    pub game: Option<Proc>,
    /// `orig` under a veil, by veil strength: computed once per strength
    veiled: Vec<(u32, Canvas)>,
    /// timing of the opening, logged with the first frame
    t0: Instant,
    /// "menu" or "pop-up": the timing line says which
    what: &'static str,
    times: Vec<(&'static str, u128)>,
}

fn ms(t0: Instant) -> u128 {
    t0.elapsed().as_millis()
}

impl Overlay {
    /// Pause tty1 and take its frame; None (nothing paused) if there is no
    /// screen to borrow. `t0`: when the opening started; `what`: its name
    /// in the timing line.
    pub fn open(t0: Instant, what: &'static str) -> Option<Overlay> {
        let paused = procs::pause_tty1();
        let mut times = vec![("pause", ms(t0))];
        let mut screen = match Borrowed::open() {
            Ok(s) => s,
            Err(e) => {
                ui::log::log(crate::STAGE, &format!("no screen to draw on: {e}"));
                procs::resume_tty1(&paused);
                return None;
            }
        };
        times.push(("open", ms(t0)));
        let orig = screen.read();
        times.push(("read", ms(t0)));
        let game = procs::find_game(&paused);
        times.push(("game", ms(t0)));
        Some(Overlay { paused, screen, orig, game, veiled: Vec::new(), t0, what, times })
    }

    pub fn paused(&self) -> usize {
        self.paused.len()
    }

    /// Add a stage to the timing line
    pub fn stage(&mut self, name: &'static str) {
        if !self.times.is_empty() {
            self.times.push((name, ms(self.t0)));
        }
    }

    /// The saved frame under a veil of strength `a` (0-255)
    pub fn veiled(&mut self, a: u32) -> &Canvas {
        if let Some(i) = self.veiled.iter().position(|(k, _)| *k == a) {
            return &self.veiled[i].1;
        }
        let mut c = self.orig.clone();
        widgets::veil(&mut c, a);
        self.veiled.push((a, c));
        &self.veiled.last().unwrap().1
    }

    /// Show `c`; the first frame logs the timing line
    pub fn show(&mut self, c: &Canvas) {
        self.screen.write(c);
        if !self.times.is_empty() {
            self.times.push(("shown", ms(self.t0)));
            let t: Vec<String> = self.times.drain(..).map(|(k, v)| format!("{k} {v}")).collect();
            ui::log::log(crate::STAGE, &format!("{} timing (ms): {}", self.what, t.join(", ")));
        }
    }

    /// Put the frame back and continue tty1
    pub fn close(mut self) {
        self.screen.write(&self.orig);
        let Overlay { paused, screen, .. } = self;
        drop(screen);
        procs::resume_tty1(&paused);
    }
}
