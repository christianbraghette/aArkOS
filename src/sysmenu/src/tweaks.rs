// SPDX-License-Identifier: GPL-3.0-or-later
//! Performance tweaks: the memory (DDR) speed, overclock included, and the
//! undervolt of the CPU (vdd_arm) and of the logic rail (vdd_logic: GPU,
//! memory controller, bus).
//!
//! The values live in config.txt on the BOOT partition (ddr=, cpu_uv=,
//! logic_uv=), where the firmware reads them (firmware/init): it lowers the
//! voltages of the device tree before starting the system, and treats new
//! values as a trial. Settings > Tweaks writes them and restarts; the
//! frontend then runs the test (rootfs/tweak-test) and this screen shows
//! it. The test keeps the values when it passes and puts the last good ones
//! back when it fails; a freeze or a reset during it ends the same way at
//! the next power on. The test screen's loop is in tweak_test.rs (this
//! file is also built into examples/settings_preview.rs).

use std::io;

use ui::draw::Canvas;
use ui::style::Style;
use ui::theme::*;
use ui::widgets as w;

pub const CONFIG: &str = "/boot/config.txt";
/// the values being tried (firmware/init); gone once the test passed
pub const TRIAL: &str = "/boot/tweaks-trial";
/// one line: how the last trial ended
pub const RESULT: &str = "/boot/tweaks-result";
/// the test's progress (rootfs/tweak-test): "step <text>", "pass", "fail <why>"
pub const STATUS: &str = "/run/r36s/tweak-test";

/// DDR choices in MHz; 0: the loader's 333 MHz ("ddr=boot")
pub const DDR: [u32; 6] = [0, 528, 666, 786, 924, 1032];
/// undervolt choices in mV
pub const CPU_UV: [u32; 7] = [0, 25, 50, 75, 100, 125, 150];
pub const LOGIC_UV: [u32; 5] = [0, 25, 50, 75, 100];
/// about how long the test runs (stress 120 s, then the memory test)
const TEST_SECS: u64 = 210;
/// the result stays on screen this long
pub const RESULT_SECS: u64 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tweaks {
    pub ddr: u32,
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
            cpu_uv: num("cpu_uv").unwrap_or(0).min(150),
            logic_uv: num("logic_uv").unwrap_or(0).min(100),
        }
    }

    pub fn read() -> Tweaks {
        Tweaks::parse(&std::fs::read_to_string(CONFIG).unwrap_or_default())
    }

    fn pairs(&self) -> [(&'static str, String); 3] {
        let ddr = if self.ddr == 0 { "boot".to_string() } else { self.ddr.to_string() };
        [("ddr", ddr), ("cpu_uv", self.cpu_uv.to_string()), ("logic_uv", self.logic_uv.to_string())]
    }

    /// config.txt text with these values: each key's line replaced (with
    /// its own line ending), or added at the end
    pub fn apply_to(&self, text: &str) -> String {
        let mut out = String::new();
        let mut done = [false; 3];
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

    /// "RAM 924 MHz, CPU -50 mV, logic -25 mV" (undervolts only when set)
    pub fn describe(&self) -> String {
        let mut s = format!("RAM {} MHz", if self.ddr == 0 { 333 } else { self.ddr });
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

/// The test screen: a panel over whatever is on screen
pub fn draw(c: &mut Canvas, s: &mut Style, bg: &Canvas, trial: &str, st: &Status, secs: u64) {
    c.copy_from(bg);
    let (pw, ph) = (520, 250);
    let (px, py) = ((c.w - pw) / 2, (c.h - ph) / 2);
    let cx = c.w / 2;
    w::panel(c, px, py, pw, ph, 16);
    w::title(c, s, cx, py + 16, "Testing the tweaks");
    w::text_c(c, &mut *s.small, cx, py + 62, LAVENDER, trial);
    let (line, col, detail) = match st {
        Status::Step(t) => (if t.is_empty() { "Starting".to_string() } else { t.clone() }, SNOW, String::new()),
        Status::Pass => ("Passed: the new values are kept".into(), GOLD, String::new()),
        Status::Fail(why) => ("Failed: back to the last good values".into(), SUNSET, why.clone()),
    };
    let line = w::fit(&mut *s.item, &line, pw - 32);
    w::text_c(c, &mut *s.item, cx, py + 104, col, &line);
    let detail = w::fit(&mut *s.small, &detail, pw - 32);
    w::text_c(c, &mut *s.small, cx, py + 134, LAVENDER, &detail);
    let tail = match st {
        Status::Step(_) => format!("{}:{:02} of about {}:{:02}", secs / 60, secs % 60, TEST_SECS / 60, TEST_SECS % 60),
        Status::Pass => String::new(),
        Status::Fail(_) => "Restarting...".into(),
    };
    w::text_c(c, &mut *s.item, cx, py + 160, LAVENDER, &tail);
    if !matches!(st, Status::Pass) {
        w::text_c(c, &mut *s.small, cx, py + 196, LAVENDER, "Do not power off.");
        w::text_c(c, &mut *s.small, cx, py + 218, LAVENDER, "A freeze also puts the old values back.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_apply() {
        let text = "# ddr: comment ddr=1\r\nddr=786\r\npanel=auto\r\ncpu_uv=\r\n";
        let t = Tweaks::parse(text);
        assert_eq!(t, Tweaks { ddr: 786, cpu_uv: 0, logic_uv: 0 });
        let new = Tweaks { ddr: 924, cpu_uv: 50, logic_uv: 25 };
        let out = new.apply_to(text);
        assert_eq!(out, "# ddr: comment ddr=1\r\nddr=924\r\npanel=auto\r\ncpu_uv=50\r\nlogic_uv=25\r\n");
        assert_eq!(Tweaks::parse(&out), new);
        // LF file, no newline at the end
        assert_eq!(new.apply_to("ddr=528"), "ddr=924\r\ncpu_uv=50\r\nlogic_uv=25\r\n");
        assert_eq!(Tweaks { ddr: 0, ..new }.apply_to("ddr=528\n"), "ddr=boot\ncpu_uv=50\r\nlogic_uv=25\r\n");
        // unknown speeds and missing lines
        assert_eq!(Tweaks::parse("ddr=boot\nddr=999"), Tweaks { ddr: 0, cpu_uv: 0, logic_uv: 0 });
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
        let t = Tweaks { ddr: 924, cpu_uv: 50, logic_uv: 0 };
        assert_eq!(t.describe(), "RAM 924 MHz, CPU -50 mV");
        assert_eq!(Tweaks { ddr: 0, cpu_uv: 0, logic_uv: 0 }.describe(), "RAM 333 MHz, no undervolt");
    }
}
