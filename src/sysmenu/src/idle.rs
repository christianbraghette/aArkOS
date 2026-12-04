// SPDX-License-Identifier: GPL-3.0-or-later
//! Power saving while no button is pressed (the settings of Display and
//! System):
//!
//!   Dim        `screen_off` minutes minus 15 s, if "Dim before screen off"
//!   ScreenOff  `screen_off` minutes
//!   Sleep      `sleep_after` minutes (it counts on while the screen is off)
//!   Wake       the first tick after a press that came while dimmed or off
//!
//! All counted from the last press; 0 minutes = never. The daemon calls
//! [`Idle::input`] for every press, [`Idle::tick`] after each event or
//! timeout and acts on the result. The settings are passed to each tick, so
//! a change takes effect at once.
//!
//! AARKOS_IDLE_SCALE = seconds per "minute" (default 60): the QEMU tests use
//! 1, so screen_off=5 means 5 s. The dim lead time scales with it.

use std::time::{Duration, Instant};

use ui::settings::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    /// halve the brightness
    Dim,
    /// backlight off
    ScreenOff,
    /// back to the set brightness, backlight on
    Wake,
    /// suspend
    Sleep,
}

/// Dim this long before the screen goes off (at a scale of 60 s per minute)
const DIM_LEAD_MS: u64 = 15_000;

pub struct Idle {
    last: Instant,
    /// seconds per minute of the settings
    scale: u64,
    dimmed: bool,
    off: bool,
    /// Sleep was returned: not again until the next press
    slept: bool,
    /// a press came while dimmed or off: the next tick returns Wake
    wake: bool,
    /// the first tick after Sleep runs after the resume: restart from there
    resumed: bool,
}

