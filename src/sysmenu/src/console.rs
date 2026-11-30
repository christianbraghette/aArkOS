// SPDX-License-Identifier: GPL-3.0-or-later
//! The kernel console (fbcon, tty1) at power off and reboot.
//!
//! The daemon is the DRM master and shows the splash. When OpenRC stops it,
//! and then kills what is left on tty1, the last DRM file closes and the
//! kernel puts its own framebuffer (/dev/fb0, the fbdev emulation) back on
//! screen, with fbcon drawing tty1 on it: an empty console, until the panel
//! goes off. So, while going down, the splash goes into /dev/fb0 as well,
//! and tty1 is switched to graphics mode (KD_GRAPHICS): fbcon no longer
//! draws on it (no text, no cursor), and what the kernel puts back on
//! screen is the splash.

use std::fs::{File, OpenOptions};
use std::io;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{FileExt, OpenOptionsExt};

use ui::draw::Canvas;
use ui::sys::{ioctl, ioctl_int};

const FBIOGET_VSCREENINFO: u64 = 0x4600;
const FBIOGET_FSCREENINFO: u64 = 0x4602;
const KDSETMODE: u64 = 0x4b3a;
const KD_GRAPHICS: libc::c_ulong = 1;

/// struct fb_var_screeninfo: 40 u32 (linux/fb.h)
const VAR_XRES: usize = 0;
const VAR_YRES: usize = 1;
const VAR_YOFFSET: usize = 5;
const VAR_BPP: usize = 6;
const VAR_RED_OFFSET: usize = 8;
const VAR_GREEN_OFFSET: usize = 11;
const VAR_BLUE_OFFSET: usize = 14;

/// struct fb_fix_screeninfo (linux/fb.h)
#[repr(C)]
struct FixInfo {
    id: [u8; 16],
    smem_start: libc::c_ulong,
    smem_len: u32,
    kind: u32,
    type_aux: u32,
    visual: u32,
    xpanstep: u16,
    ypanstep: u16,
    ywrapstep: u16,
    line_length: u32,
    mmio_start: libc::c_ulong,
    mmio_len: u32,
    accel: u32,
    capabilities: u16,
    reserved: [u16; 2],
}

/// The splash in /dev/fb0 (scaled to its size), tty1 in graphics mode.
/// What failed, if anything, for the log.
pub fn hold_splash(splash: Option<&Canvas>) -> Result<(), String> {
    let fb = write_fb0(splash).map_err(|e| format!("/dev/fb0: {e}"));
    let tty = graphics_tty1().map_err(|e| format!("tty1: {e}"));
    match (fb, tty) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(a), Err(b)) => Err(format!("{a}; {b}")),
        (Err(e), _) | (_, Err(e)) => Err(e),
    }
}

fn write_fb0(splash: Option<&Canvas>) -> io::Result<()> {
    let f = OpenOptions::new().read(true).write(true).open("/dev/fb0")?;
    let mut var = [0u32; 40];
    ioctl(f.as_raw_fd(), FBIOGET_VSCREENINFO, &mut var)?;
    // SAFETY: plain integers and arrays, all-zero is a valid value.
    let mut fix: FixInfo = unsafe { std::mem::zeroed() };
    ioctl(f.as_raw_fd(), FBIOGET_FSCREENINFO, &mut fix)?;
    let (w, h, bpp) = (var[VAR_XRES] as i32, var[VAR_YRES] as i32, var[VAR_BPP]);
    if bpp != 32 {
        return Err(io::Error::other(format!("{bpp} bits per pixel, only 32 is handled")));
    }
    let mut c = Canvas::new(w, h);
    match splash {
        Some(img) => c.blit_scaled(img, 0, 0, w, h),
        None => c.clear(ui::theme::NIGHT),
    }
    write_rows(&f, &c, &var, fix.line_length as usize)
}

/// The canvas (0xRRGGBB) into the visible part of the framebuffer, row by
/// row, with the framebuffer's channel offsets
fn write_rows(f: &File, c: &Canvas, var: &[u32; 40], stride: usize) -> io::Result<()> {
    let (r, g, b) = (var[VAR_RED_OFFSET], var[VAR_GREEN_OFFSET], var[VAR_BLUE_OFFSET]);
    let base = var[VAR_YOFFSET] as u64 * stride as u64;
    let mut row = vec![0u8; c.w as usize * 4];
    for y in 0..c.h as usize {
        for (x, out) in row.chunks_exact_mut(4).enumerate() {
            let p = c.px[y * c.w as usize + x];
            let v = (p >> 16 & 0xff) << r | (p >> 8 & 0xff) << g | (p & 0xff) << b;
            out.copy_from_slice(&v.to_ne_bytes());
        }
        f.write_all_at(&row, base + (y * stride) as u64)?;
    }
    Ok(())
}

fn graphics_tty1() -> io::Result<()> {
    let tty = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY)
        .open("/dev/tty1")?;
    ioctl_int(tty.as_raw_fd(), KDSETMODE, KD_GRAPHICS)
}
