// SPDX-License-Identifier: GPL-3.0-or-later
//! Where the screens get their items: named slots that providers fill.
//!
//! A [`Provider`] adds items to slots ("settings", "game-menu", "tools",
//! ...) and answers for them; it can also have pages of its own (slots it
//! names "<provider>/<page>"). The built-in parts of aArkOS are providers
//! like any other, and so is a plugin (a WebAssembly module run by the
//! plugin host, docs/plan-pocket-ui.md): it never draws, it only says what
//! is there, so whatever it adds looks and behaves like the rest.
//!
//! Item ids are "<provider>:<id>" on the screen; the provider sees its own
//! ids only.

use std::cell::RefCell;
use std::rc::Rc;

use crate::theme::*;

use super::keyboard::{InputSpec, Keyboard};
use super::page::{Control, Cursor, Info, Item, Layout, Outcome, Page, Response, Screen};
use super::parts::Side;

/// The slots aArkOS has
pub mod slot {
    /// the home row, after the systems
    pub const HOME: &str = "home";
    /// the groups of Settings
    pub const SETTINGS: &str = "settings";
    /// the tiles of the menu over a game
    pub const GAME_MENU: &str = "game-menu";
    /// the Tools system (programs)
    pub const TOOLS: &str = "tools";
    /// the rows of About
    pub const ABOUT: &str = "about";
}

/// What happened to a provider's item
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A on it
    Activate,
    /// its control has a new value
    Changed(Control),
    /// the text typed on the keyboard it asked for ([`Reply::Input`])
    Text(String),
}

/// A provider's own page
#[derive(Clone, Debug, PartialEq)]
pub struct PageSpec {
    /// its slot is "<provider>/<id>"
    pub id: String,
    pub title: String,
    pub layout: Layout,
}

/// A provider's answer
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    None,
    /// the items changed: ask again
    Refresh,
    /// good news at the bottom of the screen
    Toast(String),
    /// an error at the bottom of the screen
    Error(String),
    /// open one of its pages
    Open(PageSpec),
    /// close the page
    Close,
    /// ask the program for something (run a command, close the menu...)
    Request(Request),
    /// the on-screen keyboard; the text comes back as [`Event::Text`] on
    /// the same item
    Input(InputSpec),
}

/// What a provider may ask the program; the program decides (a plugin's
/// manifest says what it may ask)
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// run a program (an absolute path, then its arguments; none empty or
    /// with a tab or a newline): the screen is handed over, Home comes back
    /// when it exits. Only plugins ask it (their own programs).
    Run(Vec<String>),
    /// close the menu, back to the game or Home
    CloseMenu,
    /// something only the program knows how to do (built-in providers:
    /// "retroarch-settings")
    Action(String),
}

pub trait Provider {
    /// short, no ":" or "/" (the prefix of its ids)
    fn name(&self) -> &str;
    /// The items it adds to `slot`, each with its place (lower first;
    /// built-ins use 0-999, plugins 1000 and up)
    fn items(&mut self, slot: &str) -> Vec<(i32, Item)>;
    /// The information panel of one of its items (None: the usual one)
    fn info(&mut self, _slot: &str, _id: &str) -> Option<Info> {
        None
    }
    /// Its items in `slot` change by themselves (About): asked again
    /// about once a second while shown
    fn live(&self, _slot: &str) -> bool {
        false
    }
    fn event(&mut self, slot: &str, id: &str, ev: &Event) -> Reply;
}

#[derive(Default)]
pub struct Registry {
    providers: Vec<Box<dyn Provider>>,
}

impl Registry {
    pub fn new() -> Rc<RefCell<Registry>> {
        Rc::new(RefCell::new(Registry::default()))
    }

    pub fn register(&mut self, p: Box<dyn Provider>) {
        self.providers.push(p);
    }

    pub fn names(&self) -> Vec<String> {
        self.providers.iter().map(|p| p.name().to_string()).collect()
    }