impl Idle {
    pub fn new(now: Instant) -> Idle {
        let scale = std::env::var("AARKOS_IDLE_SCALE")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|&s| s > 0)
            .unwrap_or(60);
        Idle::with_scale(now, scale)
    }

    fn with_scale(now: Instant, scale: u64) -> Idle {
        Idle { last: now, scale, dimmed: false, off: false, slept: false, wake: false, resumed: false }
    }

    /// A button press was seen. True: swallow it (the screen was off, this
    /// press only turns it back on).
    pub fn input(&mut self, now: Instant) -> bool {
        self.last = now;
        self.slept = false;
        if self.dimmed || self.off {
            self.wake = true;
        }
        self.off
    }

    /// What to do now, if anything
    pub fn tick(&mut self, now: Instant, s: &Settings) -> Option<Action> {
        if self.resumed {
            // back from suspend: whatever woke the device counts as a press
            self.resumed = false;
            self.last = now;
            self.slept = false;
            if self.dimmed || self.off {
                self.wake = true;
            }
        }
        if self.wake {
            self.wake = false;
            self.dimmed = false;
            self.off = false;
            return Some(Action::Wake);
        }
        let idle = now.saturating_duration_since(self.last);
        let (dim, off, sleep) = self.deadlines(s);
        if sleep.is_some_and(|d| idle >= d) && !self.slept {
            self.slept = true;
            self.resumed = true;
            return Some(Action::Sleep);
        }
        if off.is_some_and(|d| idle >= d) && !self.off {
            self.off = true;
            return Some(Action::ScreenOff);
        }
        if dim.is_some_and(|d| idle >= d) && !self.dimmed && !self.off {
            self.dimmed = true;
            return Some(Action::Dim);
        }
        None
    }

    /// Sleep was asked for but put off (a computer on USB): the screen is
    /// off instead. Nothing more until a press, which wakes the screen.
    pub fn hold(&mut self) {
        self.off = true;
        self.slept = true;
        self.resumed = false;
    }

    /// How long until [`Idle::tick`] has something to do (None: nothing is
    /// due, wait for a press)
    pub fn next_deadline(&self, now: Instant, s: &Settings) -> Option<Duration> {
        if self.wake || self.resumed {
            return Some(Duration::ZERO);
        }
        let idle = now.saturating_duration_since(self.last);
        let (dim, off, sleep) = self.deadlines(s);
        let pending = [
            dim.filter(|_| !self.dimmed && !self.off),
            off.filter(|_| !self.off),
            sleep.filter(|_| !self.slept),
        ];
        pending.into_iter().flatten().map(|d| d.saturating_sub(idle)).min()
    }

    /// Idle time of each step: dim, screen off, sleep
    fn deadlines(&self, s: &Settings) -> (Option<Duration>, Option<Duration>, Option<Duration>) {
        let minutes = |m: u32| (m > 0).then(|| Duration::from_secs(m as u64 * self.scale));
        let off = minutes(s.screen_off);
        let lead = Duration::from_millis((DIM_LEAD_MS * self.scale / 60).max(1000));
        // no dimming when the screen goes off sooner than the lead time
        let dim = off.filter(|&o| s.dim && o > lead).map(|o| o - lead);
        (dim, off, minutes(s.sleep_after))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(screen_off: u32, dim: bool, sleep_after: u32) -> Settings {
        Settings { screen_off, dim, sleep_after, ..Settings::default() }
    }

    fn secs(t0: Instant, s: u64) -> Instant {
        t0 + Duration::from_secs(s)
    }

    #[test]
    fn dim_then_off_then_sleep() {
        let t0 = Instant::now();
        let s = set(1, true, 5);
        let mut i = Idle::with_scale(t0, 60);
        assert_eq!(i.tick(secs(t0, 10), &s), None);
        assert_eq!(i.tick(secs(t0, 44), &s), None);
        assert_eq!(i.tick(secs(t0, 45), &s), Some(Action::Dim));
        assert_eq!(i.tick(secs(t0, 46), &s), None);
        assert_eq!(i.tick(secs(t0, 60), &s), Some(Action::ScreenOff));
        assert_eq!(i.tick(secs(t0, 61), &s), None);
        assert_eq!(i.tick(secs(t0, 299), &s), None);
        assert_eq!(i.tick(secs(t0, 300), &s), Some(Action::Sleep));
        // after the resume the screen comes back on, once
        assert_eq!(i.tick(secs(t0, 301), &s), Some(Action::Wake));
        assert_eq!(i.tick(secs(t0, 302), &s), None);
    }

    #[test]
    fn no_dim_when_off() {
        let t0 = Instant::now();
        let s = set(1, false, 0);
        let mut i = Idle::with_scale(t0, 60);
        assert_eq!(i.tick(secs(t0, 45), &s), None);
        assert_eq!(i.tick(secs(t0, 60), &s), Some(Action::ScreenOff));
        assert_eq!(i.tick(secs(t0, 10_000), &s), None);
        assert_eq!(i.next_deadline(secs(t0, 10_000), &s), None);
    }

    #[test]
    fn never() {
        let t0 = Instant::now();
        let s = set(0, true, 0);
        let mut i = Idle::with_scale(t0, 60);
        assert_eq!(i.tick(secs(t0, 100_000), &s), None);
        assert_eq!(i.next_deadline(t0, &s), None);
    }

    #[test]
    fn press_while_off_is_swallowed_and_wakes_once() {
        let t0 = Instant::now();
        let s = set(1, true, 0);
        let mut i = Idle::with_scale(t0, 60);
        i.tick(secs(t0, 45), &s);
        assert_eq!(i.tick(secs(t0, 60), &s), Some(Action::ScreenOff));
        assert!(i.input(secs(t0, 70)));
        // a second press before the tick: the screen is still off
        assert!(i.input(secs(t0, 70)));
        assert_eq!(i.next_deadline(secs(t0, 70), &s), Some(Duration::ZERO));
        assert_eq!(i.tick(secs(t0, 70), &s), Some(Action::Wake));
        assert_eq!(i.tick(secs(t0, 71), &s), None);
        assert!(!i.input(secs(t0, 72)));
        assert_eq!(i.tick(secs(t0, 72), &s), None);
        // timers restart from the last press
        assert_eq!(i.tick(secs(t0, 72 + 44), &s), None);
        assert_eq!(i.tick(secs(t0, 72 + 45), &s), Some(Action::Dim));
    }

    #[test]
    fn press_while_dimmed_wakes_but_passes() {
        let t0 = Instant::now();
        let s = set(1, true, 0);
        let mut i = Idle::with_scale(t0, 60);
        assert_eq!(i.tick(secs(t0, 50), &s), Some(Action::Dim));
        assert!(!i.input(secs(t0, 51)));
        assert_eq!(i.tick(secs(t0, 51), &s), Some(Action::Wake));
        assert_eq!(i.tick(secs(t0, 52), &s), None);
    }

    #[test]
    fn press_while_awake_does_nothing() {
        let t0 = Instant::now();
        let s = set(1, true, 5);
        let mut i = Idle::with_scale(t0, 60);
        assert!(!i.input(secs(t0, 30)));
        assert_eq!(i.tick(secs(t0, 30), &s), None);
        assert_eq!(i.tick(secs(t0, 74), &s), None);
        assert_eq!(i.tick(secs(t0, 75), &s), Some(Action::Dim));
    }

    #[test]
    fn sleep_counts_on_while_off_and_restarts_after_resume() {
        let t0 = Instant::now();
        let s = set(1, false, 5);
        let mut i = Idle::with_scale(t0, 60);
        assert_eq!(i.tick(secs(t0, 60), &s), Some(Action::ScreenOff));
        assert_eq!(i.next_deadline(secs(t0, 60), &s), Some(Duration::from_secs(240)));
        assert_eq!(i.tick(secs(t0, 300), &s), Some(Action::Sleep));
        // the next tick runs after the resume: the screen comes back on
        assert_eq!(i.next_deadline(secs(t0, 300), &s), Some(Duration::ZERO));
        assert_eq!(i.tick(secs(t0, 5000), &s), Some(Action::Wake));
        assert_eq!(i.tick(secs(t0, 5059), &s), None);
        assert_eq!(i.tick(secs(t0, 5060), &s), Some(Action::ScreenOff));
    }

    #[test]
    fn sleep_before_screen_off() {
        let t0 = Instant::now();
        let s = set(10, true, 5);
        let mut i = Idle::with_scale(t0, 60);
        assert_eq!(i.tick(secs(t0, 300), &s), Some(Action::Sleep));
        // resumed with the screen on: nothing to wake, timers restart
        assert_eq!(i.tick(secs(t0, 400), &s), None);
        assert_eq!(i.next_deadline(secs(t0, 400), &s), Some(Duration::from_secs(300)));
    }

    #[test]
    fn sleep_held_keeps_the_screen_off_until_a_press() {
        let t0 = Instant::now();
        let s = set(10, true, 5);
        let mut i = Idle::with_scale(t0, 60);
        assert_eq!(i.tick(secs(t0, 300), &s), Some(Action::Sleep));
        // put off: no wake after it, no second sleep, nothing due
        i.hold();
        assert_eq!(i.tick(secs(t0, 301), &s), None);
        assert_eq!(i.tick(secs(t0, 5000), &s), None);
        assert_eq!(i.next_deadline(secs(t0, 5000), &s), None);
        // a press turns the screen back on and is swallowed
        assert!(i.input(secs(t0, 5001)));
        assert_eq!(i.tick(secs(t0, 5001), &s), Some(Action::Wake));
        assert_eq!(i.tick(secs(t0, 5001 + 299), &s), None);
        assert_eq!(i.tick(secs(t0, 5001 + 300), &s), Some(Action::Sleep));
    }

    #[test]
    fn late_tick_skips_to_the_furthest_step() {
        let t0 = Instant::now();
        let s = set(1, true, 0);
        let mut i = Idle::with_scale(t0, 60);
        assert_eq!(i.tick(secs(t0, 90), &s), Some(Action::ScreenOff));
        assert_eq!(i.tick(secs(t0, 91), &s), None);
    }

    #[test]
    fn deadlines() {
        let t0 = Instant::now();
        let s = set(2, true, 5);
        let mut i = Idle::with_scale(t0, 60);
        assert_eq!(i.next_deadline(t0, &s), Some(Duration::from_secs(105)));
        assert_eq!(i.next_deadline(secs(t0, 100), &s), Some(Duration::from_secs(5)));
        i.tick(secs(t0, 105), &s);
        assert_eq!(i.next_deadline(secs(t0, 105), &s), Some(Duration::from_secs(15)));
        i.tick(secs(t0, 120), &s);
        assert_eq!(i.next_deadline(secs(t0, 120), &s), Some(Duration::from_secs(180)));
        // overdue: zero, not negative
        assert_eq!(i.next_deadline(secs(t0, 400), &s), Some(Duration::ZERO));
    }

    #[test]
    fn settings_changes_apply_at_the_next_tick() {
        let t0 = Instant::now();
        let mut i = Idle::with_scale(t0, 60);
        assert_eq!(i.tick(secs(t0, 90), &set(5, true, 0)), None);
        assert_eq!(i.tick(secs(t0, 91), &set(1, false, 0)), Some(Action::ScreenOff));
        let mut i = Idle::with_scale(t0, 60);
        assert_eq!(i.tick(secs(t0, 50), &set(0, true, 0)), None);
        assert_eq!(i.tick(secs(t0, 51), &set(1, true, 0)), Some(Action::Dim));
    }

    #[test]
    fn scale() {
        let t0 = Instant::now();
        let ms = |m: u64| t0 + Duration::from_millis(m);
        // 1 s per minute (QEMU tests): screen_off=5 is 5 s, dim 1 s before
        let s = set(5, true, 10);
        let mut i = Idle::with_scale(t0, 1);
        assert_eq!(i.next_deadline(t0, &s), Some(Duration::from_secs(4)));
        assert_eq!(i.tick(ms(3999), &s), None);
        assert_eq!(i.tick(ms(4000), &s), Some(Action::Dim));
        assert_eq!(i.tick(ms(5000), &s), Some(Action::ScreenOff));
        assert_eq!(i.tick(ms(10_000), &s), Some(Action::Sleep));
        // screen_off=1 at that scale: 1 s, no room to dim first
        let s = set(1, true, 0);
        let mut i = Idle::with_scale(t0, 1);
        assert_eq!(i.tick(ms(999), &s), None);
        assert_eq!(i.tick(ms(1000), &s), Some(Action::ScreenOff));
        // 6 s per minute: lead 1.5 s
        let s = set(2, true, 0);
        let i = Idle::with_scale(t0, 6);
        assert_eq!(i.next_deadline(t0, &s), Some(Duration::from_millis(10_500)));
    }

    #[test]
    fn scale_from_env() {
        // only this test touches the variable
        std::env::set_var("AARKOS_IDLE_SCALE", "2");
        assert_eq!(Idle::new(Instant::now()).scale, 2);
        std::env::set_var("AARKOS_IDLE_SCALE", "junk");
        assert_eq!(Idle::new(Instant::now()).scale, 60);
        std::env::remove_var("AARKOS_IDLE_SCALE");
        assert_eq!(Idle::new(Instant::now()).scale, 60);
    }
}
