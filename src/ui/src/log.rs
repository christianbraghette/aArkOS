// SPDX-License-Identifier: GPL-3.0-or-later
//! Logging: syslog, and a line in BOOT:/logs/boot.log, the timeline of the
//! boot ("seconds since power on | stage | event", the format of
//! /usr/libexec/r36s/log, which keeps the time Alpine started, since power
//! on, in /run/r36s/t0).

use std::ffi::CString;
use std::io::Write;

use crate::sys::read_num;

/// Log `msg` under `stage` (e.g. "sysmenu", "home")
pub fn log(stage: &str, msg: &str) {
    static OPEN: std::sync::Once = std::sync::Once::new();
    OPEN.call_once(|| {
        if let Ok(ident) = CString::new(format!("aarkos-{stage}")) {
            // SAFETY: openlog keeps the ident pointer for the life of the
            // process: it is leaked on purpose, once.
            unsafe { libc::openlog(ident.into_raw(), 0, libc::LOG_DAEMON) };
        }
    });
    if let Ok(m) = CString::new(msg) {
        // SAFETY: constant format and a valid C string.
        unsafe { libc::syslog(libc::LOG_INFO, c"%s".as_ptr(), m.as_ptr()) };
    }
    let t0: f64 = read_num("/run/r36s/t0").unwrap_or(0.0);
    let up: f64 = read_num("/proc/uptime").unwrap_or(0.0);
    if let Ok(mut f) =
        std::fs::OpenOptions::new().create(true).append(true).open("/boot/logs/boot.log")
    {
        let _ = writeln!(f, "{:9.3}  {:<9}  {}", t0 + up, stage, msg);
    }
}
