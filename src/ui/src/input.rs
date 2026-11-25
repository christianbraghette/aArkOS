// SPDX-License-Identifier: GPL-3.0-or-later
//! The R36S buttons: the merged gamepad of r36s-gamepad ("R36S Gamepad":
//! every button, FN included, and the sticks) and the volume keys, a device
//! of their own ("adc-keys": a resistor ladder on the SARADC).
//!
//! [`Input::next`] returns presses (with key repeat for the d-pad and the
//! volume keys: the hardware has none) and FN releases. FN also works as a
//! modifier: [`Input::fn_held`] and [`Input::fn_used`].

use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::time::Instant;

use crate::sys::{ioc, ioctl, ioctl_int, iow};

pub const GAMEPAD: &str = "R36S Gamepad";
pub const VOLKEYS: &str = "adc-keys";

// Linux input codes
pub const KEY_VOLUMEDOWN: u16 = 114;
pub const KEY_VOLUMEUP: u16 = 115;
pub const BTN_B: u16 = 304; // BTN_SOUTH
pub const BTN_A: u16 = 305; // BTN_EAST
pub const BTN_X: u16 = 307; // BTN_NORTH
pub const BTN_Y: u16 = 308; // BTN_WEST
pub const BTN_L1: u16 = 310;
pub const BTN_R1: u16 = 311;
pub const BTN_L2: u16 = 312;
pub const BTN_R2: u16 = 313;
pub const BTN_SELECT: u16 = 314;
pub const BTN_START: u16 = 315;
pub const BTN_FN: u16 = 316; // BTN_MODE
pub const BTN_UP: u16 = 544;
pub const BTN_DOWN: u16 = 545;
pub const BTN_LEFT: u16 = 546;
pub const BTN_RIGHT: u16 = 547;

const EV_KEY: u16 = 1;
const REPEAT_DELAY_MS: u128 = 400;
const REPEAT_RATE_MS: u128 = 90;
const KEY_CNT: usize = 0x300;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Event {
    /// a button was pressed (or repeats while held)
    Press(u16),
    /// FN was released
    FnUp,
    /// nothing within the timeout (or a signal arrived)
    Timeout,
    /// a device went away (r36s-gamepad restarted): open them again
    Gone,
}

fn repeats(code: u16) -> bool {
    matches!(
        code,
        BTN_UP | BTN_DOWN | BTN_LEFT | BTN_RIGHT | KEY_VOLUMEUP | KEY_VOLUMEDOWN
    )
}

fn evioc_gname(len: usize) -> u64 {
    ioc(2, b'E', 0x06, len)
}
fn evioc_gkey(len: usize) -> u64 {
    ioc(2, b'E', 0x18, len)
}
const EVIOCGRAB: u64 = iow(b'E', 0x90, std::mem::size_of::<libc::c_int>());

/// The input device called `name` (/dev/input/event*), non-blocking
pub fn open_device(name: &str) -> Option<File> {
    let mut entries: Vec<_> = fs::read_dir("/dev/input").ok()?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        if !e.file_name().to_string_lossy().starts_with("event") {
            continue;
        }
        let Ok(f) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(e.path())
        else {
            continue;
        };
        let mut buf = [0u8; 256];
        if ioctl(f.as_raw_fd(), evioc_gname(buf.len()), &mut buf).is_ok() {
            let n = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            if &buf[..n] == name.as_bytes() {
                return Some(f);
            }
        }
    }
    None
}

pub struct Input {
    gamepad: File,
    volkeys: Option<File>,
    held: u16,
    next_repeat: Instant,
    fn_down: bool,
    fn_used: bool,
}

impl Input {
    /// The gamepad (required) and the volume keys (if present)
    pub fn open() -> Option<Input> {
        Some(Input {
            gamepad: open_device(GAMEPAD)?,
            volkeys: open_device(VOLKEYS),
            held: 0,
            next_repeat: Instant::now(),
            fn_down: false,
            fn_used: false,
        })
    }

    pub fn has_volume_keys(&self) -> bool {
        self.volkeys.is_some()
    }

    /// FN is held right now
    pub fn fn_held(&self) -> bool {
        self.fn_down
    }

    /// Another button was pressed while FN was held (FN used as a modifier)
    pub fn fn_used(&self) -> bool {
        self.fn_used
    }

    /// Take the gamepad for ourselves (on) or give it back (off): while
    /// grabbed, no other program sees its events
    pub fn grab(&self, on: bool) {
        let _ = ioctl_int(self.gamepad.as_raw_fd(), EVIOCGRAB, on as libc::c_ulong);
    }

