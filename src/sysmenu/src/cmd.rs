// SPDX-License-Identifier: GPL-3.0-or-later
//! The daemon's command FIFO (contract C7): /run/r36s/sysmenu.cmd, one
//! command per line ("settings", "power", "set KEY VALUE": a setting, as
//! r36s-settings set sends it while the daemon runs). Opened read-write so that it
//! never reports end of file when a writer goes away.

use std::ffi::CString;
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, RawFd};
use std::os::unix::fs::{FileTypeExt, OpenOptionsExt};

pub const FIFO: &str = "/run/r36s/sysmenu.cmd";

pub struct Fifo {
    f: File,
    buf: Vec<u8>,
}

impl Fifo {
    pub fn open() -> io::Result<Fifo> {
        let path = std::env::var("AARKOS_SYSMENU_CMD").unwrap_or_else(|_| FIFO.to_string());
        if let Some(dir) = std::path::Path::new(&path).parent() {
            std::fs::create_dir_all(dir)?;
        }
        let is_fifo = std::fs::metadata(&path).is_ok_and(|m| m.file_type().is_fifo());
        if !is_fifo {
            let _ = std::fs::remove_file(&path);
            let c = CString::new(path.as_str()).map_err(io::Error::other)?;
            // SAFETY: mkfifo with a valid C string.
            if unsafe { libc::mkfifo(c.as_ptr(), 0o600) } != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        let f = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(&path)?;
        Ok(Fifo { f, buf: Vec::new() })
    }

    pub fn fd(&self) -> RawFd {
        self.f.as_raw_fd()
    }

    /// The next complete line waiting, if any (never blocks)
    pub fn line(&mut self) -> Option<String> {
        let mut tmp = [0u8; 256];
        while let Ok(n) = self.f.read(&mut tmp) {
            if n == 0 {
                break;
            }
            self.buf.extend_from_slice(&tmp[..n]);
        }
        let nl = self.buf.iter().position(|&b| b == b'\n')?;
        let line: Vec<u8> = self.buf.drain(..=nl).collect();
        Some(String::from_utf8_lossy(&line).trim().to_string())
    }
}
