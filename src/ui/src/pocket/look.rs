// SPDX-License-Identifier: GPL-3.0-or-later
//! The look of each system: its icon and the colour that tints the
//! information panel while it is selected (like the channels of a handheld
//! menu). By ROM folder (rootfs/systems.list); one icon serves a family
//! (sfc, satellaview... are drawn as the SNES pad).

/// The places of Home that are not systems
pub const RECENT: (&str, u32) = ("recent", 0x8c2840);
pub const FAVOURITES: (&str, u32) = ("favourites", 0x96285a);
pub const TOOLS: (&str, u32) = ("tools", 0x8c3c1e);
/// A system without its own look
pub const OTHER: (&str, u32) = ("cart", 0x4a3c8c);

/// (icon name, accent) of the ROM folder `folder`
pub fn system(folder: &str) -> (&'static str, u32) {
    match folder {
        "gba" => ("gba", 0x5a3cb4),
        "gb" | "sgb" | "gameandwatch" | "pokemonmini" => ("gb", 0x3c7034),
        "gbc" => ("gbc", 0x7a32a0),
        "snes" | "sfc" | "satellaview" | "sufami" | "snesmsu1" | "snes-hacks" => ("snes", 0x4a4a96),
        "nes" | "famicom" | "fds" => ("nes", 0x8c2832),
        "megadrive" | "genesis" | "msumd" | "segacd" | "sega32x" | "mastersystem" | "gamegear" | "sg-1000"
        | "pico" => ("megadrive", 0x3c3c5a),
        "psx" => ("psx", 0x2a4a8c),
        "arcade" | "cps1" | "cps2" | "cps3" | "neogeo" | "atomiswave" | "naomi" => ("arcade", 0x82287a),
        "tools" => TOOLS,
        _ => OTHER,
    }
}