    /// Everything in `slot`, in order (ties: in the order of registration)
    pub fn items(&mut self, slot: &str) -> Vec<Item> {
        let mut all: Vec<(i32, usize, Item)> = Vec::new();
        for p in self.providers.iter_mut() {
            let name = p.name().to_string();
            for (order, mut it) in p.items(slot) {
                it.id = format!("{name}:{}", it.id);
                let n = all.len();
                all.push((order, n, it));
            }
        }
        all.sort_by_key(|(o, n, _)| (*o, *n));
        all.into_iter().map(|(_, _, it)| it).collect()
    }

    fn split<'a>(&mut self, full: &'a str) -> Option<(&mut Box<dyn Provider>, &'a str)> {
        let (name, id) = full.split_once(':')?;
        self.providers.iter_mut().find(|p| p.name() == name).map(|p| (p, id))
    }

    /// A provider in `slot` has live items
    pub fn live(&self, slot: &str) -> bool {
        self.providers.iter().any(|p| p.live(slot))
    }

    pub fn info(&mut self, slot: &str, full: &str) -> Option<Info> {
        let (p, id) = self.split(full)?;
        p.info(slot, id)
    }

    pub fn event(&mut self, slot: &str, full: &str, ev: &Event) -> Reply {
        match self.split(full) {
            Some((p, id)) => p.event(slot, id, ev),
            None => Reply::None,
        }
    }
}

/// A screen showing a slot: the registry's items, answered by their
/// providers. `A: From<Request>`: what the program gets for a request.
pub struct SlotScreen {
    pub slot: String,
    page: Page,
    reg: Rc<RefCell<Registry>>,
}

impl SlotScreen {
    pub fn new(reg: Rc<RefCell<Registry>>, slot: &str, title: &str, layout: Layout) -> SlotScreen {
        let items = reg.borrow_mut().items(slot);
        // "<> Change" where something on the page changes with LEFT/RIGHT
        let changes = matches!(layout, Layout::List { .. })
            && items.iter().any(|i| {
                matches!(i.control, Control::Choice { .. } | Control::Level { .. } | Control::Toggle(_))
            });
        let mut page = Page::new(title, layout, items).hint("B", "Back", Side::Left);
        if changes {
            page = page.hint("<>", "Change", Side::Centre);
        }
        page = page.hint("A", "Select", Side::Right);
        if matches!(page.layout, Layout::Grid { .. } | Layout::Carousel { .. }) {
            page.hints.last_mut().unwrap().label = "Open".into();
        }
        SlotScreen { slot: slot.into(), page, reg }
    }

    pub fn refresh(&mut self) {
        self.page.items = self.reg.borrow_mut().items(&self.slot);
    }
}

/// A provider's answer about item `id` (full: "<provider>:<id>") of `slot`
/// as a screen's
pub fn respond<A: From<Request> + 'static>(reg: &Rc<RefCell<Registry>>, slot: &str, id: &str, reply: Reply) -> Response<A> {
    match reply {
        Reply::None | Reply::Refresh => Response::Redraw,
        Reply::Toast(m) => Response::Toast(m, GOLD),
        Reply::Error(m) => Response::Toast(m, SUNSET),
        Reply::Close => Response::Pop,
        Reply::Open(spec) => {
            let owner = id.split_once(':').map_or("", |(p, _)| p);
            let slot = format!("{owner}/{}", spec.id);
            Response::Push(Box::new(SlotScreen::new(reg.clone(), &slot, &spec.title, spec.layout)))
        }
        Reply::Request(r) => Response::App(A::from(r)),
        Reply::Input(spec) => {
            let (reg2, slot, id) = (reg.clone(), slot.to_string(), id.to_string());
            let done = move |text: String| {
                let r = reg2.borrow_mut().event(&slot, &id, &Event::Text(text));
                respond(&reg2, &slot, &id, r)
            };
            Response::Push(Box::new(Keyboard::new(spec, Box::new(done))))
        }
    }
}