    /// Wait (up to 3 s) until no button of the gamepad is held, so that
    /// releasing the grab does not hand a half press to the program behind
    pub fn wait_released(&mut self) {
        for _ in 0..300 {
            self.drain();
            let mut keys = [0u8; KEY_CNT / 8];
            if ioctl(self.gamepad.as_raw_fd(), evioc_gkey(keys.len()), &mut keys).is_err() {
                return;
            }
            if keys.iter().all(|&b| b == 0) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn drain(&mut self) {
        let mut buf = [0u8; 24 * 16];
        while matches!(self.gamepad.read(&mut buf), Ok(n) if n > 0) {}
        self.held = 0;
    }

    /// Next press, repeat or FN release within `timeout_ms` (-1 = forever)
    pub fn next(&mut self, timeout_ms: i32) -> Event {
        let start = Instant::now();
        loop {
            let now = Instant::now();
            let mut wait: i64 = if timeout_ms < 0 {
                -1
            } else {
                timeout_ms as i64 - now.duration_since(start).as_millis() as i64
            };
            if self.held != 0 {
                let r = self.next_repeat.saturating_duration_since(now).as_millis() as i64;
                if wait < 0 || r < wait {
                    wait = r;
                }
            }
            if wait < 0 && (timeout_ms >= 0 || self.held != 0) {
                wait = 0;
            }
            let mut pfd = [
                libc::pollfd { fd: self.gamepad.as_raw_fd(), events: libc::POLLIN, revents: 0 },
                libc::pollfd {
                    fd: self.volkeys.as_ref().map_or(-1, |f| f.as_raw_fd()),
                    events: libc::POLLIN,
                    revents: 0,
                },
            ];
            // SAFETY: pfd is a valid array of 2 pollfd (fd -1 is ignored).
            let r = unsafe { libc::poll(pfd.as_mut_ptr(), 2, wait.min(i32::MAX as i64) as i32) };
            if r < 0 {
                let e = std::io::Error::last_os_error();
                return if e.kind() == std::io::ErrorKind::Interrupted { Event::Timeout } else { Event::Gone };
            }
            for fd in [Some(self.gamepad.as_raw_fd()), self.volkeys.as_ref().map(|f| f.as_raw_fd())]
                .into_iter()
                .flatten()
            {
                match self.read_events(fd) {
                    Ok(Some(ev)) => return ev,
                    Ok(None) => {}
                    Err(()) => return Event::Gone,
                }
            }
            let now = Instant::now();
            if self.held != 0 && now >= self.next_repeat {
                self.next_repeat = now + std::time::Duration::from_millis(REPEAT_RATE_MS as u64);
                return Event::Press(self.held);
            }
            if timeout_ms >= 0 && now.duration_since(start).as_millis() >= timeout_ms as u128 {
                return Event::Timeout;
            }
        }
    }

    /// Events waiting on `fd`: the first one that matters, Err if gone
    fn read_events(&mut self, fd: RawFd) -> Result<Option<Event>, ()> {
        loop {
            let mut ev: libc::input_event = unsafe { std::mem::zeroed() };
            let size = std::mem::size_of::<libc::input_event>();
            // SAFETY: reading at most size bytes into a plain-data struct.
            let n = unsafe { libc::read(fd, &mut ev as *mut _ as *mut libc::c_void, size) };
            if n < 0 {
                let e = std::io::Error::last_os_error();
                return if e.raw_os_error() == Some(libc::ENODEV) { Err(()) } else { Ok(None) };
            }
            if n as usize != size {
                return Ok(None);
            }
            if ev.type_ != EV_KEY {
                continue;
            }
            if ev.code == BTN_FN {
                self.fn_down = ev.value != 0;
                match ev.value {
                    1 => self.fn_used = false,
                    0 => return Ok(Some(Event::FnUp)),
                    _ => {}
                }
                continue;
            }
            match ev.value {
                1 => {
                    if self.fn_down {
                        self.fn_used = true;
                    }
                    self.held = if repeats(ev.code) { ev.code } else { 0 };
                    self.next_repeat =
                        Instant::now() + std::time::Duration::from_millis(REPEAT_DELAY_MS as u64);
                    return Ok(Some(Event::Press(ev.code)));
                }
                0 if ev.code == self.held => self.held = 0,
                _ => {}
            }
        }
    }
}
