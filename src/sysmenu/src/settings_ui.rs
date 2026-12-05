// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings (docs/mockups/pocket 03-04): the built-in groups of the
//! "settings" slot, as a provider of the pocket registry. Plugins add their
//! own groups to the same slot.
//!
//!   settings          Display, Sound, System, Tweaks, Emulation, About
//!                     (tiles, 4 a row; Network is network_ui.rs')
//!   system/display    Brightness, Screen off after, Dim before screen off
//!   system/sound      Volume, Menu sounds
//!   system/system     Performance, Sleep after, Power key, Performance
//!                     overlay, USB to a computer, Date and time, Update
//!   system/update     the build installed, the one in EASYROMS/updates,
//!                     "Install" (written in the background), "Restart now"
//!                     (update.rs)
//!   system/datetime   the five fields of the clock and "Set the clock"
//!   system/tweaks     RAM top speed, CPU top speed, GPU top speed, CPU
//!                     undervolt, Logic undervolt, Apply, Apply and test,
//!                     Test
//!   system/emulation  RetroArch settings, Reset RetroArch settings
//!   system/about      version, kernel, card, battery, memory, temperature
//!
//! Every change goes through the settings in memory (ui::settings::Store):
//! applied and saved at once. But the tweaks (top speeds, undervolt) live
//! in config.txt and take effect after a restart (tweaks.rs): "Apply" and
//! "Apply and test" write them, "Test" leaves them as they are; each asks
//! the firmware for a start or a test (tweaks::ask) and the daemon to
//! restart (the request "reboot").

use ui::pocket::page::{Art, Control, Info, Item, Layout};
use ui::pocket::art::Icon;
use ui::pocket::registry::{slot, Event, PageSpec, Provider, Reply, Request};
use ui::settings::{self, PerfOverlay, PowerKey, Profile, Settings, UsbPc};
use ui::status;

use crate::clock;
use crate::session::SharedStore;
use crate::tweaks::{self, Tweaks};
use crate::update::{self, Build};

const STAGE: &str = "sysmenu";
/// volume / brightness step, percent
const STEP: i32 = 5;
const RA_DEFAULTS: &str = "/usr/share/r36s/retroarch.cfg";
const RA_USER_DIR: &str = "/root/.config/retroarch";
const PROFILES: [Profile; 3] = [Profile::Powersave, Profile::Balanced, Profile::Performance];
const PERF: [PerfOverlay; 3] = [PerfOverlay::Off, PerfOverlay::Compact, PerfOverlay::Full];
const POWER_KEYS: [PowerKey; 2] = [PowerKey::Sleep, PowerKey::Menu];
const USB_PC: [UsbPc; 4] = [UsbPc::Off, UsbPc::Files, UsbPc::Console, UsbPc::Both];

/// The OTG port changes role by a switch (original and Soysauce boards: no
/// ID pin), not by the cable (clone): see rootfs/usb-gadget
fn usb_role_switch() -> bool {
    std::fs::read_dir("/sys/class/usb_role").is_ok_and(|mut d| d.next().is_some())
}

/// The provider's name: its pages are "system/<page>"
pub const NAME: &str = "system";

/// The date page: [year, month, day, hour, minute]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateEdit {
    pub v: [i32; 5],
}

impl DateEdit {
    pub fn new(v: [i32; 5]) -> DateEdit {
        let mut d = DateEdit { v };
        d.v[0] = d.v[0].clamp(clock::YEAR_MIN, clock::YEAR_MAX);
        d.fix_day();
        d
    }

    /// 31 January -> February: the last day of February
    fn fix_day(&mut self) {
        let max = clock::days_in_month(self.v[0], self.v[1] as u32) as i32;
        self.v[2] = self.v[2].clamp(1, max.max(1));
    }

    /// The options of field `f` and the index of its value
    fn field(&self, f: usize) -> (Vec<String>, usize) {
        match f {
            0 => ((clock::YEAR_MIN..=clock::YEAR_MAX).map(|y| y.to_string()).collect(), (self.v[0] - clock::YEAR_MIN) as usize),
            1 => (clock::MONTHS.iter().map(|m| m.to_string()).collect(), (self.v[1] - 1) as usize),
            2 => {
                let n = clock::days_in_month(self.v[0], self.v[1] as u32);
                ((1..=n).map(|d| d.to_string()).collect(), (self.v[2] - 1) as usize)
            }
            3 => ((0..24).map(|h| format!("{h:02}")).collect(), self.v[3] as usize),
            _ => ((0..60).map(|m| format!("{m:02}")).collect(), self.v[4] as usize),
        }
    }

