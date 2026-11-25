// SPDX-License-Identifier: GPL-3.0-or-later
//! The programs on tty1: pausing them while the menu is open, finding the
//! game, quitting it.

use std::fs::OpenOptions;
use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;

use ui::log;

/// tty_nr of /dev/tty1 in /proc/<pid>/stat (major 4, minor 1)
const TTY1: i32 = 0x0401;
/// RetroArch's stdin (stdin_cmd_enable): the frontend connects it to this FIFO
const RA_CMD: &str = "/run/r36s/retroarch.cmd";

struct Stat {
    state: char,
    tty: i32,
}

fn stat(pid: i32) -> Option<Stat> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // the name may contain spaces and parentheses: fields start after the last ')'
    let rest = &s[s.rfind(')')? + 2..];
    let mut f = rest.split_whitespace();
    let state = f.next()?.chars().next()?;
    f.next()?; // ppid
    let tty = f.nth(2)?.parse().ok()?; // after pgrp, session
    Some(Stat { state, tty })
}

fn comm(pid: i32) -> String {
    std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default().trim_end().to_string()
}

/// Stop everything running on tty1 and wait until it has really stopped
pub fn pause_tty1() -> Vec<i32> {
    // SAFETY: getpid() has no preconditions.
    let me = unsafe { libc::getpid() };
    let mut paused = Vec::new();
    if let Ok(dir) = std::fs::read_dir("/proc") {
        for e in dir.flatten() {
            let Ok(pid) = e.file_name().to_string_lossy().parse::<i32>() else { continue };
            if pid <= 1 || pid == me || stat(pid).map(|s| s.tty) != Some(TTY1) {
                continue;
            }
            // SAFETY: plain kill(2) on a process of tty1.
            if unsafe { libc::kill(pid, libc::SIGSTOP) } == 0 {
                paused.push(pid);
            }
        }
    }
    for _ in 0..30 {
        let running = paused
            .iter()
            .filter(|&&p| stat(p).is_some_and(|s| !matches!(s.state, 'T' | 't' | 'Z' | 'X')))
            .count();
        if running == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // a page flip queued just before the stop lands within a frame
    std::thread::sleep(std::time::Duration::from_millis(40));
    paused
}

pub fn resume(paused: &[i32]) {
    for &pid in paused {
        // SAFETY: plain kill(2).
        unsafe { libc::kill(pid, libc::SIGCONT) };
    }
}

/// A core (a game) is loaded in RetroArch `pid`: one of /usr/lib/libretro's
/// cores is mapped (not the launcher core, which only starts the Tools)
fn core_loaded(pid: i32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/maps")).is_ok_and(|maps| {
        maps.lines().any(|l| {
            l.contains("/usr/lib/libretro/") && l.contains("_libretro.so") && !l.contains("aarkos_launcher")
        })
    })
}

/// The game: RetroArch with a core loaded, among the paused processes
pub fn find_game(paused: &[i32]) -> Vec<i32> {
    paused.iter().copied().filter(|&p| comm(p) == "retroarch" && core_loaded(p)).collect()
}

/// Quit the game but not RetroArch: CLOSE_CONTENT on its stdin command
/// interface, RetroArch goes back to its menu. If that cannot be sent,
/// SIGTERM: RetroArch quits and the frontend starts it again.
pub fn quit_game(game: &[i32]) {
    let sent = OpenOptions::new()
        .write(true)
        .custom_flags(libc::O_NONBLOCK)
        .open(RA_CMD)
        .and_then(|mut f| f.write_all(b"CLOSE_CONTENT\n"));
    if sent.is_err() {
        log::log("sysmenu", &format!("{RA_CMD}: cannot send CLOSE_CONTENT, stopping RetroArch"));
        for &pid in game {
            // SAFETY: plain kill(2).
            unsafe { libc::kill(pid, libc::SIGTERM) };
        }
    }
}
