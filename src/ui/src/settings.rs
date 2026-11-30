// SPDX-License-Identifier: GPL-3.0-or-later
//! The system settings (contract C5 in docs/plan-phase2.md).
//!
//! They are saved in /var/lib/r36s/settings, as "key=value" lines. That is
//! the same file r36s-settings uses: it restores them at boot and serves
//! scripts. The system menu daemon is the one program that changes them
//! while the system runs. It loads them once, keeps them in memory (opening
//! a menu reads nothing), and has an [`Applier`] put each change into effect
//! on a background thread: brightness and profile through sysfs, volume
//! through amixer. A slider never waits for that.
//!
//! The profile sets the CPU and GPU governors and the memory's range: the
//! DDR (px30-ddr's devfreq device "dmc") scales from 328 MHz up to config.txt
//! ddr=, and the profile narrows that through its min_freq and max_freq
//! (see [`ram_range`]).
//!
//! AARKOS_SETTINGS points to another file (tests, previews on a PC).

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::SystemTime;

pub const FILE: &str = "/var/lib/r36s/settings";

/// "Screen off after" choices, minutes (0 = never)
pub const SCREEN_OFF_MINUTES: [u32; 5] = [0, 1, 2, 5, 10];
/// "Sleep after" choices, minutes (0 = never)
pub const SLEEP_MINUTES: [u32; 5] = [0, 5, 10, 15, 30];
pub const BRIGHTNESS_MIN: i32 = 5;
/// The memory under Powersave, MHz: fixed at 328, or up to 528
pub const RAM_POWERSAVE: [u32; 2] = [328, 528];
/// The lowest memory speed under Balanced, MHz (up to config.txt ddr=)
pub const RAM_BALANCED: [u32; 2] = [328, 528];
/// px30-ddr's devfreq device
const DMC: &str = "/sys/class/devfreq/dmc";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    Powersave,
    Balanced,
    Performance,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontStyle {
    /// RetroArch's RGUI bitmap font ([`crate::pixelfont`])
    Pixel,
    /// DejaVu Sans ([`crate::font`])
    Smooth,
}

/// What a short press of the power key does (held 1 s: always the power menu)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PowerKey {
    Sleep,
    Menu,
}

/// The performance overlay over a game (r36s-sysmenu, perf.rs)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PerfOverlay {
    Off,
    /// one line: CPU, GPU, temperature, power
    Compact,
    /// a box: also the memory speed, RAM and the battery
    Full,
}

/// Every setting. Field = file key; the enums are saved as the lower-case
/// names of their variants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Settings {
    /// percent, 0-100
    pub volume: i32,
    /// percent, BRIGHTNESS_MIN-100 (on a gamma 2 curve)
    pub brightness: i32,
    pub profile: Profile,
    /// minutes without a button press before the backlight goes off, 0 = never
    pub screen_off: u32,
    /// halve the brightness 15 s before the screen goes off
    pub dim: bool,
    pub font: FontStyle,
    /// minutes without a button press before suspending, 0 = never
    pub sleep_after: u32,
    pub power_key: PowerKey,
    pub perf_overlay: PerfOverlay,
    /// the highest memory speed under Powersave, MHz (RAM_POWERSAVE)
    pub ram_powersave: u32,
    /// the lowest memory speed under Balanced, MHz (RAM_BALANCED)
    pub ram_balanced: u32,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            volume: 60,
            brightness: 80,
            profile: Profile::Balanced,
            screen_off: 5,
            dim: true,
            font: FontStyle::Pixel,
            sleep_after: 10,
            power_key: PowerKey::Sleep,
            perf_overlay: PerfOverlay::Off,
            ram_powersave: 528,
            ram_balanced: 328,
        }
    }
}

macro_rules! names {
    ($t:ty { $($v:ident = $s:literal),* }) => {
        impl $t {
            pub fn name(self) -> &'static str {
                match self { $(Self::$v => $s),* }
            }
            pub fn from_name(s: &str) -> Option<Self> {
                match s { $($s => Some(Self::$v),)* _ => None }
            }
        }
    };
}
names!(Profile { Powersave = "powersave", Balanced = "balanced", Performance = "performance" });
names!(FontStyle { Pixel = "pixel", Smooth = "smooth" });
names!(PowerKey { Sleep = "sleep", Menu = "menu" });
names!(PerfOverlay { Off = "off", Compact = "compact", Full = "full" });

