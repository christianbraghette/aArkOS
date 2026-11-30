// SPDX-License-Identifier: GPL-3.0-or-later
//! Files Home shares with the frontend (contract C2, docs/plan-home-ui.md):
//!
//! - `<home dir>/recents` (read only): `<core>\t<rom path>` per line, the
//!   most recent first, written by the frontend before it starts a game;
//! - `<run dir>/launch` (written, then Home exits): one line,
//!   `game\t<core>\t<rom path>`, or `program\t<path>[\t<arg>...]` (a
//!   plugin's own program, rootfs/frontend);
//! - `<home dir>/home.state`: where Home was (format below).

use std::ffi::OsString;
use std::fs;
use std::io::{self, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};

/// What the frontend runs once Home has exited: games, and plugins' own
/// programs. `retroarch` is written by the system menu daemon (contract
/// C9).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Launch {
    /// `run-core <core> <rom>`
    Game { core: String, rom: PathBuf },
    /// a plugin's program (Request::Run): its absolute path, then its
    /// arguments
    Program(Vec<String>),
}

impl Launch {
    /// The line of /run/r36s/launch, without the newline; None if a field
    /// would break the format (a tab or a newline in it, an empty one)
    pub fn line(&self) -> Option<Vec<u8>> {
        let fields: Vec<&[u8]> = match self {
            Launch::Game { core, rom } => vec![b"game", core.as_bytes(), rom.as_os_str().as_bytes()],
            Launch::Program(argv) if !argv.is_empty() => {
                std::iter::once(&b"program"[..]).chain(argv.iter().map(|a| a.as_bytes())).collect()
            }
            Launch::Program(_) => return None,
        };
        if fields.iter().any(|f| f.is_empty() || f.iter().any(|&b| b == b'\t' || b == b'\n')) {
            return None;
        }
        Some(fields.join(&b'\t'))
    }
}

/// Write `data` to `path` through a temporary file and a rename, so that a
/// reader never sees half a file
fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    fs::rename(&tmp, path)
}

/// Ask the frontend to run `l` (Home exits right after)
pub fn write_launch(run_dir: &Path, l: &Launch) -> io::Result<()> {
    let mut line = l
        .line()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "tab or newline in the path"))?;
    line.push(b'\n');
    write_atomic(&run_dir.join("launch"), &line)
}

/// A line of recents
pub struct Recent {
    pub core: String,
    pub rom: PathBuf,
}

/// The recently played games that are still on the card, the most recent
/// first, without duplicates. Missing file = none.
pub fn read_recents(path: &Path) -> Vec<Recent> {
    let Ok(bytes) = fs::read(path) else { return Vec::new() };
    let mut out: Vec<Recent> = Vec::new();
    for line in bytes.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let Some(tab) = line.iter().position(|&b| b == b'\t') else { continue };
        let (core, rom) = (&line[..tab], &line[tab + 1..]);
        let Ok(core) = std::str::from_utf8(core) else { continue };
        if core.is_empty() || rom.is_empty() {
            continue;
        }
        let rom = PathBuf::from(OsString::from_vec(rom.to_vec()));
        if !rom.is_file() || out.iter().any(|r| r.rom == rom) {
            continue;
        }
        out.push(Recent { core: core.to_string(), rom });
    }
    out
}

/// Where Home was in one of the open lists
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Position {
    /// which list (`crate::lists::ListKey::id`)
    pub key: String,
    /// the selected entry: its index, and its label to find it again if
    /// the list has changed meanwhile
    pub sel: usize,
    pub label: String,
}

// home.state: one line per open list, from the main list inwards, the
// last one is the list on screen:
//
//     <list key>\t<selected index>\t<label of the selected entry>
//
// list keys: "main", "recents", "tools", "system:<folder>",
// "dir:<path of the folder>". Lines starting with '#' are comments. A
// missing or garbled file means "start at the top of the main list".

/// The saved position, empty if there is none (or it does not make sense)
pub fn load_positions(path: &Path) -> Vec<Position> {
    let Ok(text) = fs::read_to_string(path) else { return Vec::new() };
    let mut out = Vec::new();
    for line in text.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut f = line.splitn(3, '\t');
        let (Some(key), Some(sel), Some(label)) = (f.next(), f.next(), f.next()) else {
            return Vec::new();
        };
        let Ok(sel) = sel.parse() else { return Vec::new() };
        out.push(Position { key: key.to_string(), sel, label: label.to_string() });
    }
    out
}

/// Save the position (see the format above)
pub fn save_positions(path: &Path, pos: &[Position]) -> io::Result<()> {
    let mut text = String::from("# aarkos-home position: <list key>\\t<index>\\t<label>, outermost list first\n");
    for p in pos {
        let clean = |s: &str| s.replace(['\t', '\n', '\r'], " ");
        text += &format!("{}\t{}\t{}\n", clean(&p.key), p.sel, clean(&p.label));
    }
    write_atomic(path, text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_lines() {
        let g = Launch::Game { core: "mgba".into(), rom: "/roms/gba/A B.gba".into() };
        assert_eq!(g.line().as_deref(), Some(&b"game\tmgba\t/roms/gba/A B.gba"[..]));
        let bad = Launch::Game { core: "mgba".into(), rom: "/roms/a\tb.gba".into() };
        assert_eq!(bad.line(), None);
        let p = Launch::Program(vec!["/roms/plugins/w/bin/scan".into(), "-a".into()]);
        assert_eq!(p.line().as_deref(), Some(&b"program\t/roms/plugins/w/bin/scan\t-a"[..]));
        assert_eq!(Launch::Program(vec![]).line(), None);
    }
}
