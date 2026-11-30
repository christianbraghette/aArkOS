// SPDX-License-Identifier: GPL-3.0-or-later
//! The performance overlay (setting perf_overlay): how the hardware runs
//! while a game is on screen, read from the kernel once a second.
//!
//!   compact  one line: CPU MHz and load, GPU MHz, temperature, power
//!   full     a box: also the memory (DDR) speed, the battery, RAM and
//!            the swap (zram) in use
//!
//! The CPU load is the share of all cores, then that of the busiest core
//! ("25% max 98%": an emulator on one core shows 25% overall on four).
//!
//! Lease mode only: it goes on the cursor plane over the game (display.rs
//! keeps it there; the volume pop-up takes its place for a second). Only
//! while the lease holder is RetroArch with a core loaded, never over a
//! menu of ours.

use std::time::{Duration, Instant};

use ui::draw::Canvas;
use ui::settings::PerfOverlay;
use ui::pocket::art::{self, Face};
use ui::pocket::paint;
use ui::theme::{LAVENDER, NIGHT, SNOW, SUNSET};

const EVERY: Duration = Duration::from_secs(1);
/// from the top-left corner of the screen (logical pixels, shown at 2x)
const MARGIN: i32 = 3;
const PAD: i32 = 3;
/// translucent background, 0-255
const BG_ALPHA: u32 = 170;
/// the temperature turns SUNSET from here on (degrees C)
const HOT: i64 = 75;

fn read(path: &str) -> Option<String> {
    std::fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

fn num(path: &str) -> Option<i64> {
    read(path)?.split_whitespace().next()?.parse().ok()
}

/// The first entry of `dir` whose name ends with `suffix`
fn find(dir: &str, suffix: &str) -> Option<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path().to_string_lossy().into_owned())
        .filter(|p| p.ends_with(suffix))
        .collect();
    v.sort();
    v.into_iter().next()
}

/// One reading of the hardware
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Sample {
    pub cpu_mhz: Option<i64>,
    /// busy share of all cores since the last sample, percent
    pub cpu_load: Option<i64>,
    /// the same for the busiest core
    pub cpu_max: Option<i64>,
    pub gpu_mhz: Option<i64>,
    pub ddr_mhz: Option<i64>,
    /// the hottest thermal zone, degrees C
    pub temp: Option<i64>,
    /// battery power, watts (charging: what goes in)
    pub watts: Option<f64>,
    pub battery: Option<i64>,
    pub charging: bool,
    /// used and total, MB
    pub ram: Option<(i64, i64)>,
    /// swap (zram) in use, MB
    pub swap: Option<i64>,
}

/// Busy and total jiffies of a /proc/stat line ("cpu" or "cpuN")
type Times = (String, u64, u64);

/// Reads the counters; keeps the CPU times of the last call for the load
#[derive(Default)]
pub struct Sampler {
    cpu: Vec<Times>,
    gpu: Option<String>,
    bat: Option<String>,
}

/// The "cpu" lines of /proc/stat: all CPUs first, then each online core
fn cpu_times(stat: &str) -> Vec<Times> {
    stat.lines()
        .take_while(|l| l.starts_with("cpu"))
        .filter_map(|l| {
            let mut it = l.split_whitespace();
            let name = it.next()?.to_string();
            let v: Vec<u64> = it.filter_map(|x| x.parse().ok()).collect();
            if v.len() < 5 {
                return None;
            }
            let total: u64 = v.iter().take(8).sum();
            // idle + iowait
            Some((name, total - v[3] - v[4], total))
        })
        .collect()
}

/// Busy percent of each line of `now` since the same line in `before`
fn loads(before: &[Times], now: &[Times]) -> Vec<(String, i64)> {
    now.iter()
        .filter_map(|(name, busy, total)| {
            let (_, b0, t0) = before.iter().find(|(n, _, _)| n == name)?;
            (total > t0).then(|| (name.clone(), (busy.saturating_sub(*b0) * 100 / (total - t0)) as i64))
        })
        .collect()
}