    /// Field `f` set to option `i`
    fn set(&mut self, f: usize, i: usize) {
        let i = i as i32;
        match f {
            0 => self.v[0] = clock::YEAR_MIN + i,
            1 => self.v[1] = i + 1,
            2 => self.v[2] = i + 1,
            3 => self.v[3] = i,
            _ => self.v[4] = i,
        }
        self.fix_day();
    }

    pub fn apply(&self) -> std::io::Result<()> {
        let [y, mo, d, h, mi] = self.v;
        clock::set_local(y, mo as u32, d as u32, h as u32, mi as u32)
    }
}

/// The read-only facts of the About page
pub struct About {
    pub version: String,
    /// for the tile: "aArkOS 8cb823d"
    pub short: String,
    pub kernel: String,
    pub card: String,
    pub battery: String,
    pub memory: String,
    pub temperature: String,
}

impl About {
    pub fn read() -> About {
        let release = std::fs::read_to_string("/etc/aarkos-release")
            .ok()
            .and_then(|t| t.lines().map(str::trim).find(|l| !l.is_empty()).map(String::from));
        let build = update::installed().map(|b| b.id);
        let slot = update::slot().map(|s| format!(", system {s}")).unwrap_or_default();
        let (version, short) = match (release, build) {
            (Some(r), _) => (r.clone(), r),
            (None, Some(id)) => (format!("aArkOS {id}{slot}"), format!("aArkOS {}", &id[..id.len().min(7)])),
            (None, None) => ("unknown".into(), "aArkOS".into()),
        };
        let mut a = About {
            version,
            short,
            kernel: String::new(),
            card: String::new(),
            battery: String::new(),
            memory: String::new(),
            temperature: String::new(),
        };
        a.refresh();
        a
    }

    /// Read the changing values again
    pub fn refresh(&mut self) {
        self.kernel = kernel();
        self.card = card("/roms");
        self.battery = match status::battery() {
            Some(b) => format!("{}%, {}", b.percent, if b.charging { "charging" } else { "discharging" }),
            None => "none".into(),
        };
        self.memory = memory();
        self.temperature = std::fs::read_to_string("/sys/class/thermal/thermal_zone0/temp")
            .ok()
            .and_then(|t| t.trim().parse::<i64>().ok())
            .map_or("unknown".into(), |t| format!("{} °C", t / 1000));
    }
}

fn kernel() -> String {
    // SAFETY: uname fills a zeroed struct; release is NUL-terminated.
    unsafe {
        let mut u: libc::utsname = std::mem::zeroed();
        if libc::uname(&mut u) != 0 {
            return "unknown".into();
        }
        let r = std::ffi::CStr::from_ptr(u.release.as_ptr());
        format!("Linux {}", r.to_string_lossy())
    }
}

/// "21.4 GB free of 58.2 GB"
fn card(path: &str) -> String {
    let Ok(p) = std::ffi::CString::new(path) else { return "unknown".into() };
    // SAFETY: statvfs with a valid path and a zeroed struct.
    let st = unsafe {
        let mut st: libc::statvfs = std::mem::zeroed();
        if libc::statvfs(p.as_ptr(), &mut st) != 0 {
            return "not found".into();
        }
        st
    };
    let gb = |blocks: u64| blocks as f64 * st.f_frsize as f64 / 1e9;
    format!("{:.1} GB free of {:.1} GB", gb(st.f_bavail as u64), gb(st.f_blocks as u64))
}

/// "312 / 981 MB, zram 40 MB"
fn memory() -> String {
    let (mut total, mut avail) = (0u64, 0u64);
    for l in std::fs::read_to_string("/proc/meminfo").unwrap_or_default().lines() {
        let mut it = l.split_whitespace();
        match (it.next(), it.next().and_then(|v| v.parse().ok())) {
            (Some("MemTotal:"), Some(v)) => total = v,
            (Some("MemAvailable:"), Some(v)) => avail = v,
            _ => {}
        }
    }
    let mut s = format!("{} / {} MB", (total - avail.min(total)) / 1024, total / 1024);
    // mm_stat: orig_data_size compr_data_size mem_used_total ...
    let stat: Vec<u64> = std::fs::read_to_string("/sys/block/zram0/mm_stat")
        .unwrap_or_default()
        .split_whitespace()
        .filter_map(|v| v.parse().ok())
        .collect();
    if stat.len() > 2 && stat[0] > 0 {
        s += &format!(", zram {} MB", stat[2] >> 20);
    }
    s
}

/// "25 Nov 2026  21:47"
pub fn date_text(v: [i32; 5]) -> String {
    let m = clock::MONTHS[(v[1].clamp(1, 12) - 1) as usize];
    format!("{} {m} {}  {:02}:{:02}", v[2], v[0], v[3], v[4])
}