/// The settings file in use
pub fn path() -> PathBuf {
    PathBuf::from(std::env::var("AARKOS_SETTINGS").unwrap_or_else(|_| FILE.to_string()))
}

/// When the file last changed (None: no file yet)
pub fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

impl Settings {
    /// The saved settings; missing or bad values are the defaults
    pub fn load() -> Settings {
        Settings::load_from(&path())
    }

    pub fn load_from(p: &Path) -> Settings {
        Settings::parse(&std::fs::read_to_string(p).unwrap_or_default())
    }

    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            let num = || v.parse::<i64>().ok();
            match k.trim() {
                "volume" => s.volume = num().map_or(s.volume, |n| n.clamp(0, 100) as i32),
                "brightness" => {
                    s.brightness =
                        num().map_or(s.brightness, |n| n.clamp(BRIGHTNESS_MIN as i64, 100) as i32)
                }
                "profile" => s.profile = Profile::from_name(v).unwrap_or(s.profile),
                "screen_off" => s.screen_off = num().map_or(s.screen_off, |n| n.max(0) as u32),
                "dim" => s.dim = num().map_or(s.dim, |n| n != 0),
                "font" => s.font = FontStyle::from_name(v).unwrap_or(s.font),
                "sleep_after" => s.sleep_after = num().map_or(s.sleep_after, |n| n.max(0) as u32),
                "power_key" => s.power_key = PowerKey::from_name(v).unwrap_or(s.power_key),
                "perf_overlay" => s.perf_overlay = PerfOverlay::from_name(v).unwrap_or(s.perf_overlay),
                "ram_powersave" => s.ram_powersave = choice(v, &RAM_POWERSAVE).unwrap_or(s.ram_powersave),
                "ram_balanced" => s.ram_balanced = choice(v, &RAM_BALANCED).unwrap_or(s.ram_balanced),
                _ => {}
            }
        }
        s
    }

    pub fn to_text(&self) -> String {
        format!(
            "volume={}\nbrightness={}\nprofile={}\nscreen_off={}\ndim={}\nfont={}\nsleep_after={}\npower_key={}\nperf_overlay={}\nram_powersave={}\nram_balanced={}\n",
            self.volume,
            self.brightness,
            self.profile.name(),
            self.screen_off,
            self.dim as u8,
            self.font.name(),
            self.sleep_after,
            self.power_key.name(),
            self.perf_overlay.name(),
            self.ram_powersave,
            self.ram_balanced
        )
    }

    /// These settings with one `key=value` on top (a later line wins, as in
    /// the file); None for an unknown key or a value it does not take
    pub fn with(&self, key: &str, value: &str) -> Option<Settings> {
        let new = Settings::parse(&format!("{}{key}={value}\n", self.to_text()));
        // accepted: the key exists and the value read back is the one given
        let line = format!("{key}={value}");
        new.to_text().lines().any(|l| l == line).then_some(new)
    }

    /// Write the file (atomically: a new file renamed over the old one)
    pub fn save(&self) -> io::Result<()> {
        self.save_to(&path())
    }

    /// What the profile puts into effect
    pub fn power(&self) -> Power {
        Power { profile: self.profile, ram_powersave: self.ram_powersave, ram_balanced: self.ram_balanced }
    }

    pub fn save_to(&self, p: &Path) -> io::Result<()> {
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = p.with_extension("new");
        std::fs::write(&tmp, self.to_text())?;
        std::fs::rename(&tmp, p)
    }
}

/// `v` if it is one of `choices`
fn choice(v: &str, choices: &[u32]) -> Option<u32> {
    v.parse().ok().filter(|n| choices.contains(n))
}

/// Next (`d` = 1) or previous (`d` = -1) entry of `choices` after `cur`;
/// stays at the ends. A value not in the list goes to the nearest one.
pub fn cycle(choices: &[u32], cur: u32, d: i32) -> u32 {
    // first choice not below cur (len: all are below)
    let i = choices.iter().position(|&c| c >= cur).unwrap_or(choices.len()) as i32;
    let exact = choices.get(i as usize) == Some(&cur);
    let i = if exact { i + d } else if d > 0 { i } else { i - 1 };
    choices[i.clamp(0, choices.len() as i32 - 1) as usize]
}

/// The settings of the running system: in memory, saved and applied on
/// each change. Owned by the system menu daemon.
pub struct Store {
    pub values: Settings,
    applier: Applier,
    path: PathBuf,
    /// of the file as last read or written: another change means someone
    /// else (r36s-settings) wrote it
    mtime: Option<SystemTime>,
}

