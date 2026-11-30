// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings (docs/mockups 06-10): Display, Sound, System, Tweaks,
//! Emulation, About, and the date and time page under System. Tweaks
//! (memory top speed, undervolt) live in config.txt and take effect after a
//! restart and a test (tweaks.rs); the memory ranges of Balanced and
//! Powersave on the same page are settings, in effect at once.
//!
//! [`run`] drives the pages until the user leaves Settings or picks an entry
//! the daemon has to carry out (RetroArch settings). Drawing is kept apart
//! in [`draw`], a pure function of the settings and a [`State`], so pages
//! can be previewed without a device (examples/settings_preview.rs).

use std::sync::atomic::{AtomicBool, Ordering};

use ui::draw::Canvas;
use ui::input::{self, Event, Input};
use ui::pixelfont::Typeface;
use ui::settings::{self, FontStyle, PerfOverlay, PowerKey, Profile, Settings, Store};
use ui::status::{self, Battery};
use ui::style::Style;
use ui::theme::*;
use ui::widgets::{self as w, Value};

use crate::clock;
use crate::tweaks::{self, Tweaks};

/// Set by the daemon's signal handler: leave at the next input timeout
pub static STOP: AtomicBool = AtomicBool::new(false);

const STAGE: &str = "sysmenu";
/// volume / brightness step, percent
const STEP: i32 = 5;
/// input timeout: the header clock is redrawn and STOP checked this often
const TICK_MS: i32 = 1000;
const RA_DEFAULTS: &str = "/usr/share/r36s/retroarch.cfg";
const RA_USER_DIR: &str = "/root/.config/retroarch";
const PROFILES: [Profile; 3] = [Profile::Powersave, Profile::Balanced, Profile::Performance];

pub struct Ctx<'a> {
    /// 640x480 drawing surface
    pub canvas: &'a mut Canvas,
    /// show a frame on screen
    pub present: &'a mut dyn FnMut(&Canvas),
    pub inp: &'a mut Input,
    /// replaced (Style::load) when the font setting changes
    pub style: &'a mut Style,
    pub store: &'a mut Store,
    /// already scaled to 640x480
    pub wallpaper: Option<&'a Canvas>,
    pub in_game: bool,
}

pub enum Exit {
    Back,
    RetroArchSettings,
    /// new tweaks written: restart to try them
    Restart,
    /// input gone (Event::Gone) or a stop requested
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Main,
    Display,
    Sound,
    System,
    DateTime,
    Tweaks,
    Emulation,
    About,
}

/// The sections of the top page, in order
const SECTIONS: [Page; 6] = [Page::Display, Page::Sound, Page::System, Page::Tweaks, Page::Emulation, Page::About];
/// Row of "Apply and test" on the Tweaks page
const APPLY_ROW: usize = 5;
/// Row of "Date and time" on the System page
const DATE_ROW: usize = 4;
/// "Performance overlay" choices, in order
const PERF: [PerfOverlay; 3] = [PerfOverlay::Off, PerfOverlay::Compact, PerfOverlay::Full];

/// The date page: [year, month, day, hour, minute] and the chosen field
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateEdit {
    pub v: [i32; 5],
    pub field: usize,
}

impl DateEdit {
    pub fn new(v: [i32; 5]) -> DateEdit {
        let mut d = DateEdit { v, field: 0 };
        d.v[0] = d.v[0].clamp(clock::YEAR_MIN, clock::YEAR_MAX);
        d.fix_day();
        d
    }

    /// The chosen field up (`d` = 1) or down, wrapping around
    pub fn change(&mut self, d: i32) {
        let (lo, hi) = match self.field {
            0 => (clock::YEAR_MIN, clock::YEAR_MAX),
            1 => (1, 12),
            2 => (1, clock::days_in_month(self.v[0], self.v[1] as u32) as i32),
            3 => (0, 23),
            _ => (0, 59),
        };
        let f = &mut self.v[self.field];
        *f = if *f + d > hi { lo } else if *f + d < lo { hi } else { *f + d };
        self.fix_day();
    }

