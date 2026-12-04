// SPDX-License-Identifier: GPL-3.0-or-later
//! The pocket look: the aArkOS user interface kit (docs/plan-pocket-ui.md,
//! docs/mockups/pocket).
//!
//! Handheld-menu pixel art in the aArkOS sunset colours: every screen is
//! drawn on a 320x240 logical canvas and shown at 2x ([`paint::present`]),
//! with the aArkOS pixel font and icons. The layers, bottom up:
//!
//! - [`art`]: the font (Regular, Bold, Small) and the 24x24 icons;
//! - [`paint`]: shapes, dithered gradients, frames, the background;
//! - [`parts`]: tiles, rows, buttons, bars, the carousel... (no state);
//! - [`page`]: pages of items and controls, the buttons on them, the
//!   stack of screens ([`page::Ui`]);
//! - [`sound`]: the blips of the buttons, played by [`page::Ui`];
//! - [`keyboard`]: the on-screen keyboard, a page of keys;
//! - [`registry`]: slots filled by providers (the built-in parts, plugins).
//!
//! Power: nothing moves by itself; a screen is drawn when a button changed
//! something (and the clock once a minute).

pub mod art;
pub mod keyboard;
pub mod look;
pub mod page;
pub mod paint;
pub mod parts;
pub mod registry;
pub mod sound;

/// The logical screen: drawn at 2x on the 640x480 panel
pub const W: i32 = 320;
pub const H: i32 = 240;

use crate::draw::Canvas;

/// A blank logical canvas
pub fn canvas() -> Canvas {
    Canvas::new(W, H)
}

/// The top row's battery and clock, read now
pub fn status_now() -> parts::Status {
    parts::Status {
        battery: crate::status::battery().map(|b| (b.percent, b.charging)),
        clock: crate::status::clock(),
    }
}
