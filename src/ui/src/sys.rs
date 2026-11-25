// SPDX-License-Identifier: GPL-3.0-or-later
//! Small helpers around the kernel interfaces: ioctl numbers and wrappers,
//! reading small files.

use std::io;
use std::os::fd::RawFd;

// asm-generic ioctl encoding (arm64, x86): nr 0-7, type 8-15, size 16-29,
// direction 30-31
const IOC_WRITE: u64 = 1;
const IOC_READ: u64 = 2;

pub const fn ioc(dir: u64, ty: u8, nr: u8, size: usize) -> u64 {
    (dir << 30) | ((size as u64) << 16) | ((ty as u64) << 8) | nr as u64
}
pub const fn iow(ty: u8, nr: u8, size: usize) -> u64 {
    ioc(IOC_WRITE, ty, nr, size)
}
pub const fn iowr(ty: u8, nr: u8, size: usize) -> u64 {
    ioc(IOC_READ | IOC_WRITE, ty, nr, size)
}

/// ioctl with a pointer argument
pub fn ioctl<T>(fd: RawFd, req: u64, arg: &mut T) -> io::Result<()> {
    // SAFETY: the request numbers are built from the size of T, so the
    // kernel reads and writes at most size_of::<T>() bytes of *arg.
    let r = unsafe { libc::ioctl(fd, req as _, arg as *mut T) };
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// ioctl with an integer argument
pub fn ioctl_int(fd: RawFd, req: u64, arg: libc::c_ulong) -> io::Result<()> {
    // SAFETY: integer argument, no memory is passed to the kernel.
    let r = unsafe { libc::ioctl(fd, req as _, arg) };
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Content of a small text file without the trailing newline/spaces
pub fn read_trim(path: &str) -> Option<String> {
    let s = std::fs::read_to_string(path).ok()?;
    Some(s.trim_end().to_string())
}

/// First number in a small file
pub fn read_num<T: std::str::FromStr>(path: &str) -> Option<T> {
    read_trim(path)?.split_whitespace().next()?.parse().ok()
}