fn minutes(m: u32) -> String {
    if m == 0 {
        "Never".into()
    } else {
        format!("{m} min")
    }
}

fn profile_name(p: Profile) -> &'static str {
    match p {
        Profile::Powersave => "Powersave",
        Profile::Balanced => "Balanced",
        Profile::Performance => "Performance",
    }
}

/// Day of the week (Sakamoto's method)
pub fn weekday(y: i32, m: i32, d: i32) -> &'static str {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = if m < 3 { y - 1 } else { y };
    let i = (y + y / 4 - y / 100 + y / 400 + T[(m.clamp(1, 12) - 1) as usize] + d).rem_euclid(7);
    ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"][i as usize]
}

/// Copy the aArkOS RetroArch defaults over the user's settings
fn reset_retroarch() -> std::io::Result<()> {
    std::fs::create_dir_all(RA_USER_DIR)?;
    std::fs::copy(RA_DEFAULTS, format!("{RA_USER_DIR}/retroarch.cfg"))?;
    // SAFETY: plain sync(2): the card may be pulled out next
    unsafe { libc::sync() };
    Ok(())
}

/// A choice among `names`, `cur` selected (the nearest when not there)
fn choice(names: Vec<String>, cur: usize) -> Control {
    let index = cur.min(names.len().saturating_sub(1));
    Control::Choice { options: names, index }
}

/// The index in `list` of `v`, or of the nearest value above it
fn nearest(list: &[u32], v: u32) -> usize {
    list.iter().position(|&x| x >= v).unwrap_or(list.len() - 1)
}

/// "1512 MHz", "1608 MHz OC"
fn cpu_name(mhz: u32) -> String {
    if mhz > tweaks::CPU[0] {
        format!("{mhz} MHz OC")
    } else {
        format!("{mhz} MHz")
    }
}

/// "786 MHz", "924 MHz OC", "333 MHz" (the loader's)
fn ddr_name(mhz: u32) -> String {
    match mhz {
        0 => "333 MHz".into(),
        924 | 1032 => format!("{mhz} MHz OC"),
        m => format!("{m} MHz"),
    }
}

/// "600 MHz"
fn gpu_name(mhz: u32) -> String {
    format!("{mhz} MHz")
}

fn uv_name(mv: u32) -> String {
    if mv == 0 {
        "Off".into()
    } else {
        format!("-{mv} mV")
    }
}

/// The groups: (id, label, icon, sub-label)
const GROUPS: [(&str, &str, &str, &str); 6] = [
    ("display", "Display", "display", "brightness, sleep"),
    ("sound", "Sound", "sound", "volume, blips"),
    ("system", "System", "system", "speed, power key"),
    ("tweaks", "Tweaks", "tools", "speeds, undervolt"),
    ("emulation", "Emulation", "emulation", "RetroArch"),
    ("about", "About", "about", ""),
];

pub struct SystemSettings {
    store: SharedStore,
    in_game: bool,
    date: DateEdit,
    /// the action pressed once ("reset", "apply", "apply_test", "test"):
    /// the next press of it does it
    armed: Option<String>,
    about: About,
    /// the tweaks in config.txt, and as edited on the page
    tweaks_now: Tweaks,
    tweaks: Tweaks,
    /// how the last trial of tweaks ended
    tweaks_result: Option<String>,
    /// the Update page: installed, found (read when it opens), the
    /// install going on (read while the page is shown)
    installed: Option<Build>,
    /// the other slot: its letter, its build, U-Boot came back from it
    previous: Option<(char, Build, bool)>,
    found: Option<(std::path::PathBuf, Build)>,
    state: update::State,
}

impl SystemSettings {
    pub fn new(store: SharedStore, in_game: bool) -> SystemSettings {
        let t = Tweaks::read();
        SystemSettings {
            store,
            in_game,
            date: DateEdit::new(clock::now_local()),
            armed: None,
            about: About::read(),
            tweaks_now: t,
            tweaks: t,
            tweaks_result: tweaks::last_result(),
            installed: None,
            previous: None,
            found: None,
            state: update::State::Idle,
        }
    }

