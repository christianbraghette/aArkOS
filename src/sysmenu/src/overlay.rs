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
use ui::theme::NIGHT;
use ui::widgets;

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
    /// backgrounds by veil strength: computed once per strength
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
        Some(Overlay { paused, kind, w, h, game, veiled: Vec::new(), t0, what, times })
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

    /// The background of a menu with a veil of strength `a` (0-255): the
    /// saved frame darkened, or a translucent NIGHT layer for the plane
    pub fn veiled(&mut self, a: u32) -> &Canvas {
        if let Some(i) = self.veiled.iter().position(|(k, _)| *k == a) {
            return &self.veiled[i].1;
        }
        let c = match &self.kind {
            Kind::Borrow { orig, .. } => {
                let mut c = orig.clone();
                widgets::veil(&mut c, a);
                c
            }
            Kind::Plane => {
                let mut c = Canvas::transparent(self.w, self.h);
                c.fill_blend(0, 0, self.w, self.h, NIGHT, a);
                c
            }
        };
        self.veiled.push((a, c));
        &self.veiled.last().unwrap().1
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
