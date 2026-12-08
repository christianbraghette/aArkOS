// SPDX-License-Identifier: GPL-3.0-or-later
//! aArkOS user interface library, shared by the system menu (`r36s-sysmenu`)
//! and the home screen (`aarkos-home`).
//!
//! - [`draw`]: an XRGB8888 [`draw::Canvas`] (optionally with alpha, for
//!   hardware planes) with rectangles and blending;
//! - [`pocket`]: the pocket look (pixel art at 2x, docs/mockups/pocket):
//!   the aArkOS pixel font and icons, parts, pages and their buttons and
//!   sounds, the slots that built-in parts and plugins fill;
//! - [`theme`]: the aArkOS colours, from rootfs/theme/aarkos.theme (also
//!   RetroArch's menu colours);
//! - [`input`]: the R36S buttons (gamepad + volume keys) with key repeat;
//! - [`kms`]: the display: own it ([`kms::Output`], DRM master) or borrow
//!   the frame being shown by another program ([`kms::Borrowed`]);
//! - [`status`]: battery, clock, memory, temperature;
//! - [`settings`]: the system settings: saved, kept in memory, applied;
//! - [`log`]: syslog and the boot timeline (BOOT:/logs/boot.log);
//! - [`image`]: PNG files (thumbnails, box art) and scaled drawing;
//! - [`bmp`]: screenshots.
//!
//! Everything talks to the kernel directly (ioctl, sysfs): no libdrm, no
//! SDL, so the programs are small static binaries.

pub mod bmp;
pub mod draw;
#[cfg(feature = "gui")]
pub mod gui;
pub mod image;
pub mod input;
pub mod kms;
pub mod lease;
pub mod log;
pub mod pocket;
pub mod settings;
pub mod status;
pub mod sys;
pub mod theme;