    /// The help of a row of Tweaks: what it does, then what its press
    /// would do (or how the last trial ended)
    fn tweaks_help(&self, id: &str) -> String {
        let changed = self.tweaks != self.tweaks_now;
        let new = self.tweaks.describe();
        let mut h = match id {
            "ram_top" => "Top memory speed, always used by Performance. 924 and 1032 MHz are overclocks.".to_string(),
            "cpu_max" => "Top CPU speed. 1560 and 1608 MHz are overclocks, at up to 1.4 V.".into(),
            "gpu_max" => "Top GPU speed. 600 MHz is above Rockchip's 520; 400 runs cooler.".into(),
            "cpu_uv" => "Lower CPU voltage at every speed: less heat and power, same speed.".into(),
            "logic_uv" => "Lower voltage for the GPU, the memory and the bus (one rail).".into(),
            "apply" if changed => format!("Restarts with {new}, no test: kept if the system starts."),
            "apply_test" if changed => format!("Restarts and tests {new} for 5 min: kept if it passes."),
            "test" => format!("Restarts and tests the values in use for 5 min: {}.", self.tweaks_now.describe()),
            _ => format!("Now: {}.", self.tweaks_now.describe()),
        };
        if changed && !matches!(id, "apply" | "apply_test" | "test") {
            h += " Apply to use the new values.";
        } else if let Some(r) = self.tweaks_result.as_ref().filter(|_| !changed) {
            h += &format!(" Last: {r}");
        }
        h
    }

    /// "apply", "apply_test" (the page's values into config.txt) or "test"
    /// (config.txt as it is): what the next power on does (tweaks::ask),
    /// then the restart
    fn restart_with_tweaks(&self, id: &str) -> Reply {
        let what = if id == "apply" { tweaks::Ask::Boot } else { tweaks::Ask::Test };
        let wrote = if id == "test" { Ok(()) } else { self.tweaks.write() };
        match wrote.and_then(|()| tweaks::ask(what)) {
            Ok(()) => {
                let t = if id == "test" { &self.tweaks_now } else { &self.tweaks };
                ui::log::log(STAGE, &format!("tweaks: {id}: {}, restarting", t.describe()));
                Reply::Request(Request::Action("reboot".into()))
            }
            Err(e) => {
                ui::log::log(STAGE, &format!("tweaks: {id}: cannot write the BOOT partition: {e}"));
                Reply::Error("BOOT partition not written".into())
            }
        }
    }

    /// "Install": pressed twice, then rootfs/r36s-update writes the zip to
    /// the other slot in the background; the page shows how far it is
    fn install(&mut self, armed: bool) -> Reply {
        let Some((zip, f)) = self.found.clone() else {
            return Reply::Error("No update in the updates folder".into());
        };
        if self.installed.as_ref().is_some_and(|i| i.id == f.id) {
            return Reply::Toast("This build is installed".into());
        }
        if !armed {
            self.armed = Some("install".into());
            return Reply::Refresh;
        }
        match update::start(&zip) {
            Ok(()) => {
                ui::log::log(STAGE, &format!("update: installing build {} from {}", f.id, zip.display()));
                Reply::Refresh
            }
            Err(e) => {
                ui::log::log(STAGE, &format!("update: cannot start the install: {e}"));
                Reply::Error("Install not started".into())
            }
        }
    }

    /// "Restart now", after an install: pressed twice (the r36s-update
    /// service switches to the new slot while the system goes down)
    fn restart(&mut self, armed: bool) -> Reply {
        if self.in_game {
            return Reply::Error("Quit the game first".into());
        }
        if !armed {
            self.armed = Some("restart".into());
            return Reply::Refresh;
        }
        ui::log::log(STAGE, "update: restarting into the new system");
        Reply::Request(Request::Action("reboot".into()))
    }

    fn values(&self) -> Settings {
        self.store.borrow().values.clone()
    }

    /// The help of an item (its information panel)
    fn help(&self, page: &str, id: &str) -> String {
        if page == "tweaks" {
            return self.tweaks_help(id);
        }
        if let ("update", "failed", update::State::Failed(why)) = (page, id, &self.state) {
            return format!("Not installed: {why}. The details are in logs/boot.log.");
        }
        self.help_static(page, id).into()
    }