impl Store {
    pub fn open() -> Store {
        let path = path();
        Store {
            values: Settings::load_from(&path),
            applier: Applier::new(),
            mtime: mtime(&path),
            path,
        }
    }

    /// Read the file again if someone else changed it; true if it was read
    pub fn reload_if_changed(&mut self) -> bool {
        let m = mtime(&self.path);
        if m == self.mtime {
            return false;
        }
        self.values = Settings::load_from(&self.path);
        self.mtime = m;
        true
    }

    /// Change the settings with `f`: what changed is applied (in the
    /// background) and the file saved
    pub fn update(&mut self, f: impl FnOnce(&mut Settings)) {
        let old = self.values.clone();
        f(&mut self.values);
        let new = &self.values;
        if new == &old {
            return;
        }
        if new.volume != old.volume {
            self.applier.send(Apply::Volume(new.volume));
        }
        if new.brightness != old.brightness {
            self.applier.send(Apply::Brightness(new.brightness));
        }
        if new.power() != old.power() {
            self.applier.send(Apply::Profile(new.power()));
        }
        if let Err(e) = new.save_to(&self.path) {
            crate::log::log("settings", &format!("cannot save {}: {e}", self.path.display()));
        }
        self.mtime = mtime(&self.path);
    }

    /// Volume up or down by `d` percent; the new value
    pub fn step_volume(&mut self, d: i32) -> i32 {
        self.update(|s| s.volume = (s.volume + d).clamp(0, 100));
        self.values.volume
    }

    /// Brightness up or down by `d` percent; the new value
    pub fn step_brightness(&mut self, d: i32) -> i32 {
        self.update(|s| s.brightness = (s.brightness + d).clamp(BRIGHTNESS_MIN, 100));
        self.values.brightness
    }

    /// Apply something that is not a saved setting (dimming, screen off)
    pub fn apply_now(&self, a: Apply) {
        self.applier.send(a);
    }
}

// --- putting values into effect ------------------------------------------------

/// The profile and the memory speeds it picks from
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Power {
    pub profile: Profile,
    pub ram_powersave: u32,
    pub ram_balanced: u32,
}

/// A change to put into effect
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Apply {
    Volume(i32),
    /// percent; used for dimming too (not saved)
    Brightness(i32),
    Profile(Power),
    /// backlight on (true) or off: screen off after N minutes
    Backlight(bool),
}

/// Applies changes on its own thread, latest value first: holding a slider
/// key queues many volume changes, and only the last one still matters.
pub struct Applier {
    tx: mpsc::Sender<Apply>,
}

impl Applier {
    pub fn new() -> Applier {
        let (tx, rx) = mpsc::channel::<Apply>();
        std::thread::spawn(move || {
            while let Ok(first) = rx.recv() {
                // everything queued meanwhile: keep the last of each kind
                let mut batch = vec![first];
                batch.extend(rx.try_iter());
                let mut last: Vec<Apply> = Vec::new();
                for a in batch.into_iter().rev() {
                    if !last.iter().any(|b| std::mem::discriminant(b) == std::mem::discriminant(&a)) {
                        last.push(a);
                    }
                }
                for a in last.into_iter().rev() {
                    apply(a);
                }
            }
        });
        Applier { tx }
    }

    pub fn send(&self, a: Apply) {
        let _ = self.tx.send(a);
    }
}

impl Default for Applier {
    fn default() -> Applier {
        Applier::new()
    }
}

/// Put one change into effect now (blocking)
pub fn apply(a: Apply) {
    let r = match a {
        Apply::Volume(v) => volume(v),
        Apply::Brightness(b) => brightness(b),
        Apply::Profile(p) => profile(p),
        Apply::Backlight(on) => backlight_power(on),
    };
    if let Err(e) = r {
        crate::log::log("settings", &format!("cannot apply {a:?}: {e}"));
    }
}

fn backlight() -> io::Result<PathBuf> {
    std::fs::read_dir("/sys/class/backlight")?
        .flatten()
        .map(|e| e.path())
        .min()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no backlight"))
}

/// ALSA "Master" on the perceptual scale (as r36s-settings)
fn volume(v: i32) -> io::Result<()> {
    let st = Command::new("amixer")
        .args(["-q", "-M", "sset", "Master", &format!("{}%", v.clamp(0, 100))])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if st.success() {
        Ok(())
    } else {
        Err(io::Error::other("amixer failed"))
    }
}

