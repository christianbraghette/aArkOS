// SPDX-License-Identifier: GPL-3.0-or-later
//! Speaker or headphones. The RK817 codec has one output selector, the
//! ALSA control "Playback Mux": HP (HPOL/HPOR) or SPK (the class-D output
//! SPKO). It starts on HP, so with nothing setting it the speaker stays
//! silent.
//!
//! The board's device tree says where its speaker is (`r36s,speaker` at the
//! root): "spk" on the clone and original boards (SPKO), "hp" on the
//! Soysauce (an amplifier on the headphone output). With "spk" the mux
//! follows the headphone jack: SPK without headphones, HP with them; with
//! "hp" it stays on HP. Every change goes to boot.log.

use std::fs;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::Duration;

use ui::input::Jack;
use ui::log;

const STAGE: &str = "audio";
const SPEAKER: &str = "/proc/device-tree/r36s,speaker";

/// Starts the jack watcher in the background
pub fn start() {
    thread::spawn(run);
}

fn speaker_on_hp() -> bool {
    fs::read_to_string(SPEAKER).map(|s| s.trim_end_matches('\0') == "hp").unwrap_or(false)
}

fn set(out: &str, why: &str) {
    let ok = Command::new("amixer")
        .args(["-q", "sset", "Playback Mux", out])
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    log::log(STAGE, &format!("output {out} ({why}){}", if ok { "" } else { ": amixer failed" }));
}

fn run() {
    // the sound card may come up after us
    for _ in 0..60 {
        if Path::new("/proc/asound/card0").exists() {
            break;
        }
        thread::sleep(Duration::from_millis(500));
    }
    if speaker_on_hp() {
        set("HP", "the speaker is on the headphone output");
        return;
    }
    loop {
        let Some(mut jack) = Jack::open() else {
            set("SPK", "no headphone jack device");
            return;
        };
        let mut plugged = jack.inserted();
        set(if plugged { "HP" } else { "SPK" }, if plugged { "headphones in" } else { "no headphones" });
        while let Some(p) = jack.wait() {
            if p != plugged {
                plugged = p;
                set(if p { "HP" } else { "SPK" }, if p { "headphones in" } else { "headphones out" });
            }
        }
        // the device went away (driver reload): open it again
        thread::sleep(Duration::from_secs(1));
    }
}
