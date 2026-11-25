// SPDX-License-Identifier: GPL-3.0-or-later
//! Stand-in for agent C's idle.rs (same public API) until the merge: it
//! never dims, turns the screen off or sleeps.

use std::time::{Duration, Instant};

use ui::settings::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Dim,
    ScreenOff,
    Wake,
    Sleep,
}

pub struct Idle;

impl Idle {
    pub fn new(_now: Instant) -> Idle {
        Idle
    }

    /// A button was pressed; true = swallow it (the screen was off)
    pub fn input(&mut self, _now: Instant) -> bool {
        false
    }

    pub fn tick(&mut self, _now: Instant, _s: &Settings) -> Option<Action> {
        None
    }

    pub fn next_deadline(&self, _now: Instant, _s: &Settings) -> Option<Duration> {
        None
    }
}
