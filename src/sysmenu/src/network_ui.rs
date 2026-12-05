// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings › Network: Wi-Fi on USB adapters (wifi.rs talks to
//! wpa_supplicant, rootfs/wifi starts it), a provider of the "settings"
//! slot like settings_ui.rs.
//!
//!   network/main    Wi-Fi (on/off), Status, Networks, Saved networks
//!   network/found   the networks a scan found: A connects (a password on
//!                   the on-screen keyboard when one is needed)
//!   network/saved   the networks in the file: A twice forgets one
//!
//! The pages are live (asked again about once a second): the status and the
//! scan results change by themselves. While Networks is open a new scan is
//! started every SCAN_EVERY.

use std::time::{Duration, Instant};

use ui::pocket::art::Icon;
use ui::pocket::keyboard::InputSpec;
use ui::pocket::page::{Art, Control, Info, Item, Layout};
use ui::pocket::registry::{slot, Event, PageSpec, Provider, Reply};

use crate::session::SharedStore;
use crate::wifi::{self, Ctrl, Found, Saved, Status};

const STAGE: &str = "sysmenu";
pub const NAME: &str = "network";
/// Its tile in Settings: the first, before Display (settings_ui.rs GROUPS: 0, 10, ...)
const ORDER: i32 = -10;
const SCAN_EVERY: Duration = Duration::from_secs(10);

/// What the adapter says, read once per refresh
#[derive(Default)]
struct Now {
    adapter: bool,
    /// wpa_supplicant runs on it
    ctrl: bool,
    status: Status,
    found: Vec<Found>,
    saved: Vec<Saved>,
}

pub struct NetworkSettings {
    store: SharedStore,
    last_scan: Option<Instant>,
    /// the network whose "forget" was pressed once
    armed: Option<String>,
}

impl NetworkSettings {
    pub fn new(store: SharedStore) -> NetworkSettings {
        NetworkSettings { store, last_scan: None, armed: None }
    }

    fn on(&self) -> bool {
        self.store.borrow().values.wifi
    }

    fn ctrl() -> Option<Ctrl> {
        Ctrl::open(&wifi::iface()?).ok()
    }

    fn read(&self, scan_results: bool) -> Now {
        let mut n = Now { adapter: !wifi::adapters().is_empty(), ..Now::default() };
        if let Some(c) = Self::ctrl() {
            n.ctrl = true;
            n.status = wifi::status(&c).unwrap_or_default();
            n.saved = wifi::saved(&c).unwrap_or_default();
            if scan_results {
                n.found = wifi::found(&c).unwrap_or_default();
            }
        }
        n
    }

    /// "Home, 192.168.1.20", "No adapter", "Off"...
    fn status_text(&self, n: &Now) -> String {
        if !self.on() {
            return "Off".into();
        }
        if !n.adapter {
            return "No adapter".into();
        }
        if !n.ctrl {
            return "Starting".into();
        }
        let s = &n.status;
        let ssid = s.ssid.clone().unwrap_or_default();
        match s.state.as_str() {
            "COMPLETED" => match &s.ip {
                Some(ip) => format!("{ssid}, {ip}"),
                None => format!("{ssid}, getting an address"),
            },
            "AUTHENTICATING" | "ASSOCIATING" | "ASSOCIATED" | "4WAY_HANDSHAKE" | "GROUP_HANDSHAKE" => "Connecting".into(),
            _ => match n.saved.iter().find(|s| s.blocked) {
                Some(b) => format!("{}: wrong password?", b.ssid),
                None => "Not connected".into(),
            },
        }
    }

    /// Scan now if the last one is old
    fn maybe_scan(&mut self) {
        if self.last_scan.is_some_and(|t| t.elapsed() < SCAN_EVERY) {
            return;
        }
        if let Some(c) = Self::ctrl() {
            if let Err(e) = wifi::scan(&c) {
                ui::log::log(STAGE, &format!("wifi: scan: {e}"));
            }
            self.last_scan = Some(Instant::now());
        }
    }

