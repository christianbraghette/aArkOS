// SPDX-License-Identifier: GPL-3.0-or-later
//! aArkOS user interface library, shared by the system menu (`r36s-sysmenu`)
//! and the home screen (`aarkos-home`).
//!
//! - [`draw`]: an XRGB8888 [`draw::Canvas`] with rectangles, rounded
//!   rectangles and text;
//! - [`font`]: anti-aliased text with the DejaVu fonts (fontdue);
//! - [`pixelfont`]: RetroArch's RGUI pixel font, and [`pixelfont::Typeface`]
//!   for code that works with either font;
//! - [`palette`]: the aArkOS colours (splash S5 / RetroArch theme M1);
//! - [`input`]: the R36S buttons (gamepad + volume keys) with key repeat;
//! - [`kms`]: the display: own it ([`kms::Output`], DRM master) or borrow
//!   the frame being shown by another program ([`kms::Borrowed`]);
//! - [`status`]: battery, clock, memory, temperature;
//! - [`settings`]: volume, brightness and profile through `r36s-settings`;
//! - [`log`]: syslog and the boot timeline (BOOT:/logs/boot.log);
//! - [`image`]: PNG files (thumbnails, box art) and scaled drawing;
//! - [`bmp`]: screenshots.
//!
//! Everything talks to the kernel directly (ioctl, sysfs): no libdrm, no
//! SDL, so the programs are small static binaries.

pub mod bmp;
pub mod draw;
pub mod font;
pub mod image;
pub mod input;
pub mod kms;
pub mod log;
pub mod palette;
pub mod pixelfont;
mod pixelfont_data;
pub mod settings;
pub mod status;
mod sys;
