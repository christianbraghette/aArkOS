// SPDX-License-Identifier: GPL-3.0-or-later
//! The power key and the power menu (docs/mockups/pocket 06).
//!
//! A short press does what the "Power key" setting says (sleep, or this
//! menu); holding the key for a second opens the menu from anywhere. The
//! press that wakes the device up is delivered after the resume: it is
//! ignored until the uptime that /usr/libexec/r36s/suspend writes to
//! /run/r36s-resumed.

use ui::pocket::page::{Control, Cursor, Item, Layout, Outcome, Page, Response, Screen};
use ui::pocket::parts::Side;
use ui::settings::PowerKey;

use crate::overlay::Overlay;
use crate::session::{self, Act};
use crate::{After, Sys};

const RESUMED: &str = "/run/r36s-resumed";
/// The power menu's place (session.rs: the power key doesn't open it twice)
pub const ID: &str = "power";

fn first_num(path: &str) -> Option<f64> {
    std::fs::read_to_string(path).ok()?.split_whitespace().next()?.parse().ok()
}

/// The press belongs to the wake-up (see suspend)
pub fn waking_press() -> bool {
    match (first_num("/proc/uptime"), first_num(RESUMED)) {
        (Some(now), Some(until)) => now < until,
        _ => false,
    }
}

/// The power key with the screen borrowed (the volume pop-up): the power
/// menu, or sleep
pub fn key(sys: &mut Sys, ov: &mut Overlay, held: bool) -> After {
    if held || sys.store.borrow().values.power_key == PowerKey::Menu {
        let veil = if ov.game.is_some() { session::VEIL_GAME } else { session::VEIL_HOME };
        let in_game = ov.game.is_some();
        session::run(sys, ov, Box::new(PowerDialog::new()), veil, in_game)
    } else {
        sys.suspend();
        After::Nothing
    }
}

/// Sleep, Restart, Power off in a box over the screen below
pub struct PowerDialog {
    page: Page,
}

impl PowerDialog {
    pub fn new() -> PowerDialog {
        let items = vec![
            Item::new("sleep", "Sleep", Control::Action).icon("sleep"),
            Item::new("reboot", "Restart", Control::Action).icon("restart"),
            Item::new("poweroff", "Power off", Control::Action).icon("power"),
        ];
        let mut page = Page::new("Power", Layout::Dialog, items).hint("B", "Cancel", Side::Centre);
        page.note = Some("Hold POWER to open this menu anywhere".into());
        PowerDialog { page }
    }
}

impl Screen<Act> for PowerDialog {
    fn page(&self) -> &Page {
        &self.page
    }
    fn page_mut(&mut self) -> &mut Page {
        &mut self.page
    }
    fn event(&mut self, o: Outcome, _: &Cursor) -> Response<Act> {
        match o {
            Outcome::Back => Response::Pop,
            Outcome::Moved => Response::Redraw,
            // the game stays paused while the device sleeps
            Outcome::Activate(id) if id == "sleep" => Response::App(Act::Suspend),
            Outcome::Activate(id) if id == "reboot" => Response::App(Act::Close(After::Run("reboot"))),
            Outcome::Activate(id) if id == "poweroff" => Response::App(Act::Close(After::Run("poweroff"))),
            _ => Response::None,
        }
    }
    fn state_id(&self) -> Option<String> {
        Some(ID.into())
    }
}
