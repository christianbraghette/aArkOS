// SPDX-License-Identifier: GPL-3.0-or-later
//! Performance tweaks: the top speeds of the memory (DDR), of the CPU
//! (overclocks included) and of the GPU, and the undervolt of the CPU
//! (vdd_arm) and of the logic rail (vdd_logic: GPU, memory controller, bus).
//!
//! The values live in config.txt on the BOOT partition (ddr=, cpu_max=,
//! gpu_max=, cpu_uv=, logic_uv=), where the firmware reads them
//! (firmware/init): it drops the CPU and GPU points above their top speeds
//! and lowers the voltages of the device tree before starting the system,
//! and treats new values as a trial.
//! Settings > Tweaks writes them, says in tweaks-ask what to do with them
//! ([`Ask`]) and restarts:
//!   - Apply: kept once the system has started (the boot is the test);
//!   - Apply and test: the frontend runs the test (rootfs/tweak-test) and
//!     this screen shows it; kept when it passes;
//!   - Test: the values in use, unchanged, through the same test.
//! A failed test puts the last tested values back; a freeze or a reset
//! before the end does the same at the next power on (after Apply: the
//! values in use before). The test screen's loop is in tweak_test.rs; its
//! picture: r36s-sysmenu --preview <ppm> tweaks.

use std::io;

use ui::draw::Canvas;
use ui::pocket::art::{self, Face};
use ui::pocket::{parts, H, W};
use ui::theme::*;

pub const CONFIG: &str = "/boot/config.txt";
/// the values being tried (firmware/init); gone once the test passed
pub const TRIAL: &str = "/boot/tweaks-trial";
/// one line: how the last trial ended
pub const RESULT: &str = "/boot/tweaks-result";
/// what the next power on does with the values (firmware/init): [`Ask`]
pub const ASK: &str = "/boot/tweaks-ask";
/// the test's progress (rootfs/tweak-test): "step <text>", "pass", "fail <why>"
pub const STATUS: &str = "/run/r36s/tweak-test";

/// DDR choices in MHz; 0: the loader's 333 MHz ("ddr=boot")
pub const DDR: [u32; 6] = [0, 528, 666, 786, 924, 1032];
/// CPU top speeds in MHz: 1512 the RK3326's rated maximum, above it
/// overclocks (kernel/dts/rk3326-r36s-common.dtsi)
pub const CPU: [u32; 3] = [1512, 1560, 1608];
/// GPU top speeds in MHz, the default last: 600 = gpll/2, above the
/// Rockchip kernel's 520; 480 (gpll/2.5) is off in the device tree
/// (kernel/dts/rk3326-r36s-common.dtsi)
pub const GPU: [u32; 2] = [400, 600];
/// where CPU and GPU throttle (px30.dtsi's target trip), degrees C: the
/// test screen's temperatures turn hot from here
pub const THROTTLE_C: u32 = 85;
/// undervolt choices in mV
pub const CPU_UV: [u32; 7] = [0, 25, 50, 75, 100, 125, 150];
pub const LOGIC_UV: [u32; 5] = [0, 25, 50, 75, 100];
/// about how long the test runs (stress 120 s, the memory test, the
/// memory's speed changes)
const TEST_SECS: u64 = 280;
/// the result stays on screen this long
pub const RESULT_SECS: u64 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tweaks {
    pub ddr: u32,
    pub cpu_max: u32,
    pub gpu_max: u32,
    pub cpu_uv: u32,
    pub logic_uv: u32,
}

impl Tweaks {
    /// From config.txt text ("key=value" lines, # comments, CRLF or LF)
    pub fn parse(text: &str) -> Tweaks {
        let get = |k: &str| -> Option<String> {
            text.lines().find_map(|l| {
                let l = l.trim_end_matches('\r');
                if l.trim_start().starts_with('#') {
                    return None;
                }
                let (key, v) = l.split_once('=')?;
                (key.trim() == k).then(|| v.trim().to_string())
            })
        };
        let num = |k: &str| get(k).and_then(|v| v.parse::<u32>().ok());
        Tweaks {
            ddr: num("ddr").filter(|d| DDR.contains(d)).unwrap_or(0),
            cpu_max: num("cpu_max").filter(|c| CPU.contains(c)).unwrap_or(CPU[0]),
            gpu_max: num("gpu_max").filter(|g| GPU.contains(g)).unwrap_or(GPU[GPU.len() - 1]),
            cpu_uv: num("cpu_uv").unwrap_or(0).min(150),
            logic_uv: num("logic_uv").unwrap_or(0).min(100),
        }
    }

    pub fn read() -> Tweaks {
        Tweaks::parse(&std::fs::read_to_string(CONFIG).unwrap_or_default())
    }

