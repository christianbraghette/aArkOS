// SPDX-License-Identifier: GPL-3.0-or-later
//! Phase 1 colour names, mapped onto [`crate::theme`] so the Phase 1 screens
//! build until they are redrawn with [`crate::widgets`]. Removed at the end
//! of Phase 2: new code uses `ui::theme`.

use crate::theme::*;

pub const PANEL: u32 = NIGHT;
pub const BORDER: u32 = PURPLE;
pub const RULE: u32 = LAKE;
pub const TEXT: u32 = SNOW;
pub const DIM: u32 = LAVENDER;
pub const TITLE: u32 = PEACH;
pub const ACCENT: u32 = PINK;
pub const SEL: u32 = INDIGO;
pub const TRACK: u32 = LAKE;
pub const WARN: u32 = GOLD;
pub const BAD: u32 = SUNSET;
