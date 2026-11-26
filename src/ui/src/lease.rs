// SPDX-License-Identifier: GPL-3.0-or-later
//! The DRM lease handed down by `aarkos-lease-run` (contract C11,
//! docs/plan-phase3.md). r36s-sysmenu is the DRM master; a program that
//! wants the display gets a lease (connector + CRTC + primary plane) as an
//! inherited fd whose number is in `AARKOS_DRM_LEASE_FD`. Static programs
//! (Home) can't use the LD_PRELOAD shim, so they take the fd from here.

use std::fs::File;
use std::os::fd::{FromRawFd, RawFd};

/// The environment variable that holds the lease fd number
pub const ENV: &str = "AARKOS_DRM_LEASE_FD";

/// Major device number of DRM nodes (/dev/dri/*)
const DRM_MAJOR: u32 = 226;

/// The lease fd from `AARKOS_DRM_LEASE_FD`, if it is set and is an open DRM
/// device. The variable is removed on the first call, so the fd is owned
/// once: later calls return None. The fd gets FD_CLOEXEC, so programs this
/// one starts don't keep the lease (the screen) alive.
pub fn card_from_env() -> Option<File> {
    let v = std::env::var(ENV).ok()?;
    std::env::remove_var(ENV);
    let fd = parse_fd(&v)?;
    if !is_drm(fd) {
        crate::log::log("lease", &format!("{ENV}={v} is not an open DRM device: ignored"));
        return None;
    }
    // SAFETY: fd is open (fstat succeeded) and nothing else in this process
    // owns it: it was inherited, and the variable is gone now.
    unsafe {
        libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        Some(File::from_raw_fd(fd))
    }
}

/// A non-negative decimal fd number, nothing else
fn parse_fd(v: &str) -> Option<RawFd> {
    if v.is_empty() || !v.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    v.parse::<RawFd>().ok()
}

/// Is `fd` open and a DRM character device?
fn is_drm(fd: RawFd) -> bool {
    // SAFETY: fstat only writes into st.
    let mut st: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd, &mut st) } != 0 {
        return false;
    }
    (st.st_mode & libc::S_IFMT) == libc::S_IFCHR && libc::major(st.st_rdev) == DRM_MAJOR
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::fd::AsRawFd;

    #[test]
    fn parse() {
        assert_eq!(parse_fd("0"), Some(0));
        assert_eq!(parse_fd("7"), Some(7));
        assert_eq!(parse_fd("123"), Some(123));
        for bad in ["", "-1", "+3", " 3", "3 ", "3a", "0x3", "99999999999"] {
            assert_eq!(parse_fd(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn not_drm() {
        let f = File::open("/dev/null").unwrap();
        assert!(!is_drm(f.as_raw_fd()));
        assert!(!is_drm(-1));
    }

    // The only test that touches the variable: tests run in parallel
    #[test]
    fn env_taken_once() {
        let f = File::open("/dev/null").unwrap();
        std::env::set_var(ENV, f.as_raw_fd().to_string());
        assert!(card_from_env().is_none(), "/dev/null is not a DRM device");
        assert!(std::env::var_os(ENV).is_none(), "the variable is removed");
        assert!(card_from_env().is_none());
    }
}