/// Backlight level for `pct` on a gamma 2 curve (as r36s-settings)
pub fn brightness_raw(pct: i32, max: i64) -> i64 {
    let p = pct.clamp(0, 100) as i64;
    ((max * p * p + 5000) / 10000).max(1)
}

fn brightness(pct: i32) -> io::Result<()> {
    let bl = backlight()?;
    let max: i64 = std::fs::read_to_string(bl.join("max_brightness"))?
        .trim()
        .parse()
        .map_err(|_| io::Error::other("bad max_brightness"))?;
    std::fs::write(bl.join("brightness"), brightness_raw(pct, max).to_string())
}

fn backlight_power(on: bool) -> io::Result<()> {
    // FB_BLANK_UNBLANK = 0, FB_BLANK_POWERDOWN = 4
    std::fs::write(backlight()?.join("bl_power"), if on { "0" } else { "4" })
}

/// CPU and GPU governors and the memory's range (as r36s-settings)
fn profile(pw: Power) -> io::Result<()> {
    let (cpu, gpu) = match pw.profile {
        Profile::Powersave => ("powersave", "powersave"),
        Profile::Balanced => ("ondemand", "simple_ondemand"),
        Profile::Performance => ("performance", "performance"),
    };
    for e in std::fs::read_dir("/sys/devices/system/cpu/cpufreq")?.flatten() {
        let f = e.path().join("scaling_governor");
        if f.exists() {
            std::fs::write(f, cpu)?;
        }
    }
    // ondemand: straight to the top rate above 70% load, then down only
    // after 10 samples of 20 ms (as r36s-settings: emulators work in
    // bursts, schedutil's averaged load left games at 816-1200 MHz). The
    // tunables are global, or per policy on some drivers.
    if cpu == "ondemand" {
        let mut dirs = vec![std::path::PathBuf::from("/sys/devices/system/cpu/cpufreq/ondemand")];
        for e in std::fs::read_dir("/sys/devices/system/cpu/cpufreq")?.flatten() {
            dirs.push(e.path().join("ondemand"));
        }
        for d in dirs.iter().filter(|d| d.is_dir()) {
            std::fs::write(d.join("sampling_rate"), "20000")?;
            std::fs::write(d.join("up_threshold"), "70")?;
            std::fs::write(d.join("sampling_down_factor"), "10")?;
        }
    }
    for e in std::fs::read_dir("/sys/class/devfreq")?.flatten() {
        let d = e.path();
        if !d.to_string_lossy().ends_with(".gpu") {
            continue;
        }
        let avail = std::fs::read_to_string(d.join("available_governors")).unwrap_or_default();
        if avail.split_whitespace().any(|g| g == gpu) {
            std::fs::write(d.join("governor"), gpu)?;
        }
    }
    ram(pw)
}

/// The memory's range (min, max), Hz, for the profile, from the speeds the
/// DDR offers (`points`: from 328 MHz up to config.txt ddr=):
///   - Performance: the top only;
///   - Balanced: from ram_balanced (or the next speed above) to the top;
///   - Powersave: from the lowest to ram_powersave (or the next below).
pub fn ram_range(pw: Power, points: &[u64]) -> Option<(u64, u64)> {
    let (lo, top) = (*points.iter().min()?, *points.iter().max()?);
    let hz = |mhz: u32| mhz as u64 * 1_000_000;
    Some(match pw.profile {
        Profile::Performance => (top, top),
        Profile::Balanced => (points.iter().copied().filter(|&f| f >= hz(pw.ram_balanced)).min().unwrap_or(top), top),
        Profile::Powersave => (lo, points.iter().copied().filter(|&f| f <= hz(pw.ram_powersave)).max().unwrap_or(lo)),
    })
}

