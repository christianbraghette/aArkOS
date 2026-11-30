// SPDX-License-Identifier: GPL-3.0-or-later
//! hello: the example aArkOS plugin. A tile in Settings that opens a page
//! (a switch and a choice it remembers, a button that greets), and an
//! entry on the home row.

use aarkos_plugin::{host, Control, Event, Info, Item, Layout, Open, Plugin, Reply};

const COLOURS: [&str; 3] = ["Pink", "Gold", "Lake"];

#[derive(Default)]
struct Hello {
    /// times greeted (this session)
    count: u32,
}

fn loud() -> bool {
    host::get("loud").as_deref() == Some("1")
}

fn colour() -> usize {
    host::get("colour").and_then(|c| c.parse().ok()).unwrap_or(0).min(COLOURS.len() - 1)
}

impl Plugin for Hello {
    fn items(&mut self, slot: &str) -> Vec<Item> {
        match slot {
            "settings" => vec![Item::new("open", "Hello", Control::Open(None))
                .icon("wave")
                .sub("a plugin")
                .help("An example plugin: a page of its own, settings it remembers.")],
            "home" => vec![Item::new("greet", "Hello", Control::Action).icon("wave").sub("PLUGIN")],
            "hello/main" => vec![
                Item::new("loud", "Shout", Control::Toggle(loud())).help("Greet in capitals."),
                Item::new(
                    "colour",
                    "Favourite colour",
                    Control::Choice { options: COLOURS.iter().map(|s| s.to_string()).collect(), index: colour() },
                )
                .help("Remembered in the plugin's own store."),
                Item::new("greet", "Say hello", Control::Detail(format!("{} so far", self.count)))
                    .help("A message at the bottom of the screen."),
            ],
            _ => vec![],
        }
    }

    fn info(&mut self, slot: &str, id: &str) -> Option<Info> {
        (slot == "home" && id == "greet").then(|| Info {
            kicker: "PLUGIN".into(),
            title: "Hello".into(),
            line: format!("Favourite colour: {}", COLOURS[colour()]),
            body: "Press A for a greeting.".into(),
            icon: Some("wave".into()),
        })
    }

    fn event(&mut self, slot: &str, id: &str, ev: Event) -> Reply {
        match (slot, id, ev) {
            ("settings", "open", Event::Activate) => {
                Reply::Open(Open { id: "main".into(), title: "Hello".into(), layout: Layout::List })
            }
            ("hello/main", "loud", Event::Changed(Control::Toggle(on))) => {
                host::set("loud", if on { "1" } else { "0" });
                Reply::None
            }
            ("hello/main", "colour", Event::Changed(Control::Choice { index, .. })) => {
                host::set("colour", &index.to_string());
                Reply::None
            }
            (_, "greet", Event::Activate) => {
                self.count += 1;
                host::log(&format!("greeting number {}", self.count));
                let msg = format!("Hello in {}!", COLOURS[colour()]);
                host::set("last", &host::now().to_string());
                Reply::Toast(if loud() { msg.to_uppercase() } else { msg })
            }
            _ => Reply::None,
        }
    }
}

aarkos_plugin::export!(Hello);