    /// 31 January -> February: the last day of February
    fn fix_day(&mut self) {
        let max = clock::days_in_month(self.v[0], self.v[1] as u32) as i32;
        self.v[2] = self.v[2].clamp(1, max.max(1));
    }

    pub fn apply(&self) -> std::io::Result<()> {
        let [y, mo, d, h, mi] = self.v;
        clock::set_local(y, mo as u32, d as u32, h as u32, mi as u32)
    }
}

/// What the pages show apart from the settings
pub struct State {
    pub page: Page,
    /// selected row of the page
    pub sel: usize,
    /// a message for the footer, with its colour
    pub msg: Option<(String, u32)>,
    /// "Reset RetroArch settings" or "Apply and test" was pressed once
    pub armed: bool,
    pub date: DateEdit,
    pub in_game: bool,
    /// the tweaks in config.txt, and as edited on the page
    pub tweaks_now: Tweaks,
    pub tweaks: Tweaks,
    /// how the last trial of tweaks ended
    pub tweaks_result: Option<String>,
}

impl State {
    pub fn new(in_game: bool) -> State {
        let t = Tweaks::read();
        State {
            page: Page::Main,
            sel: 0,
            msg: None,
            armed: false,
            date: DateEdit::new(clock::now_local()),
            in_game,
            tweaks_now: t,
            tweaks: t,
            tweaks_result: tweaks::last_result(),
        }
    }

    fn rows(&self) -> usize {
        match self.page {
            Page::Main => SECTIONS.len(),
            Page::Display => 4,
            Page::Sound => 1,
            Page::System => 5,
            Page::Tweaks => 6,
            Page::Emulation => 2,
            Page::DateTime | Page::About => 0,
        }
    }

    fn open(&mut self, page: Page, sel: usize) {
        self.page = page;
        self.sel = sel;
        self.armed = false;
    }

    /// Back to the parent page, on the entry that opened this one
    fn back(&mut self) {
        match self.page {
            Page::DateTime => self.open(Page::System, DATE_ROW),
            p => {
                let i = SECTIONS.iter().position(|&s| s == p).unwrap_or(0);
                self.open(Page::Main, i);
            }
        }
    }
}

/// The read-only facts of the About page
pub struct About {
    pub version: String,
    /// for the top page: "aArkOS 8cb823d"
    pub short: String,
    pub kernel: String,
    pub card: String,
    pub battery: String,
    pub memory: String,
    pub temperature: String,
}

