// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings › System › Update: the build running (BOOT:/SYSTEMX.txt of the
//! slot the firmware started, r36s.system=X), the one in the other slot, and
//! the newest one dropped in EASYROMS:/updates (the build.txt inside each
//! zip), as rootfs/r36s-update picks it. Installing is a restart: the
//! r36s-update service writes the zip to the other slot at boot and starts
//! it on trial (docs/plan-ab-slots.md).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const DIR: &str = "/roms/updates";

/// A build: its id and its date ("2026-12-04 15:30 UTC")
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Build {
    pub id: String,
    pub date: String,
}

impl Build {
    fn parse(text: &str) -> Option<Build> {
        let field = |k: &str| {
            text.lines()
                .find_map(|l| l.trim_end_matches('\r').strip_prefix(k).map(|v| v.trim().to_string()))
        };
        Some(Build { id: field("id=")?, date: field("date=").unwrap_or_default() })
    }

    /// "471db32b, 2026-12-04 15:30"
    pub fn short(&self) -> String {
        let id = &self.id[..self.id.len().min(8)];
        let date = self.date.trim_end_matches(" UTC");
        if date.is_empty() {
            id.to_string()
        } else {
            format!("{id}, {date}")
        }
    }
}

/// The slot running: r36s.system= on the command line (A or B)
pub fn slot() -> Option<char> {
    let cmdline = std::fs::read_to_string("/proc/cmdline").ok()?;
    cmdline.split_whitespace().find_map(|o| o.strip_prefix("r36s.system=")).and_then(|s| s.chars().next())
}

fn other(slot: char) -> char {
    if slot == 'A' {
        'B'
    } else {
        'A'
    }
}

fn slot_build(slot: char) -> Option<Build> {
    Build::parse(&std::fs::read_to_string(format!("/boot/SYSTEM{slot}.txt")).ok()?)
}

/// The build running
pub fn installed() -> Option<Build> {
    slot_build(slot()?)
}

/// The build in the other slot (the system before the last update) and
/// whether U-Boot came back from it at this start (it did not reach Home)
pub fn previous() -> Option<(char, Build, bool)> {
    let o = other(slot()?);
    let rollback = std::fs::read("/proc/device-tree/chosen/aarkos,rollback")
        .is_ok_and(|v| v.first() == Some(&(o as u8)));
    Some((o, slot_build(o)?, rollback))
}

/// The build.txt of a zip (busybox unzip, as rootfs/r36s-update)
fn zip_build(z: &Path) -> Option<Build> {
    let out = Command::new("unzip").arg("-p").arg(z).arg("build.txt").stderr(Stdio::null()).output().ok()?;
    Build::parse(&String::from_utf8_lossy(&out.stdout))
}

/// The newest aArkOS build among the zips in DIR
pub fn found() -> Option<(PathBuf, Build)> {
    let mut zips: Vec<PathBuf> = std::fs::read_dir(DIR)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("zip")))
        .collect();
    zips.sort();
    zips.into_iter().filter_map(|z| zip_build(&z).map(|b| (z, b))).max_by(|a, b| a.1.date.cmp(&b.1.date))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_txt() {
        let b = Build::parse("id=471db32b9684\r\ndate=2026-12-04 15:30 UTC\r\nabcd  rootfs.squashfs\n").unwrap();
        assert_eq!(b, Build { id: "471db32b9684".into(), date: "2026-12-04 15:30 UTC".into() });
        assert_eq!(b.short(), "471db32b, 2026-12-04 15:30");
        assert_eq!(Build::parse("date=x\n"), None);
    }
}