    fn help_static(&self, page: &str, id: &str) -> &'static str {
        let v = self.values();
        match (page, id) {
            ("settings", "display") => "Brightness, Screen off after, Dim before screen off.",
            ("settings", "sound") => "Volume and the sounds of the menus.",
            ("settings", "system") => "Performance, Sleep after, Power key, Performance overlay, USB, Date and time, Update.",
            ("settings", "tweaks") => "Speeds and undervolt: tried after a restart, kept only if a test passes.",
            ("settings", "emulation") => "RetroArch's own settings: video, audio, input.",
            ("settings", "about") => "Version, kernel, games card, battery, memory, temperature.",
            ("display", "brightness") => "How bright the screen is. FN + volume keys change it from anywhere, even in a game.",
            ("display", "screen_off") => "With no button pressed for this long, the screen goes dark.",
            ("display", "dim") => "Half brightness 15 seconds before the screen goes dark.",
            ("sound", "volume") => "The volume keys change it from anywhere.",
            ("sound", "menu_sounds") => "A short blip for each button in Home and the menus.",
            ("system", "profile") => match v.profile {
                Profile::Powersave => "Powersave: CPU, GPU and memory at their lowest speed, longest battery.",
                Profile::Balanced => "Balanced: CPU, GPU and memory speed follow the game.",
                Profile::Performance => "Performance: CPU, GPU and memory at full speed, shorter battery.",
            },
            ("system", "sleep_after") => "Sleeps when no button has been pressed for this long, also while the screen is off.",
            ("system", "power_key") => "What a short press of POWER does. Hold it for 1 s to open the power menu.",
            ("system", "perf_overlay") => "Over a game: CPU, GPU and memory speed, temperature, power. Compact is one line.",
            ("system", "usb_pc") if v.usb_pc != UsbPc::Off && usb_role_switch() => {
                "On this board USB adapters (Wi-Fi, gamepads, sticks) do not work while this is on."
            }
            ("system", "usb_pc") => match v.usb_pc {
                UsbPc::Off => "With a cable to a computer: the games card (files) and a console (serial port).",
                UsbPc::Files => "With a cable to a computer: the games card and the logs, as a phone shows its files.",
                UsbPc::Console => "With a cable to a computer: a serial port with a login (root, no password).",
                UsbPc::Both => "With a cable to a computer: the games card and the logs, and a console on a serial port.",
            },
            ("system", "datetime") => "Set the clock by hand.",
            ("system", "update") => "Install an update copied into the updates folder of the games card.",
            ("update", "installed") => "The build running now.",
            ("update", "previous") if matches!(self.state, update::State::Ready(..)) => {
                "The update just installed: it starts at the next restart."
            }
            ("update", "previous") => {
                "The system before the last update, kept on the card: the recovery menu (hold VOLUME DOWN at power on) can switch back to it."
            }
            ("update", "found") => "The newest build among the zips in the updates folder of the games card.",
            ("update", "install") => {
                "Writes the update next to this system while you keep playing. It starts at the next restart, with your settings. Games and saves are kept."
            }
            ("update", "progress") => "The update is being written next to this system. You can keep playing.",
            ("update", "restart") => {
                "Starts the new system, with your settings. If it does not reach Home, this system comes back by itself."
            }            ("datetime", "set") => "Sets the clock to the date and time above.",
            ("datetime", _) => "LEFT and RIGHT change it; Set the clock to keep it.",
            ("emulation", "retroarch") if self.in_game => "Opens RetroArch's own menu for this game. Leave it with Resume.",
            ("emulation", "retroarch") => "Opens RetroArch's own menu. Leave it with Quit RetroArch.",
            ("emulation", "reset") => "Puts back the RetroArch settings aArkOS came with. Games, saves and save states are kept.",
            _ => "",
        }
    }

    fn page_items(&mut self, page: &str) -> Vec<Item> {
        let v = self.values();
        let it = |id: &str, label: &str, c: Control| Item::new(id, label, c);
        match page {
            "display" => vec![
                it("brightness", "Brightness", Control::Level { value: v.brightness, step: STEP }),
                it(
                    "screen_off",
                    "Screen off after",
                    choice(settings::SCREEN_OFF_MINUTES.iter().map(|&m| minutes(m)).collect(), nearest(&settings::SCREEN_OFF_MINUTES, v.screen_off)),
                ),
                it("dim", "Dim before screen off", Control::Toggle(v.dim)),
            ],
            "sound" => vec![
                it("volume", "Volume", Control::Level { value: v.volume, step: STEP }),
                it("menu_sounds", "Menu sounds", Control::Toggle(v.menu_sounds)),
            ],
            "system" => vec![
                it(
                    "profile",
                    "Performance",
                    choice(PROFILES.iter().map(|p| profile_name(*p).to_string()).collect(), PROFILES.iter().position(|p| *p == v.profile).unwrap_or(1)),
                ),
                it(
                    "sleep_after",
                    "Sleep after",
                    choice(settings::SLEEP_MINUTES.iter().map(|&m| minutes(m)).collect(), nearest(&settings::SLEEP_MINUTES, v.sleep_after)),
                ),
                it(
                    "power_key",
                    "Power key",
                    choice(vec!["Sleep".into(), "Power menu".into()], POWER_KEYS.iter().position(|p| *p == v.power_key).unwrap_or(0)),
                ),
                it(
                    "perf_overlay",
                    "Performance overlay",
                    choice(vec!["Off".into(), "Compact".into(), "Full".into()], PERF.iter().position(|p| *p == v.perf_overlay).unwrap_or(0)),
                ),
                it(
                    "usb_pc",
                    "USB to a computer",
                    choice(
                        vec!["Off".into(), "Files".into(), "Console".into(), "Files + console".into()],
                        USB_PC.iter().position(|m| *m == v.usb_pc).unwrap_or(0),
                    ),
                ),
                it("datetime", "Date and time", Control::Open(Some(date_text(clock::now_local())))),
                it("update", "Update", Control::Open(None)),            ],
            "update" => {
                let none = || "none".to_string();
                let armed = |id: &str| self.armed.as_deref() == Some(id);
                let ready = matches!(self.state, update::State::Ready(..));
                let mut rows = vec![
                    it("installed", "Installed", Control::Info(self.installed.as_ref().map_or_else(none, Build::short))),
                    it(
                        "previous",
                        if ready { "Next system" } else { "Previous system" },
                        Control::Info(self.previous.as_ref().map_or_else(none, |(s, b, rollback)| {
                            if *rollback {
                                format!("{s}: {}, did not start", b.short())
                            } else {
                                format!("{s}: {}", b.short())
                            }
                        })),
                    ),
                    it("found", "In updates", Control::Info(self.found.as_ref().map_or_else(none, |(_, b)| b.short()))),
                ];
                match &self.state {
                    update::State::Busy(what) => rows.push(it("progress", "Installing", Control::Info(what.clone()))),
                    update::State::Ready(..) => {
                        let label = if armed("restart") { "Press A again to restart" } else { "Restart now" };
                        rows.push(it("restart", label, Control::Action));
                    }
                    st => {
                        if matches!(st, update::State::Failed(_)) {
                            rows.push(it("failed", "Last install", Control::Info("failed".into())));
                        }
                        let label = if armed("install") { "Press A again to install" } else { "Install" };
                        rows.push(it("install", label, Control::Action));
                    }
                }
                rows
            }
            "datetime" => {
                let names = ["Year", "Month", "Day", "Hour", "Minute"];
                let mut rows: Vec<Item> = (0..5)
                    .map(|f| {
                        let (opts, i) = self.date.field(f);
                        it(&f.to_string(), names[f], choice(opts, i))
                    })
                    .collect();
                let d = self.date.v;
                rows.push(it("set", "Set the clock", Control::Detail(format!("{} {}", weekday(d[0], d[1], d[2]), date_text(d)))));
                rows
            }
            "tweaks" => {
                let t = self.tweaks;
                let pick = |list: &[u32], v: u32, name: &dyn Fn(u32) -> String| {
                    choice(list.iter().map(|&x| name(x)).collect(), list.iter().position(|&x| x == v).unwrap_or(0))
                };
                let armed = |id: &str| self.armed.as_deref() == Some(id);
                vec![
                    it("ram_top", "RAM top speed", pick(&tweaks::DDR, t.ddr, &ddr_name)),
                    it("cpu_max", "CPU top speed", pick(&tweaks::CPU, t.cpu_max, &cpu_name)),
                    it("gpu_max", "GPU top speed", pick(&tweaks::GPU, t.gpu_max, &gpu_name)),
                    it("cpu_uv", "CPU undervolt", pick(&tweaks::CPU_UV, t.cpu_uv, &uv_name)),
                    it("logic_uv", "Logic undervolt", pick(&tweaks::LOGIC_UV, t.logic_uv, &uv_name)),
                    it("apply", if armed("apply") { "Press A again to restart" } else { "Apply" }, Control::Action),
                    it(
                        "apply_test",
                        if armed("apply_test") { "Press A again to restart and test" } else { "Apply and test" },
                        Control::Action,
                    ),
                    it("test", if armed("test") { "Press A again to restart and test" } else { "Test" }, Control::Action),
                ]
            }
            "emulation" => vec![
                it("retroarch", "RetroArch settings", Control::Open(Some("video, audio, input".into()))),
                it(
                    "reset",
                    if self.armed.as_deref() == Some("reset") { "Press A again to reset" } else { "Reset RetroArch settings" },
                    Control::Action,
                ),
            ],
            "about" => {
                let a = &self.about;
                [
                    ("Version", &a.version),
                    ("Kernel", &a.kernel),
                    ("Games card", &a.card),
                    ("Battery", &a.battery),
                    ("Memory", &a.memory),
                    ("Temperature", &a.temperature),
                ]
                .iter()
                .map(|(l, v)| it(&l.to_lowercase(), l, Control::Info(v.to_string())))
                .collect()
            }
            _ => vec![],
        }
    }

    /// A page of this provider
    fn open(id: &str, title: &str) -> Reply {
        Reply::Open(PageSpec { id: id.into(), title: title.into(), layout: Layout::List { info_h: 56 } })
    }

    /// A changed control on page `page`
    fn changed(&mut self, page: &str, id: &str, c: &Control) -> Reply {
        let index = match c {
            Control::Choice { index, .. } => *index,
            _ => 0,
        };
        let mut store = self.store.borrow_mut();
        match (page, id, c) {
            ("display", "brightness", Control::Level { value, .. }) => {
                store.update(|s| s.brightness = (*value).clamp(settings::BRIGHTNESS_MIN, 100))
            }
            ("display", "screen_off", _) => store.update(|s| s.screen_off = settings::SCREEN_OFF_MINUTES[index]),
            ("display", "dim", Control::Toggle(on)) => store.update(|s| s.dim = *on),
            ("sound", "volume", Control::Level { value, .. }) => store.update(|s| s.volume = *value),
            ("sound", "menu_sounds", Control::Toggle(on)) => store.update(|s| s.menu_sounds = *on),
            ("system", "profile", _) => store.update(|s| s.profile = PROFILES[index]),
            ("system", "sleep_after", _) => store.update(|s| s.sleep_after = settings::SLEEP_MINUTES[index]),
            ("system", "power_key", _) => store.update(|s| s.power_key = POWER_KEYS[index]),
            ("system", "perf_overlay", _) => store.update(|s| s.perf_overlay = PERF[index]),
            ("system", "usb_pc", _) => store.update(|s| s.usb_pc = USB_PC[index]),
            // config.txt values: kept on the page until "Apply and test"
            ("tweaks", t, _) => {
                drop(store);
                match t {
                    "ram_top" => self.tweaks.ddr = tweaks::DDR[index],
                    "cpu_max" => self.tweaks.cpu_max = tweaks::CPU[index],
                    "gpu_max" => self.tweaks.gpu_max = tweaks::GPU[index],
                    "cpu_uv" => self.tweaks.cpu_uv = tweaks::CPU_UV[index],
                    "logic_uv" => self.tweaks.logic_uv = tweaks::LOGIC_UV[index],
                    _ => return Reply::None,
                }
                // the help says what Apply would do
                return Reply::Refresh;
            }
            ("datetime", f, _) => {
                drop(store);
                if let Ok(f) = f.parse() {
                    self.date.set(f, index);
                }
                // the day may change with the month, the weekday with all
                return Reply::Refresh;
            }
            _ => return Reply::None,
        }
        // the value as kept (clamped), and the help of Performance
        Reply::Refresh
    }
}