impl About {
    /// Version only (the top page); the rest is read by [`About::refresh`]
    pub fn read() -> About {
        let release = std::fs::read_to_string("/etc/aarkos-release")
            .ok()
            .and_then(|t| t.lines().map(str::trim).find(|l| !l.is_empty()).map(String::from));
        let build = std::fs::read_to_string("/boot/build.txt").ok().and_then(|t| {
            t.lines().find_map(|l| l.strip_prefix("id=")).map(|s| s.trim().to_string())
        });
        let (version, short) = match (release, build) {
            (Some(r), _) => (r.clone(), r),
            (None, Some(id)) => {
                (format!("aArkOS {id}"), format!("aArkOS {}", &id[..id.len().min(7)]))
            }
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

    /// Read the changing values again (each second on the About page)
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

/// What changes every second: the header and the date row
pub struct Live {
    pub battery: Option<Battery>,
    /// local time, [year, month, day, hour, minute]
    pub now: [i32; 5],
}

impl Live {
    pub fn read() -> Live {
        Live { battery: status::battery(), now: clock::now_local() }
    }
}

/// "25 Nov 2026  21:47"
pub fn date_text(v: [i32; 5]) -> String {
    let m = clock::MONTHS[(v[1].clamp(1, 12) - 1) as usize];
    format!("{} {m} {}  {:02}:{:02}", v[2], v[0], v[3], v[4])
}

fn choice(t: &str) -> String {
    format!("<  {t}  >")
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

/// Words of `text` in lines no wider than `max` pixels
pub fn wrap(f: &mut dyn Typeface, text: &str, max: i32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut cur = String::new();
    for word in text.split_whitespace() {
        let next = if cur.is_empty() { word.to_string() } else { format!("{cur} {word}") };
        if f.width(&next) <= max || cur.is_empty() {
            cur = next;
        } else {
            lines.push(std::mem::replace(&mut cur, word.to_string()));
        }
    }
    if !cur.is_empty() {
        lines.push(cur);
    }
    lines
}

/// The help under the list, for the selected row
fn help(v: &Settings, st: &State) -> Vec<String> {
    if st.page == Page::Tweaks {
        return tweaks_help(st);
    }
    help_static(v, st).into_iter().map(String::from).collect()
}

fn tweaks_help(st: &State) -> Vec<String> {
    let mut h: Vec<String> = match st.sel {
        0 => vec!["Top memory speed, always used by Performance. 924 and 1032 MHz are overclocks.".into()],
        1 => vec!["Balanced: the memory moves between this and the top speed with the load. Set at once.".into()],
        2 => vec!["Powersave: the memory stays at 328 MHz, or goes up to 528 when busy. Set at once.".into()],
        3 => vec!["Lower CPU voltage at every speed: less heat and power, same speed.".into()],
        4 => vec!["Lower voltage for the GPU, the memory and the bus (one rail).".into()],
        _ => vec![format!("Now: {}.", st.tweaks_now.describe())],
    };
    if st.tweaks != st.tweaks_now {
        h.push(format!("Restarts and tests: {}. Kept only if the test passes.", st.tweaks.describe()));
    } else if let Some(r) = &st.tweaks_result {
        h.push(format!("Last test: {r}"));
    }
    h
}

fn help_static(v: &Settings, st: &State) -> Vec<&'static str> {
    const PS: &str = "Powersave: lower speed, longest battery.";
    const BAL: &str = "Balanced: the speed follows the game.";
    const PERF: &str = "Performance: full speed, shorter battery.";
    match (st.page, st.sel) {
        (Page::System, 0) => match v.profile {
            Profile::Powersave => vec![PS, BAL],
            Profile::Balanced => vec![BAL, PERF],
            Profile::Performance => vec![PERF, BAL],
        },
        (Page::System, 1) => {
            vec!["Sleeps when no button has been pressed for this long, also while the screen is off."]
        }
        (Page::System, 2) => {
            vec!["What a short press of POWER does. Hold it for 1 s to open the power menu."]
        }
        (Page::System, 3) => {
            vec!["Over a game: CPU, GPU and memory speed, temperature, power. Compact is one line."]
        }
        (Page::Emulation, 0) if st.in_game => {
            vec!["Opens RetroArch's own menu for this game. Leave it with Resume."]
        }
        (Page::Emulation, 0) => vec!["Opens RetroArch's own menu. Leave it with Quit RetroArch."],
        (Page::Emulation, 1) => {
            vec!["Puts back the RetroArch settings aArkOS came with. Games, saves and save states are kept."]
        }
        _ => vec![],
    }
}

/// Owned form of a row's right side ([`Value`] borrows)
enum RowVal {
    Text(String),
    TextArrow(String),
    Level(i32),
    None,
}

fn page_rows(v: &Settings, st: &State, live: &Live, about: &About) -> Vec<(&'static str, RowVal)> {
    match st.page {
        Page::Main => vec![
            ("Display", RowVal::TextArrow(format!("Brightness {}%", v.brightness))),
            ("Sound", RowVal::TextArrow(format!("Volume {}%", v.volume))),
            ("System", RowVal::TextArrow(profile_name(v.profile).into())),
            ("Tweaks", RowVal::TextArrow(ddr_name(st.tweaks_now.ddr))),
            ("Emulation", RowVal::TextArrow("RetroArch".into())),
            ("About", RowVal::TextArrow(about.short.clone())),
        ],
        Page::Display => vec![
            ("Brightness", RowVal::Level(v.brightness)),
            ("Screen off after", RowVal::Text(choice(&minutes(v.screen_off)))),
            ("Dim before screen off", RowVal::Text(choice(if v.dim { "On" } else { "Off" }))),
            (
                "Font",
                RowVal::Text(choice(match v.font {
                    FontStyle::Pixel => "Pixel",
                    FontStyle::Smooth => "Smooth",
                })),
            ),
        ],
        Page::Sound => vec![("Volume", RowVal::Level(v.volume))],
        Page::System => vec![
            ("Performance", RowVal::Text(choice(profile_name(v.profile)))),
            ("Sleep after", RowVal::Text(choice(&minutes(v.sleep_after)))),
            (
                "Power key",
                RowVal::Text(choice(match v.power_key {
                    PowerKey::Sleep => "Sleep",
                    PowerKey::Menu => "Power menu",
                })),
            ),
            (
                "Performance overlay",
                RowVal::Text(choice(match v.perf_overlay {
                    PerfOverlay::Off => "Off",
                    PerfOverlay::Compact => "Compact",
                    PerfOverlay::Full => "Full",
                })),
            ),
            ("Date and time", RowVal::TextArrow(date_text(live.now))),
        ],
        Page::Tweaks => vec![
            ("RAM top speed", RowVal::Text(choice(&ddr_name(st.tweaks.ddr)))),
            ("RAM in Balanced", RowVal::Text(choice(&format!("From {} MHz", v.ram_balanced)))),
            (
                "RAM in Powersave",
                RowVal::Text(choice(&match v.ram_powersave {
                    328 => "328 MHz".to_string(),
                    m => format!("Up to {m} MHz"),
                })),
            ),
            ("CPU undervolt", RowVal::Text(choice(&uv_name(st.tweaks.cpu_uv)))),
            ("Logic undervolt", RowVal::Text(choice(&uv_name(st.tweaks.logic_uv)))),
            ("Apply and test", RowVal::None),
        ],
        Page::Emulation => vec![
            ("RetroArch settings", RowVal::TextArrow("video, audio, input".into())),
            ("Reset RetroArch settings", RowVal::None),
        ],
        Page::DateTime | Page::About => vec![],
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

fn uv_name(mv: u32) -> String {
    if mv == 0 {
        "Off".into()
    } else {
        format!("-{mv} mV")
    }
}

fn title(p: Page) -> &'static str {
    match p {
        Page::Main => "Settings",
        Page::Display => "Display",
        Page::Sound => "Sound",
        Page::System => "System",
        Page::DateTime => "Date and time",
        Page::Tweaks => "Tweaks",
        Page::Emulation => "Emulation",
        Page::About => "About",
    }
}

fn hints(st: &State) -> &'static [(&'static str, &'static str)] {
    match (st.page, st.sel) {
        (Page::Main, _) | (Page::Emulation, 0) | (Page::System, DATE_ROW) => &[("A", "open"), ("B", "back")],
        (Page::Emulation, _) => &[("A", "reset"), ("B", "back")],
        (Page::Tweaks, APPLY_ROW) => &[("A", "apply"), ("B", "back")],
        (Page::DateTime, _) => &[("<>", "field"), ("^v", "change"), ("A", "set"), ("B", "cancel")],
        (Page::About, _) => &[("B", "back")],
        _ => &[("<>", "change"), ("B", "back")],
    }
}

/// Draw the page of `st` (a pure function of its arguments: previews use it)
#[allow(clippy::too_many_arguments)]
pub fn draw(
    c: &mut Canvas,
    s: &mut Style,
    v: &Settings,
    st: &State,
    live: &Live,
    about: &About,
    wallpaper: Option<&Canvas>,
) {
    w::background(c, wallpaper);
    let clock = format!("{:02}:{:02}", live.now[3], live.now[4]);
    let bat = live.battery.as_ref().map(|b| Battery { percent: b.percent, charging: b.charging });
    w::header_with(c, s, title(st.page), bat, &clock);
    let cw = c.w;
    let mut y = w::TOP;
    match st.page {
        Page::About => {
            let rows = [
                ("Version", &about.version),
                ("Kernel", &about.kernel),
                ("Games card", &about.card),
                ("Battery", &about.battery),
                ("Memory", &about.memory),
                ("Temperature", &about.temperature),
            ];
            let mut y = 70;
            for (l, r) in rows {
                let x = w::text(c, &mut *s.item, 28, y, LAVENDER, l);
                let r = w::fit(&mut *s.item, r, cw - 28 - x - 16);
                w::text_r(c, &mut *s.item, cw - 28, y, SNOW, &r);
                y += w::ROW_STEP;
            }
        }
        Page::DateTime => draw_date(c, s, &st.date),
        _ => {
            for (i, (label, val)) in page_rows(v, st, live, about).into_iter().enumerate() {
                let sel = i == st.sel;
                let value = match &val {
                    RowVal::Text(t) => Value::Text(t),
                    RowVal::TextArrow(t) => Value::TextArrow(t),
                    RowVal::Level(p) => Value::Level(*p),
                    RowVal::None => Value::None,
                };
                let confirm = match st.page {
                    Page::Emulation if i == 1 => Some("Press A again to reset"),
                    Page::Tweaks if i == APPLY_ROW => Some("Press A again to restart and test"),
                    _ => None,
                };
                if let (Some(text), true, true) = (confirm, st.armed, sel) {
                    // the second press acts: a gold pill says so
                    c.rrect(12, y, cw - 24, w::ROW, w::ROW / 2, GOLD);
                    let ty = y + (w::ROW - s.lh_item) / 2;
                    c.draw_text(&mut *s.item, 28, ty, NIGHT, text);
                } else {
                    w::row(c, s, 12, y, cw - 24, w::ROW, label, value, sel);
                }
                y += w::ROW_STEP;
            }
            // help under the list (System: y + 16 as in mockup 08)
            let mut hy = y + 16;
            for para in help(v, st) {
                for line in wrap(&mut *s.small, &para, cw - 2 * 28) {
                    w::text(c, &mut *s.small, 28, hy, LAVENDER, &line);
                    hy += 22;
                }
            }
        }
    }
    let (msg, col) = match &st.msg {
        Some((m, col)) => (m.as_str(), *col),
        None => ("", LAVENDER),
    };
    w::footer(c, s, msg, col, hints(st));
}

/// The date page: five fields in a panel, the chosen one a pink pill with
/// arrows above and below
fn draw_date(c: &mut Canvas, s: &mut Style, d: &DateEdit) {
    let labels = ["Year", "Month", "Day", "Hour", "Minute"];
    let values = [
        format!("{}", d.v[0]),
        clock::MONTHS[(d.v[1].clamp(1, 12) - 1) as usize].to_string(),
        format!("{:02}", d.v[2]),
        format!("{:02}", d.v[3]),
        format!("{:02}", d.v[4]),
    ];
    let cw = c.w;
    let (px, pw) = (40, cw - 80);
    let (py, ph) = (110, 190);
    w::panel(c, px, py, pw, ph, 18);
    // column widths from the widest of label and value, plus padding
    let widths: Vec<i32> = (0..5)
        .map(|i| s.small.width(labels[i]).max(s.item.width(&values[i]).max(s.item.width("Mmm"))) + 20)
        .collect();
    let gap = (pw - 24 - widths.iter().sum::<i32>()) / 4;
    let mut x = px + 12;
    let ly = py + 30;
    let vy = py + 92;
    let pill = 40;
    for i in 0..5 {
        let cx = x + widths[i] / 2;
        w::text_c(c, &mut *s.small, cx, ly, LAVENDER, labels[i]);
        let ty = vy + (pill - s.lh_item) / 2;
        if i == d.field {
            c.rrect(x, vy, widths[i], pill, pill / 2, PINK);
            let tw = s.item.width(&values[i]);
            c.draw_text(&mut *s.item, cx - tw / 2, ty, NIGHT, &values[i]);
            arrow(c, cx, vy - 14, true);
            arrow(c, cx, vy + pill + 14, false);
        } else {
            w::text_c(c, &mut *s.item, cx, ty, SNOW, &values[i]);
        }
        x += widths[i] + gap;
    }
    let dow = weekday(d.v[0], d.v[1], d.v[2]);
    let sum = format!("{dow} {}", date_text(d.v));
    w::text_c(c, &mut *s.small, cw / 2, py + ph + 20, LAVENDER, &sum);
}

/// A small triangle pointing up or down, its tip `tip` px from `y`
fn arrow(c: &mut Canvas, cx: i32, y: i32, up: bool) {
    for i in 0..6 {
        let ry = if up { y - 3 + i } else { y + 3 - i };
        c.fill(cx - i, ry, 2 * i + 1, 1, LAVENDER);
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

/// What a key did
enum Step {
    Stay,
    Exit(Exit),
}

/// Handle one press on the current page
fn press(ctx: &mut Ctx, st: &mut State, code: u16) -> Step {
    use input::*;
    let n = st.rows();
    // one press clears the last message; the armed reset needs the next one
    st.msg = None;
    let armed = std::mem::take(&mut st.armed);
    match code {
        KEY_VOLUMEUP | KEY_VOLUMEDOWN => {
            ctx.store.step_volume(if code == KEY_VOLUMEUP { STEP } else { -STEP });
            return Step::Stay;
        }
        BTN_UP | BTN_DOWN if n > 0 => {
            st.sel = if code == BTN_UP { (st.sel + n - 1) % n } else { (st.sel + 1) % n };
            return Step::Stay;
        }
        BTN_B => {
            if st.page == Page::Main {
                return Step::Exit(Exit::Back);
            }
            st.back();
            return Step::Stay;
        }
        _ => {}
    }
    let d = match code {
        BTN_LEFT => -1,
        BTN_RIGHT | BTN_A => 1,
        _ => 0,
    };
    match st.page {
        Page::Main if code == BTN_A => st.open(SECTIONS[st.sel], 0),
        Page::Display if d != 0 => match st.sel {
            0 if code != BTN_A => {
                ctx.store.step_brightness(d * STEP);
            }
            1 => ctx.store.update(|s| s.screen_off = settings::cycle(&settings::SCREEN_OFF_MINUTES, s.screen_off, d)),
            2 => ctx.store.update(|s| s.dim = !s.dim),
            3 => set_font(ctx, st),
            _ => {}
        },
        Page::Sound if d != 0 && code != BTN_A => {
            ctx.store.step_volume(d * STEP);
        }
        Page::System if st.sel == DATE_ROW && code == BTN_A => {
            st.date = DateEdit::new(clock::now_local());
            st.open(Page::DateTime, 0);
        }
        Page::System if d != 0 => match st.sel {
            0 => ctx.store.update(|s| {
                let i = PROFILES.iter().position(|&p| p == s.profile).unwrap_or(1) as i32;
                s.profile = PROFILES[(i + d).clamp(0, 2) as usize];
            }),
            1 => ctx.store.update(|s| s.sleep_after = settings::cycle(&settings::SLEEP_MINUTES, s.sleep_after, d)),
            2 => ctx.store.update(|s| {
                s.power_key = match s.power_key {
                    PowerKey::Sleep => PowerKey::Menu,
                    PowerKey::Menu => PowerKey::Sleep,
                }
            }),
            3 => ctx.store.update(|s| {
                let i = PERF.iter().position(|&p| p == s.perf_overlay).unwrap_or(0) as i32;
                s.perf_overlay = PERF[(i + d).clamp(0, 2) as usize];
            }),
            _ => {}
        },
        Page::Tweaks if st.sel == APPLY_ROW && code == BTN_A => {
            if st.tweaks == st.tweaks_now {
                st.msg = Some(("Nothing changed".into(), LAVENDER));
            } else if st.in_game {
                st.msg = Some(("Quit the game first".into(), SUNSET));
            } else if !armed {
                st.armed = true;
            } else {
                match st.tweaks.write() {
                    Ok(()) => {
                        ui::log::log(STAGE, &format!("tweaks: {} written, restart to test them", st.tweaks.describe()));
                        return Step::Exit(Exit::Restart);
                    }
                    Err(e) => {
                        ui::log::log(STAGE, &format!("tweaks: cannot write {}: {e}", tweaks::CONFIG));
                        st.msg = Some(("config.txt not written".into(), SUNSET));
                    }
                }
            }
        }
        Page::Tweaks if d != 0 && code != BTN_A => match st.sel {
            0 => st.tweaks.ddr = settings::cycle(&tweaks::DDR, st.tweaks.ddr, d),
            // the performance profile's memory ranges: settings, in effect at once
            1 => ctx.store.update(|s| s.ram_balanced = settings::cycle(&settings::RAM_BALANCED, s.ram_balanced, d)),
            2 => ctx.store.update(|s| s.ram_powersave = settings::cycle(&settings::RAM_POWERSAVE, s.ram_powersave, d)),
            3 => st.tweaks.cpu_uv = settings::cycle(&tweaks::CPU_UV, st.tweaks.cpu_uv, d),
            4 => st.tweaks.logic_uv = settings::cycle(&tweaks::LOGIC_UV, st.tweaks.logic_uv, d),
            _ => {}
        },
        Page::DateTime => match code {
            BTN_LEFT => st.date.field = (st.date.field + 4) % 5,
            BTN_RIGHT => st.date.field = (st.date.field + 1) % 5,
            BTN_UP => st.date.change(1),
            BTN_DOWN => st.date.change(-1),
            BTN_A => match st.date.apply() {
                Ok(()) => {
                    st.back();
                    st.msg = Some(("Date and time set".into(), LAVENDER));
                }
                Err(e) => {
                    ui::log::log(STAGE, &format!("cannot set the clock: {e}"));
                    // short: four hints share the footer; the reason is in the log
                    st.msg = Some(("Clock not set".into(), SUNSET));
                }
            },
            _ => {}
        },
        Page::Emulation if code == BTN_A => match st.sel {
            0 => return Step::Exit(Exit::RetroArchSettings),
            _ if st.in_game => {
                // RetroArch saves its settings when it quits: they would come back
                st.msg = Some(("Quit the game first".into(), SUNSET));
            }
            _ if !armed => st.armed = true,
            _ => match reset_retroarch() {
                Ok(()) => {
                    ui::log::log(STAGE, "RetroArch settings reset");
                    st.msg = Some(("RetroArch settings reset".into(), LAVENDER));
                }
                Err(e) => {
                    ui::log::log(STAGE, &format!("cannot reset RetroArch settings: {e}"));
                    st.msg = Some((format!("Reset failed: {e}"), SUNSET));
                }
            },
        },
        _ => {}
    }
    Step::Stay
}

/// Pixel <-> Smooth: the new typefaces are used from the next frame on
fn set_font(ctx: &mut Ctx, st: &mut State) {
    let new = match ctx.store.values.font {
        FontStyle::Pixel => FontStyle::Smooth,
        FontStyle::Smooth => FontStyle::Pixel,
    };
    match Style::load(new) {
        Ok(style) => {
            *ctx.style = style;
            ctx.store.update(|s| s.font = new);
        }
        Err(e) => {
            ui::log::log(STAGE, &format!("cannot load the {} font: {e}", new.name()));
            st.msg = Some(("Cannot load the font".into(), SUNSET));
        }
    }
}

/// Show Settings until the user leaves it (B on the top page), picks
/// "RetroArch settings", or the input goes away / a stop is requested
pub fn run(ctx: &mut Ctx) -> Exit {
    let mut st = State::new(ctx.in_game);
    let mut about = About::read();
    loop {
        if STOP.load(Ordering::Relaxed) {
            return Exit::Quit;
        }
        let live = Live::read();
        draw(ctx.canvas, ctx.style, &ctx.store.values, &st, &live, &about, ctx.wallpaper);
        (ctx.present)(ctx.canvas);
        match ctx.inp.next(TICK_MS) {
            Event::Gone => return Exit::Quit,
            Event::Timeout => {
                if st.page == Page::About {
                    about.refresh();
                }
            }
            // FN closes the menus in the daemon's loop, not here
            Event::FnUp => {}
            Event::Press(code) => {
                let was = st.page;
                if let Step::Exit(e) = press(ctx, &mut st, code) {
                    return e;
                }
                if st.page == Page::About && was != Page::About {
                    about.refresh();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn date_edit_wraps_and_fixes_the_day() {
        let mut d = DateEdit::new([2026, 1, 31, 23, 59]);
        d.field = 1;
        d.change(1);
        assert_eq!(d.v, [2026, 2, 28, 23, 59]);
        d.field = 0;
        d.change(2);
        assert_eq!(d.v[0], 2028);
        d.field = 4;
        d.change(1);
        assert_eq!(d.v[4], 0);
        d.field = 3;
        d.change(1);
        assert_eq!(d.v[3], 0);
        d.field = 2;
        d.change(-1);
        assert_eq!(d.v[2], 27);
        d.v[2] = 29; // 2028 is a leap year
        d.change(1);
        assert_eq!(d.v[2], 1);
        d.field = 1;
        d.change(-1);
        assert_eq!(d.v[1], 1);
        d.change(-1);
        assert_eq!(d.v[1], 12);
        d.field = 0;
        d.v[0] = clock::YEAR_MAX;
        d.change(1);
        assert_eq!(d.v[0], clock::YEAR_MIN);
        // February 29 to a common year
        let mut d = DateEdit::new([2028, 2, 29, 0, 0]);
        d.change(1);
        assert_eq!(d.v, [2029, 2, 28, 0, 0]);
    }

    #[test]
    fn date_edit_clamps_an_odd_clock() {
        let d = DateEdit::new([1970, 1, 1, 0, 0]);
        assert_eq!(d.v[0], clock::YEAR_MIN);
    }

    #[test]
    fn texts() {
        assert_eq!(date_text([2026, 11, 25, 21, 7]), "25 Nov 2026  21:07");
        assert_eq!(minutes(0), "Never");
        assert_eq!(minutes(5), "5 min");
        assert_eq!(weekday(2026, 11, 25), "Wed");
        assert_eq!(weekday(2000, 1, 1), "Sat");
        assert_eq!(weekday(2028, 2, 29), "Tue");
    }

    #[test]
    fn wrapping() {
        let mut f = ui::pixelfont::PixelFont::new(2);
        // 12 px per character
        let lines = wrap(&mut f, "aaa bbb ccc", 7 * 12);
        assert_eq!(lines, ["aaa bbb", "ccc"]);
        assert_eq!(wrap(&mut f, "", 100), Vec::<String>::new());
        // a word wider than the line stays whole
        assert_eq!(wrap(&mut f, "abcdefghij x", 5 * 12), ["abcdefghij", "x"]);
    }

    #[test]
    fn back_returns_to_the_opening_row() {
        let mut st = State::new(false);
        st.open(Page::Emulation, 1);
        st.back();
        assert_eq!((st.page, st.sel), (Page::Main, 4));
        st.open(Page::Tweaks, 2);
        st.back();
        assert_eq!((st.page, st.sel), (Page::Main, 3));
        st.open(Page::DateTime, 0);
        st.back();
        assert_eq!((st.page, st.sel), (Page::System, DATE_ROW));
    }
}