    fn pairs(&self) -> [(&'static str, String); 5] {
        let ddr = if self.ddr == 0 { "boot".to_string() } else { self.ddr.to_string() };
        [
            ("ddr", ddr),
            ("cpu_max", self.cpu_max.to_string()),
            ("gpu_max", self.gpu_max.to_string()),
            ("cpu_uv", self.cpu_uv.to_string()),
            ("logic_uv", self.logic_uv.to_string()),
        ]
    }

    /// config.txt text with these values: each key's line replaced (with
    /// its own line ending), or added at the end
    pub fn apply_to(&self, text: &str) -> String {
        let mut out = String::new();
        let mut done = [false; 5];
        let pairs = self.pairs();
        for line in text.split_inclusive('\n') {
            let body = line.trim_end_matches(['\n', '\r']);
            let end = &line[body.len()..];
            let key = body.split_once('=').map(|(k, _)| k.trim());
            let i = pairs.iter().position(|(k, _)| Some(*k) == key);
            match i {
                Some(i) if !body.trim_start().starts_with('#') && !done[i] => {
                    out += &format!("{}={}{}", pairs[i].0, pairs[i].1, if end.is_empty() { "\r\n" } else { end });
                    done[i] = true;
                }
                _ => out += line,
            }
        }
        if !out.is_empty() && !out.ends_with('\n') {
            out += "\r\n";
        }
        for (i, (k, v)) in pairs.iter().enumerate() {
            if !done[i] {
                out += &format!("{k}={v}\r\n");
            }
        }
        out
    }

    /// Into config.txt (the firmware tries them at the next power on)
    pub fn write(&self) -> io::Result<()> {
        let text = std::fs::read_to_string(CONFIG).unwrap_or_default();
        let tmp = format!("{CONFIG}.new");
        std::fs::write(&tmp, self.apply_to(&text))?;
        std::fs::rename(&tmp, CONFIG)?;
        // SAFETY: plain sync(2): a restart follows
        unsafe { libc::sync() };
        Ok(())
    }

    /// "RAM 924, CPU 1608, GPU 600 MHz, CPU -50 mV, logic -25 mV"
    /// (undervolts only when set): short enough for the help of Settings >
    /// Tweaks
    pub fn describe(&self) -> String {
        let ddr = if self.ddr == 0 { 333 } else { self.ddr };
        let mut s = format!("RAM {ddr}, CPU {}, GPU {} MHz", self.cpu_max, self.gpu_max);
        if self.cpu_uv > 0 {
            s += &format!(", CPU -{} mV", self.cpu_uv);
        }
        if self.logic_uv > 0 {
            s += &format!(", logic -{} mV", self.logic_uv);
        }
        if self.cpu_uv == 0 && self.logic_uv == 0 {
            s += ", no undervolt";
        }
        s
    }
}

/// What the next power on does with the values in config.txt
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// keep them once the system has started (Apply)
    Boot,
    /// run the test on them (Apply and test, Test)
    Test,
}

/// Tell the firmware (tweaks-ask, read and removed at the next power on)
pub fn ask(a: Ask) -> io::Result<()> {
    std::fs::write(ASK, if a == Ask::Boot { "boot\n" } else { "test\n" })?;
    // SAFETY: plain sync(2): a restart follows
    unsafe { libc::sync() };
    Ok(())
}

/// How the last trial ended, for Settings
pub fn last_result() -> Option<String> {
    let t = std::fs::read_to_string(RESULT).ok()?;
    t.lines().next().map(|l| l.trim().to_string()).filter(|l| !l.is_empty())
}

/// The test's state from its status file
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Step(String),
    Pass,
    Fail(String),
}

pub fn parse_status(text: &str) -> Status {
    let l = text.lines().next().unwrap_or("").trim();
    if l == "pass" {
        Status::Pass
    } else if let Some(why) = l.strip_prefix("fail") {
        Status::Fail(why.trim().to_string())
    } else {
        Status::Step(l.strip_prefix("step").unwrap_or(l).trim().to_string())
    }
}

pub fn status() -> Status {
    parse_status(&std::fs::read_to_string(STATUS).unwrap_or_default())
}

/// How the chip runs while the test loads it, shown under the step
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Chip {
    /// the SoC's and the GPU's thermal zones, degrees C
    pub soc_c: Option<i64>,
    pub gpu_c: Option<i64>,
    pub logic_mv: Option<i64>,
    pub cpu_mhz: Option<i64>,
    pub gpu_mhz: Option<i64>,
    pub ram_mhz: Option<i64>,
}

