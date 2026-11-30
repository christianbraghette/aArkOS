// SPDX-License-Identifier: GPL-3.0-or-later
//! The screen of an open menu: everything on tty1 paused (the game must not
//! see the buttons), and the menus drawn
//! - in lease mode on the overlay plane, a translucent layer over the
//!   paused frame: closing turns the plane off;
//! - in borrow mode into the frame tty1 was showing, saved first and put
//!   back on close.

use std::time::Instant;

use ui::draw::Canvas;
use ui::kms::{Borrowed, Plane};

use crate::display::Display;
use crate::procs::{self, Proc};

enum Kind {
    /// the overlay plane of the master
    Plane,
    /// the borrowed frame, and what it showed (restored on close)
    Borrow { screen: Borrowed, orig: Canvas },
}

pub struct Overlay {
    paused: Vec<i32>,
    kind: Kind,
    pub w: i32,
    pub h: i32,
    /// the game among the paused processes
    pub game: Option<Proc>,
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
    /// Pause tty1 and, in borrow mode, take its frame; None (nothing
    /// paused) if there is no screen to draw on. `t0`: when the opening
    /// started; `what`: its name in the timing line.
    pub fn open(disp: &Display, t0: Instant, what: &'static str) -> Option<Overlay> {
        let lease = disp.leases.as_ref();
        // the plane is a layer of its own: no flip of the game to wait for
        let paused = procs::pause_tty1(lease.is_none());
        let mut times = vec![("pause", ms(t0))];
        let (kind, w, h) = match lease {
            Some(l) => (Kind::Plane, l.master.w, l.master.h),
            None => {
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
                let (w, h) = (orig.w, orig.h);
                (Kind::Borrow { screen, orig }, w, h)
            }
        };
        let game = procs::find_game(&paused);
        times.push(("game", ms(t0)));
        Some(Overlay { paused, kind, w, h, game, t0, what, times })
    }

    pub fn paused(&self) -> usize {
        self.paused.len()
    }

    /// The frame tty1 was showing (borrow mode only)
    pub fn orig(&self) -> Option<&Canvas> {
        match &self.kind {
            Kind::Borrow { orig, .. } => Some(orig),
            Kind::Plane => None,
        }
    }

    /// Add a stage to the timing line
    pub fn stage(&mut self, name: &'static str) {
        if !self.times.is_empty() {
            self.times.push((name, ms(self.t0)));
        }
    }

    /// Show `c`; the first frame logs the timing line
    pub fn show(&mut self, disp: &mut Display, c: &Canvas) {
        self.stage("drawn");
        match (&mut self.kind, disp.leases.as_mut()) {
            (Kind::Borrow { screen, .. }, _) => screen.write(c),
            (Kind::Plane, Some(l)) => {
                if let Err(e) = l.master.show(Plane::Overlay, c, 0, 0) {
                    ui::log::log(crate::STAGE, &format!("display: overlay plane: {e}"));
                }
            }
            (Kind::Plane, None) => {}
        }
        if !self.times.is_empty() {
            self.times.push(("shown", ms(self.t0)));
            let t: Vec<String> = self.times.drain(..).map(|(k, v)| format!("{k} {v}")).collect();
            ui::log::log(crate::STAGE, &format!("{} timing (ms): {}", self.what, t.join(", ")));
        }
        // a client may connect while a menu is open: it must not hang
        disp.tick();
    }

    /// Take the menus away and continue tty1
    pub fn close(self, disp: &mut Display) {
        match self.kind {
            Kind::Borrow { mut screen, orig } => screen.write(&orig),
            Kind::Plane => {
                if let Some(l) = disp.leases.as_mut() {
                    if let Err(e) = l.master.hide(Plane::Overlay) {
                        ui::log::log(crate::STAGE, &format!("display: hide the overlay plane: {e}"));
                    }
                }
            }
        }
        procs::resume_tty1(&self.paused);
    }
}
