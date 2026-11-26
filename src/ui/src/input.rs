// SPDX-License-Identifier: GPL-3.0-or-later
//! The R36S buttons: the merged gamepad of r36s-gamepad ("R36S Gamepad":
//! every button, FN included, and the sticks) and the volume keys, a device
//! of their own: "adc-keys" (a resistor ladder on the SARADC, clone boards)
//! or "volume-keys" (two GPIOs, the other board families).
//!
//! [`Input::next`] returns presses (with key repeat for the d-pad and the
//! volume keys: the hardware has none) and FN releases. FN also works as a
//! modifier: [`Input::fn_held`] and [`Input::fn_used`].
//!
//! The power key (the PMIC's "rk805 pwrkey") is read only by the system
//! menu daemon, after [`Input::open_power`]: a short press arrives as
//! `Press(KEY_POWER)` when it is released, a press held for [`POWER_HOLD_MS`]
//! as `Press(POWER_HELD)` while it is still down.

use std::fs::{self, File, OpenOptions};
use std::io::Read;
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::time::{Duration, Instant};

use crate::sys::{ioc, ioctl, ioctl_int, iow};

pub const GAMEPAD: &str = "R36S Gamepad";
/// Names of the volume keys device, by board family
pub const VOLKEYS: [&str; 2] = ["adc-keys", "volume-keys"];

// Linux input codes
pub const KEY_VOLUMEDOWN: u16 = 114;
pub const KEY_VOLUMEUP: u16 = 115;
pub const KEY_POWER: u16 = 116;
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
/// Not a Linux code (above KEY_MAX): the power key held for POWER_HOLD_MS
pub const POWER_HELD: u16 = 0x3fe;
pub const POWER_HOLD_MS: u64 = 1000;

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
    /// nothing within the timeout (or a signal arrived, or the extra fd of
    /// [`Input::next_or_fd`] is readable)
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
fn evioc_gbit_key(len: usize) -> u64 {
    ioc(2, b'E', 0x20 + EV_KEY as u8, len)
}
const EVIOCGRAB: u64 = iow(b'E', 0x90, std::mem::size_of::<libc::c_int>());

/// The input devices, sorted, opened non-blocking, with their names
fn devices() -> Vec<(String, File)> {
    let Ok(dir) = fs::read_dir("/dev/input") else { return Vec::new() };
    let mut entries: Vec<_> = dir.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    let mut out = Vec::new();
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
            out.push((String::from_utf8_lossy(&buf[..n]).into_owned(), f));
        }
    }
    out
}

/// The input device called `name` (/dev/input/event*), non-blocking
pub fn open_device(name: &str) -> Option<File> {
    devices().into_iter().find(|(n, _)| n == name).map(|(_, f)| f)
}

const EV_SW: u16 = 5;
/// The headphone jack switch (linux/input-event-codes.h)
pub const SW_HEADPHONE_INSERT: u16 = 2;

fn evioc_gsw(len: usize) -> u64 {
    ioc(2, b'E', 0x1b, len)
}
fn evioc_gbit_sw(len: usize) -> u64 {
    ioc(2, b'E', 0x20 + EV_SW as u8, len)
}

fn has_sw(f: &File, code: u16) -> bool {
    let mut bits = [0u8; 4];
    ioctl(f.as_raw_fd(), evioc_gbit_sw(bits.len()), &mut bits).is_ok()
        && bits[code as usize / 8] & (1 << (code % 8)) != 0
}

/// The headphone jack: the input device with SW_HEADPHONE_INSERT (the
/// sound card's "<card> Headphones", from simple-audio-card hp-det-gpios)
pub struct Jack {
    f: File,
}

impl Jack {
    pub fn open() -> Option<Jack> {
        let (_, f) = devices().into_iter().find(|(_, f)| has_sw(f, SW_HEADPHONE_INSERT))?;
        // blocking reads: Jack::wait sleeps until the jack changes
        unsafe { libc::fcntl(f.as_raw_fd(), libc::F_SETFL, 0) };
        Some(Jack { f })
    }

    /// Headphones are plugged in right now
    pub fn inserted(&self) -> bool {
        let mut bits = [0u8; 4];
        ioctl(self.f.as_raw_fd(), evioc_gsw(bits.len()), &mut bits).is_ok()
            && bits[SW_HEADPHONE_INSERT as usize / 8] & (1 << (SW_HEADPHONE_INSERT % 8)) != 0
    }

    /// Waits for the next change of the jack: Some(plugged in), or None when
    /// the device went away
    pub fn wait(&mut self) -> Option<bool> {
        // struct input_event on 64-bit: timeval (16), type, code, value
        let mut ev = [0u8; 24];
        loop {
            self.f.read_exact(&mut ev).ok()?;
            let ty = u16::from_ne_bytes([ev[16], ev[17]]);
            let code = u16::from_ne_bytes([ev[18], ev[19]]);
            let value = i32::from_ne_bytes([ev[20], ev[21], ev[22], ev[23]]);
            if ty == EV_SW && code == SW_HEADPHONE_INSERT {
                return Some(value != 0);
            }
        }
    }
}

fn has_key(f: &File, code: u16) -> bool {
    let mut bits = [0u8; KEY_CNT / 8];
    ioctl(f.as_raw_fd(), evioc_gbit_key(bits.len()), &mut bits).is_ok()
        && bits[code as usize / 8] & (1 << (code % 8)) != 0
}

