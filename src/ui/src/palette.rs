// SPDX-License-Identifier: GPL-3.0-or-later
//! aArkOS colours (0xRRGGBB): the night sky, Monte Rosa snow, neon pink and
//! cyan of the boot splash (S5) and of the RetroArch theme (M1,
//! rootfs/rgui/aarkos.cfg).

/// Panel background (night sky, dark)
pub const PANEL: u32 = 0x0a1432;
/// Panel border (neon blue)
pub const BORDER: u32 = 0x3c78ff;
/// Lines inside the panel
pub const RULE: u32 = 0x281e64;
/// Normal text (snow)
pub const TEXT: u32 = 0xfae6fa;
/// Secondary text
pub const DIM: u32 = 0x9a8cc8;
/// Titles (cyan)
pub const TITLE: u32 = 0x78ffff;
/// Highlight of the selected entry, sliders (neon pink)
pub const ACCENT: u32 = 0xff96dc;
/// Background of the selected row (night sky, light)
pub const SEL: u32 = 0x281e64;
/// Slider track
pub const TRACK: u32 = 0x1e2a5a;
/// Confirmation requests
pub const WARN: u32 = 0xffc864;
/// Errors, low battery
pub const BAD: u32 = 0xff5a6e;
