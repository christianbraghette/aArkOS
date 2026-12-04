// SPDX-License-Identifier: GPL-3.0-or-later
//! The system settings (contract C5 in docs/contracts.md).
//!
//! They are saved in /var/lib/r36s/settings, as "key=value" lines. That is
//! the same file r36s-settings uses: it restores them at boot and serves
//! scripts. The system menu daemon is the one program that changes them
//! while the system runs. It loads them once, keeps them in memory (opening
//! a menu reads nothing), and has an [`Applier`] put each change into effect
//! on a background thread: brightness and profile through sysfs, volume
//! through amixer. A slider never waits for that.
//!
//! The profile sets the governors of the CPU, the GPU and the memory (the
//! DDR, px30-ddr's devfreq device "dmc", from 328 MHz up to config.txt ddr=):
//! see [`governors`].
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
/// px30-ddr's devfreq device
const DMC: &str = "/sys/class/devfreq/dmc";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Profile {
    Powersave,
    Balanced,
    Performance,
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

/// The R36S as a USB device of a computer (rootfs/usb-gadget)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsbPc {
    Off,
    /// the games card and the logs over MTP
    Files,
    /// a login on a USB serial port
    Console,
    Both,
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
    /// minutes without a button press before suspending, 0 = never
    pub sleep_after: u32,
    pub power_key: PowerKey,
    pub perf_overlay: PerfOverlay,
    /// the blips of the buttons in the menus (ui::pocket::sound)
    pub menu_sounds: bool,
    pub usb_pc: UsbPc,
    /// Wi-Fi on USB adapters (rootfs/wifi)
    pub wifi: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            volume: 60,
            brightness: 80,
            profile: Profile::Balanced,
            screen_off: 5,
            dim: true,
            sleep_after: 10,
            power_key: PowerKey::Sleep,
            perf_overlay: PerfOverlay::Off,
            menu_sounds: true,
            usb_pc: if usb_role_switch_board() { UsbPc::Off } else { UsbPc::Files },
            wifi: true,
        }
    }
}