impl Sampler {
    pub fn sample(&mut self) -> Sample {
        let mut s = Sample {
            cpu_mhz: num("/sys/devices/system/cpu/cpufreq/policy0/scaling_cur_freq").map(|k| k / 1000),
            ..Sample::default()
        };
        let now = cpu_times(&std::fs::read_to_string("/proc/stat").unwrap_or_default());
        let l = loads(&self.cpu, &now);
        s.cpu_load = l.iter().find(|(n, _)| n == "cpu").map(|(_, p)| *p);
        s.cpu_max = l.iter().filter(|(n, _)| n != "cpu").map(|(_, p)| *p).max();
        self.cpu = now;
        if self.gpu.is_none() {
            self.gpu = find("/sys/class/devfreq", ".gpu");
        }
        s.gpu_mhz = self.gpu.as_ref().and_then(|g| num(&format!("{g}/cur_freq"))).map(|hz| hz / 1_000_000);
        s.ddr_mhz = num("/sys/class/devfreq/dmc/cur_freq").map(|hz| hz / 1_000_000);
        s.temp = std::fs::read_dir("/sys/class/thermal")
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| num(&format!("{}/temp", e.path().display())))
            .max()
            .map(|m| m / 1000);
        if self.bat.is_none() {
            self.bat = std::fs::read_dir("/sys/class/power_supply").ok().and_then(|d| {
                d.flatten()
                    .map(|e| e.path().to_string_lossy().into_owned())
                    .find(|p| read(&format!("{p}/type")).as_deref() == Some("Battery"))
            });
        }
        if let Some(b) = &self.bat {
            s.battery = num(&format!("{b}/capacity"));
            s.charging = matches!(read(&format!("{b}/status")).as_deref(), Some("Charging"));
            // µA and µV; the sign of the current differs between drivers
            if let (Some(ua), Some(uv)) = (num(&format!("{b}/current_now")), num(&format!("{b}/voltage_now"))) {
                s.watts = Some((ua.abs() as f64) * (uv as f64) / 1e12);
            }
        }
        let (mut total, mut avail, mut swap_total, mut swap_free) = (None, None, None, None);
        for l in std::fs::read_to_string("/proc/meminfo").unwrap_or_default().lines() {
            let mut it = l.split_whitespace();
            match (it.next(), it.next().and_then(|v| v.parse::<i64>().ok())) {
                (Some("MemTotal:"), Some(v)) => total = Some(v),
                (Some("MemAvailable:"), Some(v)) => avail = Some(v),
                (Some("SwapTotal:"), Some(v)) => swap_total = Some(v),
                (Some("SwapFree:"), Some(v)) => swap_free = Some(v),
                _ => {}
            }
        }
        if let (Some(t), Some(a)) = (total, avail) {
            s.ram = Some(((t - a.min(t)) / 1024, t / 1024));
        }
        if let (Some(t), Some(f)) = (swap_total, swap_free) {
            s.swap = Some((t - f.min(t)) / 1024);
        }
        s
    }
}

fn or_dash<T: std::fmt::Display>(v: Option<T>) -> String {
    v.map_or("-".into(), |v| v.to_string())
}

/// The lines of the overlay, with their colours
pub fn lines(mode: PerfOverlay, s: &Sample) -> Vec<(String, u32)> {
    let load = s.cpu_load.map_or(String::new(), |l| format!(" {l}%"))
        + &s.cpu_max.map_or(String::new(), |m| format!(" max {m}%"));
    let temp_col = if s.temp.is_some_and(|t| t >= HOT) { SUNSET } else { SNOW };
    let watts = s.watts.map_or("-".into(), |w| format!("{w:.1} W"));
    let power = if s.charging { format!("+{watts}") } else { watts };
    match mode {
        PerfOverlay::Off => vec![],
        PerfOverlay::Compact => vec![(
            format!(
                "CPU {}{load}  GPU {}  {} C  {power}",
                or_dash(s.cpu_mhz),
                or_dash(s.gpu_mhz),
                or_dash(s.temp)
            ),
            SNOW,
        )],
        PerfOverlay::Full => vec![
            (format!("CPU  {} MHz{load}", or_dash(s.cpu_mhz)), SNOW),
            (format!("GPU  {} MHz", or_dash(s.gpu_mhz)), SNOW),
            (format!("DDR  {} MHz", or_dash(s.ddr_mhz)), SNOW),
            (format!("Temp {} C", or_dash(s.temp)), temp_col),
            (
                format!(
                    "Batt {}%  {power}",
                    or_dash(s.battery)
                ),
                LAVENDER,
            ),
            (
                format!(
                    "RAM  {}  swap {}",
                    s.ram.map_or("-".into(), |(u, t)| format!("{u} / {t} MB")),
                    s.swap.map_or("-".into(), |v| format!("{v} MB"))
                ),
                LAVENDER,
            ),
        ],
    }
}

/// The overlay as a small transparent canvas (screen pixels: the pocket
/// font drawn at 2x), and where it goes
pub fn draw(mode: PerfOverlay, s: &Sample) -> Option<(Canvas, i32, i32)> {
    let lines = lines(mode, s);
    if lines.is_empty() {
        return None;
    }
    // logical pixels (shown at 2x)
    let lh = Face::Regular.height() + 1;
    // a fixed size, the widest values: a new size each second would make
    // the display allocate new buffers each second
    let widest = Sample {
        cpu_mhz: Some(8888),
        cpu_load: Some(100),
        cpu_max: Some(100),
        gpu_mhz: Some(8888),
        ddr_mhz: Some(8888),
        temp: Some(188),
        watts: Some(88.8),
        battery: Some(100),
        charging: true,
        ram: Some((8888, 8888)),
        swap: Some(8888),
    };
    let wide = self::lines(mode, &widest);
    let w = lines
        .iter()
        .chain(wide.iter())
        .map(|(t, _)| art::width(Face::Regular, t))
        .max()
        .unwrap_or(0)
        + 2 * PAD;
    let h = lh * lines.len() as i32 + 2 * PAD - 1;
    let mut c = Canvas::transparent(w, h);
    c.fill_blend(0, 0, w, h, NIGHT, BG_ALPHA);
    for (i, (t, col)) in lines.iter().enumerate() {
        art::text(&mut c, PAD, PAD + i as i32 * lh, t, *col, Face::Regular);
    }
    let mut out = Canvas::transparent(2 * w, 2 * h);
    paint::present(&c, &mut out);
    Some((out, 2 * MARGIN, 2 * MARGIN))
}

