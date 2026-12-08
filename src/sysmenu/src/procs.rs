// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Christian Braghette
//! The programs on tty1: pausing them while the menu is open, finding the
//! game (RetroArch with a core loaded), watching it quit.

use std::time::{Duration, Instant};

/// tty_nr of /dev/tty1 in /proc/<pid>/stat (major 4, minor 1)
const TTY1: i32 = 0x0401;

struct Stat {
    state: char,
    tty: i32,
    /// start time after boot, in clock ticks: tells a pid apart from a later
    /// process that reuses it
    start: u64,
}

fn stat(pid: i32) -> Option<Stat> {
    let s = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // the name may contain spaces and parentheses: fields start after the last ')'
    let rest = s.get(s.rfind(')')? + 2..)?;
    let f: Vec<&str> = rest.split_whitespace().collect();
    // f[0] is field 3 (state) of proc(5): tty_nr is field 7, starttime 22
    Some(Stat {
        state: f.first()?.chars().next()?,
        tty: f.get(4)?.parse().ok()?,
        start: f.get(19)?.parse().ok()?,
    })
}

fn comm(pid: i32) -> String {
    std::fs::read_to_string(format!("/proc/{pid}/comm")).unwrap_or_default().trim_end().to_string()
}

/// Stop everything running on tty1 and wait until it has really stopped;
/// `settle`: also wait for a page flip queued just before the stop (the
/// frame about to be borrowed must be the last one)
pub fn pause_tty1(settle: bool) -> Vec<i32> {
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
        std::thread::sleep(Duration::from_millis(10));
    }
    // a page flip queued just before the stop lands within a frame
    if settle {
        std::thread::sleep(Duration::from_millis(40));
    }
    paused
}

/// Continue the processes stopped by pause_tty1()
pub fn resume_tty1(paused: &[i32]) {
    for &pid in paused {
        // SAFETY: plain kill(2).
        unsafe { libc::kill(pid, libc::SIGCONT) };
    }
}

/// A core (a game) is loaded in RetroArch `pid`: one of /usr/lib/libretro's
/// cores is mapped. RetroArch started without content ("Advanced" from
/// Home) has none mapped: no game then.
fn core_loaded(pid: i32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/maps")).is_ok_and(|maps| {
        // the 6th field of a line is the mapped file
        maps.lines().filter_map(|l| l.split_whitespace().nth(5)).any(|path| {
            path.starts_with("/usr/lib/libretro/") && path.ends_with("_libretro.so")
        })
    })
}

/// A process, told apart from a later one with the same pid
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Proc {
    pub pid: i32,
    pub start: u64,
}

impl Proc {
    /// Still there (not gone, not a zombie, not a new process on the same pid)
    pub fn alive(self) -> bool {
        stat(self.pid).is_some_and(|s| s.start == self.start && !matches!(s.state, 'Z' | 'X'))
    }

    /// Wait until the process is gone; false on timeout
    pub fn wait_exit(self, timeout: Duration) -> bool {
        let t0 = Instant::now();
        while self.alive() {
            if t0.elapsed() >= timeout {
                return false;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        true
    }

    pub fn signal(self, sig: libc::c_int) {
        if self.alive() {
            // SAFETY: plain kill(2) on a process we just checked.
            unsafe { libc::kill(self.pid, sig) };
        }
    }

    /// Its threads as "name(tid) state wchan", then each one's kernel stack
    /// (where a thread in state D waits), for the log of a process that does
    /// not answer
    pub fn threads(self) -> Vec<String> {
        let mut out = Vec::new();
        let Ok(dir) = std::fs::read_dir(format!("/proc/{}/task", self.pid)) else { return out };
        let mut tids: Vec<i32> = dir.flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect();
        tids.sort_unstable();
        for tid in tids {
            let t = format!("/proc/{}/task/{tid}", self.pid);
            let read = |f: &str| std::fs::read_to_string(format!("{t}/{f}")).unwrap_or_default();
            let stat = read("stat");
            let state = stat.rsplit_once(") ").and_then(|(_, r)| r.split(' ').next()).unwrap_or("?").to_string();
            let stack = read("stack");
            let stack: Vec<&str> = stack
                .lines()
                // "[<0>] function+0x1c/0x40" -> "function"
                .filter_map(|l| l.split("] ").nth(1)?.split('+').next())
                .collect();
            out.push(format!(
                "{}({tid}) {state} {}{}",
                read("comm").trim(),
                read("wchan").trim(),
                if stack.is_empty() { String::new() } else { format!(" [{}]", stack.join(" < ")) }
            ));
        }
        out
    }

    /// Its command line, one string per argument
    pub fn cmdline(self) -> Vec<String> {
        std::fs::read(format!("/proc/{}/cmdline", self.pid))
            .unwrap_or_default()
            .split(|&b| b == 0)
            .filter(|a| !a.is_empty())
            .map(|a| String::from_utf8_lossy(a).into_owned())
            .collect()
    }
}

/// `pid` is RetroArch with a core loaded (a game, not its menu alone)
pub fn is_game(pid: i32) -> bool {
    comm(pid) == "retroarch" && core_loaded(pid)
}

/// The game: RetroArch with a core loaded, among the paused processes
pub fn find_game(paused: &[i32]) -> Option<Proc> {
    paused
        .iter()
        .copied()
        .filter(|&p| comm(p) == "retroarch" && core_loaded(p))
        .find_map(|pid| stat(pid).map(|s| Proc { pid, start: s.start }))
}

/// Processes called `name` (/proc/<pid>/comm)
pub fn find_by_comm(name: &str) -> Vec<i32> {
    let Ok(dir) = std::fs::read_dir("/proc") else { return Vec::new() };
    dir.flatten()
        .filter_map(|e| e.file_name().to_string_lossy().parse::<i32>().ok())
        .filter(|&pid| comm(pid) == name)
        .collect()
}

/// Make the home screen (Pegasus, pegasus-fe) exit so that the frontend
/// runs the launch line (C9): SIGTERM. True if it ran.
pub fn hand_over_home() -> bool {
    signal_all("pegasus-fe", libc::SIGTERM)
}

fn signal_all(comm: &str, sig: libc::c_int) -> bool {
    let pids = find_by_comm(comm);
    for &pid in &pids {
        // SAFETY: plain kill(2).
        unsafe { libc::kill(pid, sig) };
    }
    !pids.is_empty()
}
