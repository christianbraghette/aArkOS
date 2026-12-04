// SPDX-License-Identifier: GPL-3.0-or-later
//! Settings › System › Update: the build installed (BOOT:/build.txt) and the
//! newest one dropped in EASYROMS:/updates (the build.txt inside each zip),
//! as rootfs/r36s-update picks it. Installing is a restart: the r36s-update
//! service stages the zip at boot and the firmware moves it into place.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

pub const DIR: &str = "/roms/updates";
const INSTALLED: &str = "/boot/build.txt";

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

pub fn installed() -> Option<Build> {
    Build::parse(&std::fs::read_to_string(INSTALLED).ok()?)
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
