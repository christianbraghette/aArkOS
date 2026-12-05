// SPDX-License-Identifier: GPL-3.0-or-later
//! The power key and the system menu: Sleep, Settings, Restart, Power off
//! (FN over Home; POWER held, or pressed with "Power key: Power menu",
//! anywhere).
//!
//! A short press does what the "Power key" setting says (sleep, or this
//! menu, on Sleep); holding the key for a second opens it from anywhere. The
//! press that wakes the device up is delivered after the resume: it is
//! ignored until the uptime that /usr/libexec/r36s/suspend writes to
//! /run/r36s-resumed.

use std::cell::RefCell;
use std::rc::Rc;

use ui::pocket::page::{Control, Cursor, Item, Key, Layout, Outcome, Page, Response, Screen};
use ui::pocket::parts::Side;
use ui::pocket::registry::Registry;
use ui::settings::PowerKey;
use ui::theme::GOLD;

use crate::overlay::Overlay;
use crate::session::{self, Act, SharedStore};
use crate::{After, Sys};

const RESUMED: &str = "/run/r36s-resumed";
/// The system menu's place (session.rs: the power key doesn't open it twice)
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
        let menu = PowerMenu::new(sys.store.clone(), in_game, None);
        session::run(sys, ov, Box::new(menu), veil, in_game)
    } else {
        sys.suspend();
        After::Nothing
    }
}

/// The system menu (FN over Home, POWER anywhere): Sleep, Settings /
/// Restart, Power off. Restart and Power off want a second A.
pub struct PowerMenu {
    page: Page,
    store: SharedStore,
    in_game: bool,
    /// made when Settings opens, if not given
    reg: Option<Rc<RefCell<Registry>>>,
    /// Restart / Power off pressed once
    armed: Option<String>,
}

/// Its first tile
pub const SLEEP: usize = 0;

impl PowerMenu {
    pub fn new(store: SharedStore, in_game: bool, reg: Option<Rc<RefCell<Registry>>>) -> PowerMenu {
        let items = vec![
            Item::new("sleep", "Sleep", Control::Action).icon("sleep"),
            Item::new("settings", "Settings", Control::Action).icon("settings"),
            Item::new("reboot", "Restart", Control::Action).icon("restart"),
            Item::new("poweroff", "Power off", Control::Action).icon("power"),
        ];
        let page = Page::new("Menu", Layout::Dialog { cols: 2 }, items).hint("B", "Close", Side::Centre);
        PowerMenu { page, store, in_game, reg, armed: None }
    }

    fn settings(&mut self) -> Response<Act> {
        let (store, in_game) = (self.store.clone(), self.in_game);
        let reg = self.reg.get_or_insert_with(|| crate::registry(&store, in_game));
        Response::Push(crate::menu::settings_screen(reg))
    }
}

impl Screen<Act> for PowerMenu {
    fn page(&self) -> &Page {
        &self.page
    }
    fn page_mut(&mut self) -> &mut Page {
        &mut self.page
    }
    fn event(&mut self, o: Outcome, _: &Cursor) -> Response<Act> {
        let armed = self.armed.take();
        match o {
            Outcome::Back => Response::Pop,
            Outcome::Moved => Response::Redraw,
            Outcome::Key(Key::Start, _) => Response::Pop,
            // the game stays paused while the device sleeps
            Outcome::Activate(id) => match id.as_str() {
                "sleep" => Response::App(Act::Suspend),
                "settings" => self.settings(),
                "reboot" | "poweroff" if armed.as_deref() == Some(id.as_str()) => {
                    Response::App(Act::Close(After::Run(if id == "reboot" { "reboot" } else { "poweroff" })))
                }
                "reboot" | "poweroff" => {
                    let what = if id == "reboot" { "restart" } else { "power off" };
                    self.armed = Some(id);
                    Response::Toast(format!("Press A again to {what}"), GOLD)
                }
                _ => Response::None,
            },
            _ => Response::None,
        }
    }
    fn state_id(&self) -> Option<String> {
        Some(ID.into())
    }
}