fn sys_num(path: &str) -> Option<i64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// The first entry of `class` (a /sys/class directory) whose `attr` file
/// reads `value`
fn sys_find(class: &str, attr: &str, value: &str) -> Option<String> {
    let mut v: Vec<String> = std::fs::read_dir(class)
        .ok()?
        .flatten()
        .map(|e| e.path().to_string_lossy().into_owned())
        .filter(|p| std::fs::read_to_string(format!("{p}/{attr}")).is_ok_and(|s| s.trim() == value))
        .collect();
    v.sort();
    v.into_iter().next()
}

/// Reads the [`Chip`]: the speeds from the performance overlay's sampler,
/// the thermal zones and vdd_logic found once by name
#[derive(Default)]
pub struct ChipReader {
    perf: crate::perf::Sampler,
    found: bool,
    soc: Option<String>,
    gpu: Option<String>,
    logic: Option<String>,
}

impl ChipReader {
    pub fn read(&mut self) -> Chip {
        if !self.found {
            self.soc = sys_find("/sys/class/thermal", "type", "soc-thermal");
            self.gpu = sys_find("/sys/class/thermal", "type", "gpu-thermal");
            self.logic = sys_find("/sys/class/regulator", "name", "vdd_logic");
            self.found = true;
        }
        let s = self.perf.sample();
        let temp = |z: &Option<String>| z.as_ref().and_then(|z| sys_num(&format!("{z}/temp"))).map(|m| m / 1000);
        Chip {
            soc_c: temp(&self.soc),
            gpu_c: temp(&self.gpu),
            logic_mv: self.logic.as_ref().and_then(|r| sys_num(&format!("{r}/microvolts"))).map(|u| u / 1000),
            cpu_mhz: s.cpu_mhz,
            gpu_mhz: s.gpu_mhz,
            ram_mhz: s.ddr_mhz,
        }
    }
}

/// The two lines of the [`Chip`], with their colours: the temperatures
/// (SUNSET once one of them reaches `throttle_c`, where CPU and GPU slow
/// down) and the speeds
pub fn chip_lines(ch: &Chip, throttle_c: u32) -> [(String, u32); 2] {
    let n = |v: Option<i64>| v.map_or("-".to_string(), |v| v.to_string());
    let hot = ch.soc_c.max(ch.gpu_c).is_some_and(|t| t >= throttle_c as i64);
    [
        (
            format!("SoC {} C   GPU {} C   logic {} mV", n(ch.soc_c), n(ch.gpu_c), n(ch.logic_mv)),
            if hot { SUNSET } else { SNOW },
        ),
        (
            format!("CPU {}   GPU {}   RAM {} MHz", n(ch.cpu_mhz), n(ch.gpu_mhz), n(ch.ram_mhz)),
            SNOW,
        ),
    ]
}