impl Provider for SystemSettings {
    fn name(&self) -> &str {
        NAME
    }

    fn items(&mut self, s: &str) -> Vec<(i32, Item)> {
        if s == slot::SETTINGS {
            let v = self.values();
            return GROUPS
                .iter()
                .enumerate()
                .map(|(i, (id, label, icon, sub))| {
                    let sub = match *id {
                        "display" => format!("brightness {}%", v.brightness),
                        "sound" => format!("volume {}%", v.volume),
                        "system" => profile_name(v.profile).to_lowercase(),
                        // the numbers only: a tile of four a row is narrow
                        "tweaks" => format!("RAM {} CPU {}", ddr_name(self.tweaks_now.ddr).replace(" MHz", ""), cpu_name(self.tweaks_now.cpu_max).replace(" MHz", "")),
                        "about" => self.about.short.clone(),
                        _ => sub.to_string(),
                    };
                    let help = self.help("settings", id);
                    let help = help.as_str();
                    (i as i32 * 10, Item::new(id, label, Control::Open(None)).icon(icon).sub(&sub).help(help))
                })
                .collect();
        }
        let Some(page) = s.strip_prefix("system/") else { return vec![] };
        if page == "update" {
            // the install writes the other slot: its build changes too
            self.state = update::state();
            self.previous = update::previous();
        }
        let icon = match page {
            "datetime" => "recent",
            "update" => "system",
            p => GROUPS.iter().find(|g| g.0 == p).map_or("settings", |g| g.2),
        };
        self.page_items(page)
            .into_iter()
            .enumerate()
            .map(|(i, mut it)| {
                it.icon = Some(Icon::named(icon));
                it.help = Some(self.help(page, &it.id).to_string());
                (i as i32, it)
            })
            .collect()
    }