/// When the overlay is next due, and whether it is on screen
#[derive(Default)]
pub struct Perf {
    pub sampler: Sampler,
    next: Option<Instant>,
    pub shown: bool,
    /// the cursor plane refused it: off until the daemon restarts
    pub failed: bool,
    /// the last lessee checked, and whether it is a game
    game: Option<(i32, bool)>,
}

impl Perf {
    pub fn deadline(&self) -> Option<Instant> {
        self.next
    }

    /// Check again in a second (`on`: the setting is not off)
    pub fn schedule(&mut self, now: Instant, on: bool) {
        self.next = on.then_some(now + EVERY);
    }

    pub fn due(&self, now: Instant) -> bool {
        self.next.is_some_and(|t| now >= t)
    }

    /// The lease holder `pid` is a game (RetroArch with a core); remembered
    /// per pid (the core is loaded once, reading its maps every second
    /// would cost)
    pub fn is_game(&mut self, pid: Option<i32>) -> bool {
        let Some(pid) = pid else {
            self.game = None;
            return false;
        };
        match self.game {
            Some((p, true)) if p == pid => true,
            _ => {
                let g = crate::procs::is_game(pid);
                self.game = Some((pid, g));
                g
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Sample {
        Sample {
            cpu_mhz: Some(1512),
            cpu_load: Some(27),
            cpu_max: Some(98),
            gpu_mhz: Some(520),
            ddr_mhz: Some(528),
            temp: Some(58),
            watts: Some(2.14),
            battery: Some(76),
            charging: false,
            ram: Some((312, 981)),
            swap: Some(0),
        }
    }

    #[test]
    fn compact_is_one_line() {
        let l = lines(PerfOverlay::Compact, &sample());
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].0, "CPU 1512 27% max 98%  GPU 520  58 C  2.1 W");
    }

    #[test]
    fn full_has_every_value() {
        let l: Vec<String> = lines(PerfOverlay::Full, &sample()).into_iter().map(|(t, _)| t).collect();
        assert_eq!(
            l,
            ["CPU  1512 MHz 27% max 98%", "GPU  520 MHz", "DDR  528 MHz", "Temp 58 C", "Batt 76%  2.1 W", "RAM  312 / 981 MB  swap 0 MB"]
        );
    }

    #[test]
    fn busiest_core() {
        // one core fully busy, three idle: 25% overall, max 100%
        let stat = |busy: [u64; 4]| {
            let mut s = format!("cpu  {} 0 0 {} 0 0 0 0 0 0\n", busy.iter().sum::<u64>(), 400 - busy.iter().sum::<u64>());
            for (i, b) in busy.iter().enumerate() {
                s += &format!("cpu{i} {b} 0 0 {} 0 0 0 0 0 0\n", 100 - b);
            }
            s + "intr 0\n"
        };
        let before = cpu_times(&stat([0, 0, 0, 0]));
        let now: Vec<Times> = cpu_times(&stat([0, 0, 0, 0]))
            .into_iter()
            .map(|(n, b, t)| match n.as_str() {
                "cpu" => (n, b + 100, t + 400),
                "cpu2" => (n, b + 100, t + 100),
                _ => (n, b, t + 100),
            })
            .collect();
        let l = loads(&before, &now);
        assert_eq!(l.iter().find(|(n, _)| n == "cpu").map(|p| p.1), Some(25));
        assert_eq!(l.iter().filter(|(n, _)| n != "cpu").map(|p| p.1).max(), Some(100));
    }

    #[test]
    fn missing_values_and_charging() {
        let s = Sample { charging: true, watts: Some(5.0), ..Sample::default() };
        assert_eq!(lines(PerfOverlay::Compact, &s)[0].0, "CPU -  GPU -  - C  +5.0 W");
        assert!(lines(PerfOverlay::Off, &s).is_empty());
    }

    #[test]
    fn hot_is_marked() {
        let s = Sample { temp: Some(80), ..sample() };
        assert_eq!(lines(PerfOverlay::Full, &s)[3].1, SUNSET);
    }
}