/// The test screen on the logical canvas: a panel over `bg` (the veiled
/// backdrop of the menus); while a step runs, `chip` under it (hot from
/// `throttle_c`)
pub fn draw(c: &mut Canvas, bg: &Canvas, trial: &str, st: &Status, secs: u64, chip: &Chip, throttle_c: u32) {
    c.copy_from(bg);
    let (pw, ph) = (264, 160);
    let (px, py) = ((W - pw) / 2, (H - ph) / 2);
    let cx = W / 2;
    let (line, col, detail) = match st {
        Status::Step(t) => (if t.is_empty() { "Starting".to_string() } else { t.clone() }, SNOW, String::new()),
        Status::Pass => ("Passed: the new values are kept".into(), GOLD, String::new()),
        Status::Fail(why) => ("Failed: back to the last good values".into(), SUNSET, why.clone()),
    };
    // a dark box, its border the outcome: every line stays readable
    let border = match st {
        Status::Step(_) => SNOW,
        Status::Pass => GOLD,
        Status::Fail(_) => SUNSET,
    };
    parts::well(c, px, py, pw, ph, border);
    parts::text_c(c, cx, py + 10, "Testing the tweaks", SNOW, Face::Bold, Some(SHADOW));
    parts::text_c(c, cx, py + 26, &art::fit(trial, pw - 16, Face::Small), LAVENDER, Face::Small, None);
    parts::text_c(c, cx, py + 44, &art::fit(&line, pw - 16, Face::Regular), col, Face::Regular, Some(SHADOW));
    parts::text_c(c, cx, py + 60, &art::fit(&detail, pw - 16, Face::Small), LAVENDER, Face::Small, None);
    let tail = match st {
        Status::Step(_) => format!("{}:{:02} of about {}:{:02}", secs / 60, secs % 60, TEST_SECS / 60, TEST_SECS % 60),
        Status::Pass => String::new(),
        Status::Fail(_) => "Restarting...".into(),
    };
    parts::text_c(c, cx, py + 74, &tail, SNOW, Face::Regular, Some(SHADOW));
    if matches!(st, Status::Step(_)) {
        for (i, (l, col)) in chip_lines(chip, throttle_c).iter().enumerate() {
            parts::text_c(c, cx, py + 96 + 16 * i as i32, &art::fit(l, pw - 16, Face::Regular), *col, Face::Regular, Some(SHADOW));
        }
    }
    if !matches!(st, Status::Pass) {
        parts::text_c(c, cx, py + 136, "Do not power off.", LAVENDER, Face::Small, None);
        parts::text_c(c, cx, py + 146, "A freeze also puts the old values back.", LAVENDER, Face::Small, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_apply() {
        let text = "# ddr: comment ddr=1\r\nddr=786\r\npanel=auto\r\ncpu_uv=\r\n";
        let t = Tweaks::parse(text);
        assert_eq!(t, Tweaks { ddr: 786, cpu_max: 1512, gpu_max: 600, cpu_uv: 0, logic_uv: 0 });
        let new = Tweaks { ddr: 924, cpu_max: 1608, gpu_max: 400, cpu_uv: 50, logic_uv: 25 };
        let out = new.apply_to(text);
        assert_eq!(
            out,
            "# ddr: comment ddr=1\r\nddr=924\r\npanel=auto\r\ncpu_uv=50\r\ncpu_max=1608\r\ngpu_max=400\r\nlogic_uv=25\r\n"
        );
        assert_eq!(Tweaks::parse(&out), new);
        // LF file, no newline at the end
        assert_eq!(
            new.apply_to("ddr=528"),
            "ddr=924\r\ncpu_max=1608\r\ngpu_max=400\r\ncpu_uv=50\r\nlogic_uv=25\r\n"
        );
        assert_eq!(
            Tweaks { ddr: 0, ..new }.apply_to("ddr=528\n"),
            "ddr=boot\ncpu_max=1608\r\ngpu_max=400\r\ncpu_uv=50\r\nlogic_uv=25\r\n"
        );
        // unknown values and missing lines
        assert_eq!(
            Tweaks::parse("ddr=boot\nddr=999\ncpu_max=2000\ngpu_max=520"),
            Tweaks { ddr: 0, cpu_max: 1512, gpu_max: 600, cpu_uv: 0, logic_uv: 0 }
        );
    }

    #[test]
    fn statuses() {
        assert_eq!(parse_status("step Memory test\n"), Status::Step("Memory test".into()));
        assert_eq!(parse_status("pass\n"), Status::Pass);
        assert_eq!(parse_status("fail memory errors\n"), Status::Fail("memory errors".into()));
        assert_eq!(parse_status(""), Status::Step(String::new()));
    }

    #[test]
    fn chip() {
        let ch = Chip { soc_c: Some(79), gpu_c: Some(81), logic_mv: Some(1150), cpu_mhz: Some(1416), gpu_mhz: None, ram_mhz: Some(786) };
        let [t, f] = chip_lines(&ch, 80);
        assert_eq!(t, ("SoC 79 C   GPU 81 C   logic 1150 mV".to_string(), SUNSET));
        assert_eq!(f, ("CPU 1416   GPU -   RAM 786 MHz".to_string(), SNOW));
        let cool = Chip { soc_c: Some(79), gpu_c: Some(70), ..ch };
        assert_eq!(chip_lines(&cool, 80)[0].1, SNOW);
        assert_eq!(chip_lines(&cool, 75)[0].1, SUNSET);
        for (l, _) in chip_lines(&Chip { soc_c: Some(100), gpu_c: Some(100), logic_mv: Some(1350), cpu_mhz: Some(1608), gpu_mhz: Some(600), ram_mhz: Some(1032) }, 80) {
            assert!(art::width(Face::Regular, &l) <= 264 - 16, "{l}");
        }
    }

    #[test]
    fn describe() {
        let t = Tweaks { ddr: 924, cpu_max: 1608, gpu_max: 600, cpu_uv: 50, logic_uv: 0 };
        assert_eq!(t.describe(), "RAM 924, CPU 1608, GPU 600 MHz, CPU -50 mV");
        assert_eq!(
            Tweaks { ddr: 0, cpu_max: 1512, gpu_max: 400, cpu_uv: 0, logic_uv: 25 }.describe(),
            "RAM 333, CPU 1512, GPU 400 MHz, logic -25 mV"
        );
        assert_eq!(
            Tweaks { ddr: 786, cpu_max: 1512, gpu_max: 600, cpu_uv: 0, logic_uv: 0 }.describe(),
            "RAM 786, CPU 1512, GPU 600 MHz, no undervolt"
        );
    }
}
