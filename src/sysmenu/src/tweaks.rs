// SPDX-License-Identifier: GPL-3.0-or-later
//! Performance tweaks: the top speeds of the memory (DDR) and of the CPU,
//! overclocks included, and the undervolt of the CPU (vdd_arm) and of the
//! logic rail (vdd_logic: GPU, memory controller, bus).
//!
//! The values live in config.txt on the BOOT partition (ddr=, cpu_max=,
//! cpu_uv=, logic_uv=), where the firmware reads them (firmware/init): it
//! drops the CPU points above cpu_max and lowers the voltages of the device
//! tree before starting the system, and treats new values as a trial.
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
            cpu_uv: num("cpu_uv").unwrap_or(0).min(150),
            logic_uv: num("logic_uv").unwrap_or(0).min(100),
        }
    }

    pub fn read() -> Tweaks {
        Tweaks::parse(&std::fs::read_to_string(CONFIG).unwrap_or_default())
    }

    fn pairs(&self) -> [(&'static str, String); 4] {
        let ddr = if self.ddr == 0 { "boot".to_string() } else { self.ddr.to_string() };
        [
            ("ddr", ddr),
            ("cpu_max", self.cpu_max.to_string()),
            ("cpu_uv", self.cpu_uv.to_string()),
            ("logic_uv", self.logic_uv.to_string()),
        ]
    }

    /// config.txt text with these values: each key's line replaced (with
    /// its own line ending), or added at the end
    pub fn apply_to(&self, text: &str) -> String {
        let mut out = String::new();
        let mut done = [false; 4];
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

    /// "RAM 924 MHz, CPU 1608 MHz -50 mV, logic -25 mV" (undervolts only
    /// when set)
    pub fn describe(&self) -> String {
        let mut s = format!("RAM {} MHz, CPU {} MHz", if self.ddr == 0 { 333 } else { self.ddr }, self.cpu_max);
        if self.cpu_uv > 0 {
            s += &format!(" -{} mV", self.cpu_uv);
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

/// The test screen on the logical canvas: a panel over `bg` (the veiled
/// backdrop of the menus)
pub fn draw(c: &mut Canvas, bg: &Canvas, trial: &str, st: &Status, secs: u64) {
    c.copy_from(bg);
    let (pw, ph) = (264, 132);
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
    if !matches!(st, Status::Pass) {
        parts::text_c(c, cx, py + 100, "Do not power off.", LAVENDER, Face::Small, None);
        parts::text_c(c, cx, py + 110, "A freeze also puts the old values back.", LAVENDER, Face::Small, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_apply() {
        let text = "# ddr: comment ddr=1\r\nddr=786\r\npanel=auto\r\ncpu_uv=\r\n";
        let t = Tweaks::parse(text);
        assert_eq!(t, Tweaks { ddr: 786, cpu_max: 1512, cpu_uv: 0, logic_uv: 0 });
        let new = Tweaks { ddr: 924, cpu_max: 1608, cpu_uv: 50, logic_uv: 25 };
        let out = new.apply_to(text);
        assert_eq!(
            out,
            "# ddr: comment ddr=1\r\nddr=924\r\npanel=auto\r\ncpu_uv=50\r\ncpu_max=1608\r\nlogic_uv=25\r\n"
        );
        assert_eq!(Tweaks::parse(&out), new);
        // LF file, no newline at the end
        assert_eq!(new.apply_to("ddr=528"), "ddr=924\r\ncpu_max=1608\r\ncpu_uv=50\r\nlogic_uv=25\r\n");
        assert_eq!(
            Tweaks { ddr: 0, ..new }.apply_to("ddr=528\n"),
            "ddr=boot\ncpu_max=1608\r\ncpu_uv=50\r\nlogic_uv=25\r\n"
        );
        // unknown speeds and missing lines
        assert_eq!(
            Tweaks::parse("ddr=boot\nddr=999\ncpu_max=2000"),
            Tweaks { ddr: 0, cpu_max: 1512, cpu_uv: 0, logic_uv: 0 }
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
    fn describe() {
        let t = Tweaks { ddr: 924, cpu_max: 1608, cpu_uv: 50, logic_uv: 0 };
        assert_eq!(t.describe(), "RAM 924 MHz, CPU 1608 MHz -50 mV");
        assert_eq!(
            Tweaks { ddr: 0, cpu_max: 1512, cpu_uv: 0, logic_uv: 0 }.describe(),
            "RAM 333 MHz, CPU 1512 MHz, no undervolt"
        );
    }
}