    fn page_items(&mut self, page: &str) -> Vec<Item> {
        let it = |id: &str, label: &str, c: Control| Item::new(id, label, c);
        match page {
            "main" => {
                let n = self.read(false);
                let status = ui::pocket::art::fit(&self.status_text(&n), 190, ui::pocket::art::Face::Regular);
                vec![
                    it("wifi", "Wi-Fi", Control::Toggle(self.on())),
                    it("status", "Status", Control::Info(status)),
                    it("found", "Networks", Control::Open(None)),
                    it("saved", "Saved networks", Control::Open(Some(n.saved.len().to_string()))),
                ]
            }
            "found" => {
                self.maybe_scan();
                let n = self.read(true);
                let current = n.status.connected().then(|| n.status.ssid.clone()).flatten();
                let mut rows: Vec<Item> = n
                    .found
                    .iter()
                    .map(|f| {
                        let q = f.quality();
                        let saved = n.saved.iter().any(|s| s.ssid == f.ssid);
                        let detail = if current.as_deref() == Some(f.ssid.as_str()) {
                            "Connected".to_string()
                        } else if f.unsupported {
                            "Not supported".into()
                        } else if saved {
                            format!("Saved {q}%")
                        } else if !f.secure {
                            format!("Open {q}%")
                        } else {
                            format!("{q}%")
                        };
                        it(&format!("n:{}", wifi::hex(&f.ssid)), &f.ssid, Control::Detail(detail))
                    })
                    .collect();
                // the one in use first
                if let Some(i) = rows.iter().position(|r| matches!(&r.control, Control::Detail(d) if d == "Connected")) {
                    let r = rows.remove(i);
                    rows.insert(0, r);
                }
                if rows.is_empty() {
                    rows.push(it("searching", "Searching...", Control::Info(String::new())));
                }
                rows
            }
            "saved" => {
                let n = self.read(false);
                let mut rows: Vec<Item> = n
                    .saved
                    .iter()
                    .map(|s| {
                        let id = format!("s:{}", wifi::hex(&s.ssid));
                        let label = if self.armed.as_deref() == Some(id.as_str()) {
                            "Press A again to forget".to_string()
                        } else {
                            s.ssid.clone()
                        };
                        let detail = if s.current && n.status.connected() { "Connected" } else { "" };
                        it(&id, &label, Control::Detail(detail.into()))
                    })
                    .collect();
                if rows.is_empty() {
                    rows.push(it("none", "No saved networks", Control::Info(String::new())));
                }
                rows
            }
            _ => vec![],
        }
    }

    fn help(&self, page: &str, id: &str) -> String {
        match (page, id) {
            ("main", "wifi") => "Wi-Fi on a USB adapter in the OTG port. Off: every adapter is off, saving power.".into(),
            ("main", "status") => "The network in use and the console's address on it.".into(),
            ("main", "found") => "The networks around: pick one to connect, with its password the first time.".into(),
            ("main", "saved") => "The networks the console joins by itself. Forget one to type its password again.".into(),
            ("found", "searching") => "Looking for networks. It takes a few seconds.".into(),
            ("found", _) => "A connects. The password is asked only the first time.".into(),
            ("saved", "none") => "Networks are saved when you connect to them.".into(),
            ("saved", _) => "A twice forgets this network and its password.".into(),
            _ => String::new(),
        }
    }

    fn open(id: &str, title: &str) -> Reply {
        Reply::Open(PageSpec { id: id.into(), title: title.into(), layout: Layout::List { info_h: 56 } })
    }

    /// Ready to talk to wpa_supplicant, or why not
    fn ready(&self) -> Result<Ctrl, Reply> {
        if !self.on() {
            return Err(Reply::Error("Wi-Fi is off".into()));
        }
        if wifi::adapters().is_empty() {
            return Err(Reply::Error("No Wi-Fi adapter".into()));
        }
        Self::ctrl().ok_or_else(|| Reply::Error("Wi-Fi is starting".into()))
    }

    fn connect(&self, ssid: &str, password: Option<&str>) -> Reply {
        let c = match self.ready() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match wifi::connect(&c, ssid, password) {
            Ok(()) => {
                ui::log::log(STAGE, &format!("wifi: connecting to {ssid}"));
                Reply::Toast(format!("Connecting to {ssid}"))
            }
            Err(e) => {
                ui::log::log(STAGE, &format!("wifi: connect to {ssid}: {e}"));
                Reply::Error("Not connected".into())
            }
        }
    }

    /// A on a network found
    fn pick(&self, ssid: &str) -> Reply {
        let c = match self.ready() {
            Ok(c) => c,
            Err(r) => return r,
        };
        let Some(f) = wifi::found(&c).unwrap_or_default().into_iter().find(|f| f.ssid == ssid) else {
            return Reply::Error("Out of reach".into());
        };
        let st = wifi::status(&c).unwrap_or_default();
        if st.connected() && st.ssid.as_deref() == Some(ssid) {
            return Reply::Toast("Already connected".into());
        }
        if f.unsupported {
            return Reply::Error("WEP and enterprise networks: not supported".into());
        }
        let saved = wifi::saved(&c).unwrap_or_default().iter().any(|s| s.ssid == ssid);
        if saved || !f.secure {
            return self.connect(ssid, None);
        }
        Reply::Input(InputSpec { title: "Wi-Fi password".into(), prompt: ssid.into(), text: String::new(), min: 8, max: 63 })
    }