/// The DDR within the profile's range (min_freq and max_freq of px30-ddr's
/// devfreq device). No device (ddr=boot, no DDR monitor): a fixed rate.
fn ram(pw: Power) -> io::Result<()> {
    let d = Path::new(DMC);
    let Ok(text) = std::fs::read_to_string(d.join("available_frequencies")) else {
        return Ok(());
    };
    let points: Vec<u64> = text.split_whitespace().filter_map(|f| f.parse().ok()).collect();
    let (Some((min, max)), Some(lo), Some(top)) = (ram_range(pw, &points), points.iter().min(), points.iter().max())
    else {
        return Ok(());
    };
    // the whole range first: the old limits may exclude the new ones
    std::fs::write(d.join("min_freq"), lo.to_string())?;
    std::fs::write(d.join("max_freq"), top.to_string())?;
    std::fs::write(d.join("max_freq"), max.to_string())?;
    std::fs::write(d.join("min_freq"), min.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let s = Settings {
            volume: 35,
            brightness: 40,
            profile: Profile::Performance,
            screen_off: 2,
            dim: false,
            font: FontStyle::Smooth,
            sleep_after: 0,
            power_key: PowerKey::Menu,
            perf_overlay: PerfOverlay::Full,
            ram_powersave: 328,
            ram_balanced: 528,
        };
        assert_eq!(Settings::parse(&s.to_text()), s);
    }

    #[test]
    fn one_value_on_top() {
        let d = Settings::default();
        assert_eq!(d.with("perf_overlay", "compact").unwrap().perf_overlay, PerfOverlay::Compact);
        assert_eq!(d.with("screen_off", "2").unwrap().screen_off, 2);
        assert_eq!(d.with("dim", "0").unwrap().dim, false);
        // clamped or unknown: refused, nothing changes
        assert!(d.with("brightness", "1").is_none());
        assert!(d.with("perf_overlay", "huge").is_none());
        assert!(d.with("colour", "red").is_none());
        assert_eq!(d.with("ram_powersave", "328").unwrap().ram_powersave, 328);
        assert!(d.with("ram_balanced", "666").is_none());
    }

    #[test]
    fn ram_ranges() {
        let m = |v: u64| v * 1_000_000;
        let pw = |profile, ram_powersave, ram_balanced| Power { profile, ram_powersave, ram_balanced };
        let to786 = [m(328), m(528), m(666), m(786)];
        assert_eq!(ram_range(pw(Profile::Performance, 528, 328), &to786), Some((m(786), m(786))));
        assert_eq!(ram_range(pw(Profile::Balanced, 528, 328), &to786), Some((m(328), m(786))));
        assert_eq!(ram_range(pw(Profile::Balanced, 528, 528), &to786), Some((m(528), m(786))));
        assert_eq!(ram_range(pw(Profile::Powersave, 528, 328), &to786), Some((m(328), m(528))));
        assert_eq!(ram_range(pw(Profile::Powersave, 328, 328), &to786), Some((m(328), m(328))));
        // ddr=528: Powersave up to 528 is the whole range
        let to528 = [m(328), m(528)];
        assert_eq!(ram_range(pw(Profile::Powersave, 528, 328), &to528), Some((m(328), m(528))));
        assert_eq!(ram_range(pw(Profile::Balanced, 528, 528), &to528), Some((m(528), m(528))));
        assert_eq!(ram_range(pw(Profile::Balanced, 528, 328), &[]), None);
    }

    #[test]
    fn bad_and_missing_values_are_defaults() {
        let s = Settings::parse("volume=abc\nbrightness=1\nfont=comic\njunk\nprofile=fast\n");
        let d = Settings::default();
        assert_eq!(s.volume, d.volume);
        assert_eq!(s.brightness, BRIGHTNESS_MIN);
        assert_eq!(s.font, d.font);
        assert_eq!(s.profile, d.profile);
        assert_eq!(Settings::parse(""), d);
    }

    #[test]
    fn later_lines_win() {
        // r36s-settings appends; the last line of a key is the current value
        assert_eq!(Settings::parse("volume=10\nvolume=20\n").volume, 20);
    }

    #[test]
    fn cycling() {
        assert_eq!(cycle(&SCREEN_OFF_MINUTES, 5, 1), 10);
        assert_eq!(cycle(&SCREEN_OFF_MINUTES, 10, 1), 10);
        assert_eq!(cycle(&SCREEN_OFF_MINUTES, 0, -1), 0);
        assert_eq!(cycle(&SCREEN_OFF_MINUTES, 3, 1), 5);
        assert_eq!(cycle(&SCREEN_OFF_MINUTES, 3, -1), 2);
        assert_eq!(cycle(&SLEEP_MINUTES, 99, -1), 30);
    }

    #[test]
    fn gamma() {
        assert_eq!(brightness_raw(100, 255), 255);
        assert_eq!(brightness_raw(50, 255), 64);
        assert_eq!(brightness_raw(0, 255), 1);
    }
}