/// The OTG port has a role switch (original, Soysauce: no ID pin): there a
/// gadget makes the port a device and USB adapters stop working, so USB to
/// a computer is off by default; elsewhere (the clone) the ID pin decides
/// and the default is files. From the device tree, as r36s-settings reads it.
pub fn usb_role_switch_board() -> bool {
    Path::new("/proc/device-tree/usb@ff300000/usb-role-switch").exists()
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
names!(PowerKey { Sleep = "sleep", Menu = "menu" });
names!(PerfOverlay { Off = "off", Compact = "compact", Full = "full" });
names!(UsbPc { Off = "off", Files = "files", Console = "console", Both = "both" });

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
                "sleep_after" => s.sleep_after = num().map_or(s.sleep_after, |n| n.max(0) as u32),
                "power_key" => s.power_key = PowerKey::from_name(v).unwrap_or(s.power_key),
                "perf_overlay" => s.perf_overlay = PerfOverlay::from_name(v).unwrap_or(s.perf_overlay),
                "menu_sounds" => s.menu_sounds = num().map_or(s.menu_sounds, |n| n != 0),
                "usb_pc" => s.usb_pc = UsbPc::from_name(v).unwrap_or(s.usb_pc),
                "wifi" => s.wifi = num().map_or(s.wifi, |n| n != 0),
                _ => {}
            }
        }
        s
    }

    pub fn to_text(&self) -> String {
        format!(
            "volume={}\nbrightness={}\nprofile={}\nscreen_off={}\ndim={}\nsleep_after={}\npower_key={}\nperf_overlay={}\nmenu_sounds={}\nusb_pc={}\nwifi={}\n",
            self.volume,
            self.brightness,
            self.profile.name(),
            self.screen_off,
            self.dim as u8,
            self.sleep_after,
            self.power_key.name(),
            self.perf_overlay.name(),
            self.menu_sounds as u8,
            self.usb_pc.name(),
            self.wifi as u8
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

    pub fn save_to(&self, p: &Path) -> io::Result<()> {
        if let Some(dir) = p.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = p.with_extension("new");
        std::fs::write(&tmp, self.to_text())?;
        std::fs::rename(&tmp, p)
    }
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
        if new.profile != old.profile {
            self.applier.send(Apply::Profile(new.profile));
        }
        if new.usb_pc != old.usb_pc {
            self.applier.send(Apply::UsbPc(new.usb_pc));
        }
        if new.wifi != old.wifi {
            self.applier.send(Apply::Wifi(new.wifi));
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

/// A change to put into effect
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Apply {
    Volume(i32),
    /// percent; used for dimming too (not saved)
    Brightness(i32),
    Profile(Profile),
    /// backlight on (true) or off: screen off after N minutes
    Backlight(bool),
    UsbPc(UsbPc),
    Wifi(bool),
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
        Apply::UsbPc(m) => usb_pc(m),
        Apply::Wifi(on) => wifi(on),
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

/// The gadget on the OTG port (as r36s-settings): it may take a second
/// (umtprd starts), on the applier's thread
fn usb_pc(m: UsbPc) -> io::Result<()> {
    let st = Command::new("/usr/libexec/r36s/usb-gadget")
        .arg(m.name())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if st.success() {
        Ok(())
    } else {
        Err(io::Error::other("usb-gadget failed"))
    }
}

/// Every Wi-Fi adapter up or down (as r36s-settings)
fn wifi(on: bool) -> io::Result<()> {
    let st = Command::new("/usr/libexec/r36s/wifi")
        .arg(if on { "on" } else { "off" })
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if st.success() {
        Ok(())
    } else {
        Err(io::Error::other("wifi failed"))
    }
}

/// The governors of a profile: the CPU's (cpufreq), and the one of the GPU
/// and the memory (devfreq). Powersave holds the lowest speed, Performance
/// the top (for the memory, config.txt ddr=), Balanced follows the load.
pub fn governors(p: Profile) -> (&'static str, &'static str) {
    match p {
        Profile::Powersave => ("powersave", "powersave"),
        Profile::Balanced => ("ondemand", "simple_ondemand"),
        Profile::Performance => ("performance", "performance"),
    }
}

/// The governors of the profile (as r36s-settings). The devfreq governors
/// are modules: r36s-settings loads the three at boot.
fn profile(p: Profile) -> io::Result<()> {
    let (cpu, dev) = governors(p);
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
        if d.to_string_lossy().ends_with(".gpu") {
            devfreq_governor(&d, dev)?;
        }
    }
    ram(dev)
}

/// A devfreq device's governor, when the kernel has it
fn devfreq_governor(d: &Path, gov: &str) -> io::Result<()> {
    let avail = std::fs::read_to_string(d.join("available_governors")).unwrap_or_default();
    if avail.split_whitespace().any(|g| g == gov) {
        std::fs::write(d.join("governor"), gov)?;
    }
    Ok(())
}

/// The memory's governor (px30-ddr's devfreq device), over its whole range:
/// a limit left by someone else (the tweaks test holds each speed in turn
/// through min_freq and max_freq) would hide the top or the lowest speed.
/// No device (ddr=boot, no DDR monitor): a fixed rate, nothing to do.
fn ram(gov: &str) -> io::Result<()> {
    let d = Path::new(DMC);
    let Ok(text) = std::fs::read_to_string(d.join("available_frequencies")) else {
        return Ok(());
    };
    let points: Vec<u64> = text.split_whitespace().filter_map(|f| f.parse().ok()).collect();
    if let (Some(lo), Some(top)) = (points.iter().min(), points.iter().max()) {
        std::fs::write(d.join("min_freq"), lo.to_string())?;
        std::fs::write(d.join("max_freq"), top.to_string())?;
    }
    devfreq_governor(d, gov)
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
            sleep_after: 0,
            power_key: PowerKey::Menu,
            perf_overlay: PerfOverlay::Full,
            menu_sounds: false,
            usb_pc: UsbPc::Both,
            wifi: false,
        };
        assert_eq!(Settings::parse(&s.to_text()), s);
    }

    #[test]
    fn one_value_on_top() {
        let d = Settings::default();
        assert_eq!(d.with("perf_overlay", "compact").unwrap().perf_overlay, PerfOverlay::Compact);
        assert_eq!(d.with("screen_off", "2").unwrap().screen_off, 2);
        assert_eq!(d.with("dim", "0").unwrap().dim, false);
        assert_eq!(d.with("usb_pc", "console").unwrap().usb_pc, UsbPc::Console);
        assert!(d.with("usb_pc", "network").is_none());
        // clamped or unknown: refused, nothing changes
        assert!(d.with("brightness", "1").is_none());
        assert!(d.with("perf_overlay", "huge").is_none());
        assert!(d.with("colour", "red").is_none());
    }

    #[test]
    fn profile_governors() {
        assert_eq!(governors(Profile::Powersave), ("powersave", "powersave"));
        assert_eq!(governors(Profile::Balanced), ("ondemand", "simple_ondemand"));
        assert_eq!(governors(Profile::Performance), ("performance", "performance"));
    }

    #[test]
    fn bad_and_missing_values_are_defaults() {
        let s = Settings::parse("volume=abc\nbrightness=1\nfont=comic\njunk\nprofile=fast\n");
        let d = Settings::default();
        assert_eq!(s.volume, d.volume);
        assert_eq!(s.brightness, BRIGHTNESS_MIN);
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
