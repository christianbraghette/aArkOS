// SPDX-License-Identifier: GPL-3.0-or-later
//! The sounds of the menus: short pulse-wave blips (GBA style), made here
//! at start-up, no files. [`super::page::Ui`] plays them by itself for what
//! a button did, so every page (a plugin's too) sounds the same:
//!
//!   Move    the cursor moved
//!   Select  A on something (an action, a page that opens)
//!   Back    a screen closed
//!   Change  a switch, a choice or a level changed
//!   Error   something went wrong (a SUNSET toast)
//!   Launch  a game starts
//!
//! Playing: the samples go to `aplay` (alsa-utils) on its stdin, so they
//! pass through the dmix of /etc/asound.conf and mix with RetroArch. One
//! short process per sound, started by a button press: nothing runs and
//! the sound card is closed while nobody touches the buttons.
//! AARKOS_SOUND=off (tests, previews) makes it silent.

use std::io::Write;
use std::process::{Command, Stdio};

const RATE: u32 = 44100;
/// Loudness of the blips (of full scale)
const LOUD: f32 = 0.16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Move,
    Select,
    Back,
    Change,
    Error,
    Launch,
}

const ALL: [Sound; 6] = [Sound::Move, Sound::Select, Sound::Back, Sound::Change, Sound::Error, Sound::Launch];

/// Notes of a sound: (frequency Hz, milliseconds, pulse duty)
fn notes(s: Sound) -> &'static [(f32, u32, f32)] {
    match s {
        Sound::Move => &[(1318.5, 22, 0.25)],
        Sound::Select => &[(987.8, 35, 0.25), (1479.98, 55, 0.25)],
        Sound::Back => &[(1479.98, 35, 0.25), (987.8, 55, 0.25)],
        Sound::Change => &[(1760.0, 16, 0.125)],
        Sound::Error => &[(196.0, 70, 0.5), (164.8, 110, 0.5)],
        Sound::Launch => &[(523.25, 50, 0.25), (659.25, 50, 0.25), (783.99, 50, 0.25), (1046.5, 120, 0.25)],
    }
}

/// The samples of a sound: 16-bit little-endian stereo at RATE
pub fn synth(s: Sound) -> Vec<u8> {
    let mut out = Vec::new();
    for &(f, ms, duty) in notes(s) {
        let n = RATE * ms / 1000;
        let period = RATE as f32 / f;
        for i in 0..n {
            let phase = (i as f32 % period) / period;
            let v = if phase < duty { 1.0 } else { -1.0 };
            // short attack, linear decay: a blip, not a beep
            let t = i as f32 / n as f32;
            let env = (i as f32 / 60.0).min(1.0) * (1.0 - t).powf(1.5);
            let x = (v * env * LOUD * i16::MAX as f32) as i16;
            for _ in 0..2 {
                out.extend_from_slice(&x.to_le_bytes());
            }
        }
    }
    // a little silence so dmix doesn't cut the tail
    out.resize(out.len() + (RATE / 50 * 4) as usize, 0);
    out
}

pub struct Sounds {
    pub on: bool,
    samples: Vec<Vec<u8>>,
}

impl Sounds {
    /// `on`: the "Menu sounds" setting
    pub fn new(on: bool) -> Sounds {
        let off = std::env::var("AARKOS_SOUND").is_ok_and(|v| v == "off");
        Sounds { on: on && !off, samples: ALL.iter().map(|s| synth(*s)).collect() }
    }

    fn data(&self, s: Sound) -> Vec<u8> {
        self.samples[ALL.iter().position(|x| *x == s).unwrap()].clone()
    }

    /// Play `s` without waiting for it
    pub fn play(&self, s: Sound) {
        if !self.on {
            return;
        }
        let data = self.data(s);
        std::thread::spawn(move || {
            if let Some(mut ch) = aplay(&data) {
                let _ = ch.wait();
            }
        });
    }

    /// Play `s` from a program about to exit (a game launch): the samples
    /// are handed to aplay before returning, it plays them on its own
    pub fn play_detached(&self, s: Sound) {
        if self.on {
            aplay(&self.data(s));
        }
    }
}

/// aplay with `data` written to its stdin (closed after): the child, to
/// wait for
fn aplay(data: &[u8]) -> Option<std::process::Child> {
    let mut ch = Command::new("aplay")
        .args(["-q", "-t", "raw", "-f", "S16_LE", "-c", "2", "-r", "44100", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    if let Some(mut stdin) = ch.stdin.take() {
        let _ = stdin.write_all(data);
    }
    Some(ch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blips_are_short_and_quiet() {
        for s in ALL {
            let d = synth(s);
            let secs = d.len() as f32 / (RATE * 4) as f32;
            assert!(secs < 0.35, "{s:?}: {secs} s");
            let peak = d.chunks(2).map(|b| i16::from_le_bytes([b[0], b[1]]).unsigned_abs()).max().unwrap();
            assert!(peak as f32 <= LOUD * i16::MAX as f32 + 1.0);
        }
    }
}