impl<A: From<Request> + 'static> Screen<A> for SlotScreen {
    fn page(&self) -> &Page {
        &self.page
    }
    fn page_mut(&mut self) -> &mut Page {
        &mut self.page
    }

    fn info(&mut self, sel: usize) -> Info {
        let Some(it) = self.page.items.get(sel) else { return Info::default() };
        let id = it.id.clone();
        let fallback = Info {
            kicker: self.page.title.to_uppercase(),
            title: it.label.clone(),
            body: it.help.clone().unwrap_or_default(),
            art: it.icon.clone().map_or(super::page::Art::None, super::page::Art::Icon),
            accent: it.accent,
            ..Info::default()
        };
        self.reg.borrow_mut().info(&self.slot, &id).unwrap_or(fallback)
    }

    fn event(&mut self, o: Outcome, _cur: &Cursor) -> Response<A> {
        let (id, ev) = match o {
            Outcome::Back => return Response::Pop,
            Outcome::Activate(id) => (id, Event::Activate),
            Outcome::Changed(id, c) => (id, Event::Changed(c)),
            Outcome::Moved => return Response::Redraw,
            _ => return Response::None,
        };
        let reply = self.reg.borrow_mut().event(&self.slot, &id, &ev);
        if reply == Reply::Refresh {
            self.refresh();
        }
        respond(&self.reg, &self.slot, &id, reply)
    }

    fn shown(&mut self) {
        self.refresh();
    }

    fn tick(&mut self) -> bool {
        if self.reg.borrow().live(&self.slot) {
            self.refresh();
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pocket::page::{Key, Ui};
    use crate::pocket::sound::Sounds;
    use crate::draw::Canvas;

    /// A provider like a plugin would be: a tile in Settings that opens a
    /// page with a switch
    struct Demo {
        on: bool,
    }

    impl Provider for Demo {
        fn name(&self) -> &str {
            "demo"
        }
        fn items(&mut self, slot: &str) -> Vec<(i32, Item)> {
            match slot {
                slot::SETTINGS => vec![(1000, Item::new("open", "Demo", Control::Action).icon("tools"))],
                "demo/main" => vec![(0, Item::new("sw", "Switch", Control::Toggle(self.on)))],
                _ => vec![],
            }
        }
        fn event(&mut self, slot: &str, id: &str, ev: &Event) -> Reply {
            match (slot, id, ev) {
                (slot::SETTINGS, "open", Event::Activate) => {
                    Reply::Open(PageSpec { id: "main".into(), title: "Demo".into(), layout: Layout::List { info_h: 56 } })
                }
                ("demo/main", "sw", Event::Changed(Control::Toggle(on))) => {
                    self.on = *on;
                    Reply::Toast(format!("Switch {}", if *on { "on" } else { "off" }))
                }
                _ => Reply::None,
            }
        }
    }

    struct Builtin;
    impl Provider for Builtin {
        fn name(&self) -> &str {
            "system"
        }
        fn items(&mut self, slot: &str) -> Vec<(i32, Item)> {
            match slot {
                slot::SETTINGS => vec![(10, Item::new("display", "Display", Control::Action))],
                _ => vec![],
            }
        }
        fn event(&mut self, _: &str, _: &str, _: &Event) -> Reply {
            Reply::None
        }
    }

    #[derive(Debug, PartialEq)]
    enum App {
        Req(Request),
    }
    impl From<Request> for App {
        fn from(r: Request) -> App {
            App::Req(r)
        }
    }

    #[test]
    fn a_provider_adds_a_tile_and_a_page() {
        let reg = Registry::new();
        reg.borrow_mut().register(Box::new(Demo { on: false }));
        reg.borrow_mut().register(Box::new(Builtin));
        let ids: Vec<String> = reg.borrow_mut().items(slot::SETTINGS).into_iter().map(|i| i.id).collect();
        assert_eq!(ids, ["system:display", "demo:open"]);

        let root = SlotScreen::new(reg.clone(), slot::SETTINGS, "Settings", Layout::Grid { cols: 3 });
        let mut ui: Ui<App> = Ui::new(Box::new(root), Canvas::new(1, 1), Sounds::new(false));
        ui.key(Key::Right);
        ui.key(Key::A);
        assert_eq!(ui.depth(), 2);
        ui.key(Key::A); // flip the switch
        assert_eq!(ui.top().page().items[0].control, Control::Toggle(true));
        ui.key(Key::B);
        assert_eq!(ui.depth(), 1);
    }
}
