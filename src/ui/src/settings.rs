// SPDX-License-Identifier: GPL-3.0-or-later
//! Volume, brightness and performance profile through r36s-settings, which
//! applies them, saves them and restores them at boot.

use std::process::{Command, Stdio};

pub const SETTINGS: &str = "/usr/bin/r36s-settings";
pub const PROFILES: [&str; 3] = ["powersave", "balanced", "performance"];

fn run(args: &[&str]) -> Option<String> {
    let out = Command::new(SETTINGS).args(args).stderr(Stdio::null()).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[derive(Debug, Clone)]
pub struct Values {
    /// percent, None if unknown
    pub volume: Option<i32>,
    pub brightness: Option<i32>,
    /// index in PROFILES
    pub profile: usize,
}

/// Every setting at once ("r36s-settings list")
pub fn list() -> Values {
    let mut v = Values { volume: None, brightness: None, profile: 1 };
    for l in run(&["list"]).unwrap_or_default().lines() {
        match l.split_once('=') {
            Some(("volume", x)) => v.volume = x.parse().ok(),
            Some(("brightness", x)) => v.brightness = x.parse().ok(),
            Some(("profile", x)) => {
                if let Some(i) = PROFILES.iter().position(|p| *p == x) {
                    v.profile = i;
                }
            }
            _ => {}
        }
    }
    v
}

/// Change "volume" or "brightness" by `delta` percent; the new value
pub fn step(key: &str, delta: i32) -> Option<i32> {
    run(&["step", key, &format!("{delta:+}")])?.parse().ok()
}

/// Set a setting; true if it worked
pub fn set(key: &str, value: &str) -> bool {
    run(&["set", key, value]).is_some()
}