    fn forget(&self, ssid: &str) -> Reply {
        let c = match self.ready() {
            Ok(c) => c,
            Err(r) => return r,
        };
        match wifi::forget(&c, ssid) {
            Ok(()) => {
                ui::log::log(STAGE, &format!("wifi: {ssid} forgotten"));
                Reply::Toast(format!("{ssid} forgotten"))
            }
            Err(e) => {
                ui::log::log(STAGE, &format!("wifi: forget {ssid}: {e}"));
                Reply::Error("Not forgotten".into())
            }
        }
    }
}

impl Provider for NetworkSettings {
    fn name(&self) -> &str {
        NAME
    }

    fn items(&mut self, s: &str) -> Vec<(i32, Item)> {
        if s == slot::SETTINGS {
            let sub = if !self.on() {
                "Wi-Fi off".to_string()
            } else if wifi::adapters().is_empty() {
                "no adapter".into()
            } else {
                let n = self.read(false);
                let connected = n.status.connected();
                match n.status.ssid.filter(|_| connected) {
                    Some(ssid) => ssid,
                    None => "not connected".into(),
                }
            };
            let it = Item::new("network", "Network", Control::Open(None))
                .icon("network")
                .sub(&sub)
                .help("Wi-Fi on a USB adapter: networks, passwords, status.");
            return vec![(ORDER, it)];
        }
        let Some(page) = s.strip_prefix("network/") else { return vec![] };
        self.page_items(page)
            .into_iter()
            .enumerate()
            .map(|(i, mut it)| {
                it.icon = Some(Icon::named("network"));
                it.help = Some(self.help(page, &it.id));
                (i as i32, it)
            })
            .collect()
    }

    fn info(&mut self, s: &str, id: &str) -> Option<Info> {
        if s == slot::SETTINGS {
            return Some(Info {
                kicker: "SETTINGS".into(),
                title: "Network".into(),
                line: "4 settings".into(),
                body: "Wi-Fi, Status, Networks, Saved networks.".into(),
                art: Art::Icon(Icon::named("network")),
                ..Info::default()
            });
        }
        let page = s.strip_prefix("network/")?;
        let kicker = match id.split_once(':') {
            Some(("n" | "s", h)) => wifi::unhex(h).unwrap_or_default(),
            _ => match id {
                "wifi" => "Wi-Fi".into(),
                "status" => "Status".into(),
                "found" => "Networks".into(),
                "saved" => "Saved networks".into(),
                _ => String::new(),
            },
        };
        Some(Info {
            kicker: kicker.to_uppercase(),
            body: self.help(page, id),
            art: Art::Icon(Icon::named("network")),
            ..Info::default()
        })
    }

    fn live(&self, s: &str) -> bool {
        s.starts_with("network/")
    }

    fn event(&mut self, s: &str, id: &str, ev: &Event) -> Reply {
        let armed = std::mem::take(&mut self.armed).as_deref() == Some(id);
        if s == slot::SETTINGS {
            return Self::open("main", "Network");
        }
        let Some(page) = s.strip_prefix("network/") else { return Reply::None };
        let ssid = id.split_once(':').and_then(|(_, h)| wifi::unhex(h));
        match (page, id, ev, ssid) {
            ("main", "wifi", Event::Changed(Control::Toggle(on)), _) => {
                let on = *on;
                self.store.borrow_mut().update(|v| v.wifi = on);
                ui::log::log(STAGE, &format!("wifi: {}", if on { "on" } else { "off" }));
                Reply::Refresh
            }
            ("main", "found", Event::Activate, _) => match self.ready() {
                Ok(_) => {
                    self.last_scan = None;
                    Self::open("found", "Networks")
                }
                Err(r) => r,
            },
            ("main", "saved", Event::Activate, _) => match self.ready() {
                Ok(_) => Self::open("saved", "Saved networks"),
                Err(r) => r,
            },
            ("found", _, Event::Activate, Some(ssid)) => self.pick(&ssid),
            ("found", _, Event::Text(p), Some(ssid)) => self.connect(&ssid, Some(p)),
            ("saved", _, Event::Activate, Some(_)) if !armed => {
                self.armed = Some(id.to_string());
                Reply::Refresh
            }
            // the row goes at the next refresh (a live page)
            ("saved", _, Event::Activate, Some(ssid)) => self.forget(&ssid),
            _ => Reply::None,
        }
    }
}