    fn info(&mut self, s: &str, id: &str) -> Option<Info> {
        if s == slot::SETTINGS {
            let (_, label, icon, _) = GROUPS.iter().find(|g| g.0 == id)?;
            let n = self.page_items(id).len();
            let line = if id == "about" { format!("{n} details") } else { format!("{n} settings") };
            return Some(Info {
                kicker: "SETTINGS".into(),
                title: label.to_string(),
                line,
                body: self.help("settings", id).into(),
                art: Art::Icon(Icon::named(icon)),
                ..Info::default()
            });
        }
        let page = s.strip_prefix("system/")?;
        let it = self.items(s).into_iter().map(|(_, i)| i).find(|i| i.id == id)?;
        Some(Info {
            kicker: it.label.to_uppercase(),
            body: self.help(page, id).into(),
            art: it.icon.map_or(Art::None, Art::Icon),
            ..Info::default()
        })
    }

    fn live(&self, s: &str) -> bool {
        s == "system/about" || (s == "system/update" && matches!(self.state, update::State::Busy(_)))
    }

    fn event(&mut self, s: &str, id: &str, ev: &Event) -> Reply {
        // an armed action waits for the very next press, of itself
        let armed = std::mem::take(&mut self.armed).as_deref() == Some(id);
        if s == slot::SETTINGS {
            let Some((_, label, _, _)) = GROUPS.iter().find(|g| g.0 == id) else { return Reply::None };
            if id == "about" {
                self.about.refresh();
            }
            return Self::open(id, label);
        }
        let Some(page) = s.strip_prefix("system/") else { return Reply::None };
        match (page, id, ev) {
            (_, _, Event::Changed(c)) => self.changed(page, id, c),
            ("system", "datetime", Event::Activate) => {
                self.date = DateEdit::new(clock::now_local());
                Self::open("datetime", "Date and time")
            }
            ("system", "update", Event::Activate) => {
                self.installed = update::installed();
                self.previous = update::previous();
                self.found = update::found();
                Self::open("update", "Update")
            }
            ("update", "install", Event::Activate) => self.install(armed),
            ("update", "restart", Event::Activate) => self.restart(armed),
            ("datetime", "set", Event::Activate) => match self.date.apply() {
                Ok(()) => Reply::Toast("Date and time set".into()),
                Err(e) => {
                    ui::log::log(STAGE, &format!("cannot set the clock: {e}"));
                    Reply::Error("Clock not set".into())
                }
            },
            ("tweaks", "apply" | "apply_test", Event::Activate) if self.tweaks == self.tweaks_now => {
                Reply::Toast("Nothing changed".into())
            }
            ("tweaks", "apply" | "apply_test" | "test", Event::Activate) if self.in_game => {
                Reply::Error("Quit the game first".into())
            }
            ("tweaks", "apply" | "apply_test" | "test", Event::Activate) if !armed => {
                self.armed = Some(id.to_string());
                Reply::Refresh
            }
            ("tweaks", "apply" | "apply_test" | "test", Event::Activate) => self.restart_with_tweaks(id),
            ("emulation", "retroarch", Event::Activate) => Reply::Request(Request::Action("retroarch-settings".into())),
            // RetroArch saves its settings when it quits: they would come back
            ("emulation", "reset", Event::Activate) if self.in_game => Reply::Error("Quit the game first".into()),
            ("emulation", "reset", Event::Activate) if !armed => {
                self.armed = Some(id.to_string());
                Reply::Refresh
            }
            ("emulation", "reset", Event::Activate) => match reset_retroarch() {
                Ok(()) => {
                    ui::log::log(STAGE, "RetroArch settings reset");
                    Reply::Toast("RetroArch settings reset".into())
                }
                Err(e) => {
                    ui::log::log(STAGE, &format!("cannot reset RetroArch settings: {e}"));
                    Reply::Error(format!("Reset failed: {e}"))
                }
            },
            _ => Reply::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_fields_wrap_and_fix_the_day() {
        let mut d = DateEdit::new([2026, 1, 31, 23, 59]);
        d.set(1, 1); // February
        assert_eq!(d.v, [2026, 2, 28, 23, 59]);
        let (opts, i) = d.field(2);
        assert_eq!((opts.len(), i), (28, 27));
        d.set(0, (2028 - clock::YEAR_MIN) as usize);
        assert_eq!(d.field(2).0.len(), 29);
        assert_eq!(DateEdit::new([1970, 1, 1, 0, 0]).v[0], clock::YEAR_MIN);
    }

    #[test]
    fn texts() {
        assert_eq!(date_text([2026, 11, 25, 21, 7]), "25 Nov 2026  21:07");
        assert_eq!(minutes(0), "Never");
        assert_eq!(minutes(5), "5 min");
        assert_eq!(weekday(2026, 11, 25), "Wed");
        assert_eq!(weekday(2000, 1, 1), "Sat");
        assert_eq!(weekday(2028, 2, 29), "Tue");
        assert_eq!(nearest(&settings::SCREEN_OFF_MINUTES, 3), 3);
    }
}