pub struct Input {
    gamepad: File,
    volkeys: Option<File>,
    /// devices with KEY_POWER (empty until open_power)
    power: Vec<File>,
    power_down: Option<Instant>,
    power_fired: bool,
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
            volkeys: VOLKEYS.iter().find_map(|n| open_device(n)),
            power: Vec::new(),
            power_down: None,
            power_fired: false,
            held: 0,
            next_repeat: Instant::now(),
            fn_down: false,
            fn_used: false,
        })
    }

    /// Also read the power key: every device with KEY_POWER except ours
    /// (like r36s-input powerkey); true if there is one
    pub fn open_power(&mut self) -> bool {
        self.power = devices()
            .into_iter()
            .filter(|(n, f)| n != GAMEPAD && !VOLKEYS.contains(&n.as_str()) && has_key(f, KEY_POWER))
            .map(|(_, f)| f)
            .collect();
        !self.power.is_empty()
    }

    pub fn has_power_key(&self) -> bool {
        !self.power.is_empty()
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
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn drain(&mut self) {
        let mut buf = [0u8; 24 * 16];
        while matches!(self.gamepad.read(&mut buf), Ok(n) if n > 0) {}
        self.held = 0;
    }

    /// Next press, repeat or FN release within `timeout_ms` (-1 = forever)
    pub fn next(&mut self, timeout_ms: i32) -> Event {
        self.next_or_fd(timeout_ms, None)
    }

    /// As [`Input::next`], but also returns Timeout as soon as `extra` is
    /// readable (the daemon's command FIFO)
    pub fn next_or_fd(&mut self, timeout_ms: i32, extra: Option<RawFd>) -> Event {
        let start = Instant::now();
        loop {
            let now = Instant::now();
            let mut wait: i64 = if timeout_ms < 0 {
                -1
            } else {
                timeout_ms as i64 - now.duration_since(start).as_millis() as i64
            };
            let mut deadline = |t: Instant| {
                let r = t.saturating_duration_since(now).as_millis() as i64;
                if wait < 0 || r < wait {
                    wait = r;
                }
            };
            if self.held != 0 {
                deadline(self.next_repeat);
            }
            if let (Some(t0), false) = (self.power_down, self.power_fired) {
                deadline(t0 + Duration::from_millis(POWER_HOLD_MS));
            }
            let timed = timeout_ms >= 0 || self.held != 0 || (self.power_down.is_some() && !self.power_fired);
            if wait < 0 && timed {
                wait = 0;
            }
            let pfd = |fd: RawFd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 };
            let mut fds = vec![
                pfd(self.gamepad.as_raw_fd()),
                pfd(self.volkeys.as_ref().map_or(-1, |f| f.as_raw_fd())),
                pfd(extra.unwrap_or(-1)),
            ];
            fds.extend(self.power.iter().map(|f| pfd(f.as_raw_fd())));
            // SAFETY: fds is a valid array of pollfd (fd -1 is ignored).
            let r = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as _, wait.min(i32::MAX as i64) as i32) };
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
            let power: Vec<RawFd> = self.power.iter().map(|f| f.as_raw_fd()).collect();
            for (i, fd) in power.into_iter().enumerate() {
                match self.read_power(fd) {
                    Ok(Some(ev)) => return ev,
                    Ok(None) => {}
                    // a power key device gone: forget it, the gamepad matters more
                    Err(()) => {
                        self.power.remove(i);
                        break;
                    }
                }
            }
            if fds[2].revents & libc::POLLIN != 0 {
                return Event::Timeout;
            }
            let now = Instant::now();
            if let (Some(t0), false) = (self.power_down, self.power_fired) {
                if now >= t0 + Duration::from_millis(POWER_HOLD_MS) {
                    self.power_fired = true;
                    return Event::Press(POWER_HELD);
                }
            }
            if self.held != 0 && now >= self.next_repeat {
                self.next_repeat = now + Duration::from_millis(REPEAT_RATE_MS as u64);
                return Event::Press(self.held);
            }
            if timeout_ms >= 0 && now.duration_since(start).as_millis() >= timeout_ms as u128 {
                return Event::Timeout;
            }
        }
    }

    /// Read one input_event from `fd`: Ok(None) when there is none
    fn read_one(fd: RawFd) -> Result<Option<libc::input_event>, ()> {
        // SAFETY: input_event is plain data.
        let mut ev: libc::input_event = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::input_event>();
        // SAFETY: reading at most size bytes into a plain-data struct.
        let n = unsafe { libc::read(fd, &mut ev as *mut _ as *mut libc::c_void, size) };
        if n < 0 {
            let e = std::io::Error::last_os_error();
            return if e.raw_os_error() == Some(libc::ENODEV) { Err(()) } else { Ok(None) };
        }
        Ok((n as usize == size).then_some(ev))
    }

    /// Power key events on `fd`: a short press when released, nothing else
    fn read_power(&mut self, fd: RawFd) -> Result<Option<Event>, ()> {
        while let Some(ev) = Self::read_one(fd)? {
            if ev.type_ != EV_KEY || ev.code != KEY_POWER {
                continue;
            }
            match ev.value {
                1 if self.power_down.is_none() => {
                    self.power_down = Some(Instant::now());
                    self.power_fired = false;
                }
                0 if self.power_down.is_some() => {
                    self.power_down = None;
                    if !self.power_fired {
                        return Ok(Some(Event::Press(KEY_POWER)));
                    }
                }
                _ => {}
            }
        }
        Ok(None)
    }

    /// Events waiting on `fd`: the first one that matters, Err if gone
    fn read_events(&mut self, fd: RawFd) -> Result<Option<Event>, ()> {
        while let Some(ev) = Self::read_one(fd)? {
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
                    self.next_repeat = Instant::now() + Duration::from_millis(REPEAT_DELAY_MS as u64);
                    return Ok(Some(Event::Press(ev.code)));
                }
                0 if ev.code == self.held => self.held = 0,
                _ => {}
            }
        }
        Ok(None)
    }
}
