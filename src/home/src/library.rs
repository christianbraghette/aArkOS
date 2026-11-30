// SPDX-License-Identifier: GPL-3.0-or-later
//! The games on the card: the systems of systems.list, the games of a
//! folder (filtered by extension, multi-disc playlists folded), natural
//! sorting.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// How deep a system folder is searched for games
const MAX_DEPTH: usize = 6;
/// .m3u and .cue files larger than this are not read (not real playlists)
const MAX_LIST_FILE: u64 = 64 * 1024;

/// A line of systems.list:
/// `folder|playlist name|database|extensions|core`
pub struct System {
    /// folder on the games card (/roms/<folder>)
    pub folder: String,
    /// e.g. "Nintendo - Game Boy Advance"
    pub name: String,
    /// lower case, without the dot
    pub exts: Vec<String>,
    /// RetroArch core (/usr/lib/libretro/<core>_libretro.so)
    pub core: String,
}

impl System {
    /// The name without the maker: "Game Boy Advance"; the few long ones
    /// shortened to fit the screen
    pub fn short_name(&self) -> &str {
        match self.name.split_once(" - ").map_or(self.name.as_str(), |(_, s)| s) {
            "Super Nintendo Entertainment System" => "Super Nintendo",
            "Nintendo Entertainment System" => "NES",
            "Family Computer Disk System" => "Famicom Disk System",
            "Master System - Mark III" => "Master System",
            s => s,
        }
    }

    /// `path` has one of the extensions of the system
    pub fn accepts(&self, path: &Path) -> bool {
        ext_lower(path).is_some_and(|e| self.exts.iter().any(|x| *x == e))
    }

    fn accepts_ext(&self, ext: &str) -> bool {
        self.exts.iter().any(|x| x == ext)
    }
}

/// Read systems.list; lines that do not make sense are skipped
pub fn load_systems(path: &Path) -> io::Result<Vec<System>> {
    let text = fs::read_to_string(path)?;
    let mut out = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split('|').map(str::trim).collect();
        if f.len() != 5 {
            continue;
        }
        let (folder, name, exts, core) = (f[0], f[1], f[3], f[4]);
        if folder.is_empty() || folder.contains('/') || folder.starts_with('.') || core.is_empty() {
            continue;
        }
        let exts: Vec<String> = exts.split_whitespace().map(str::to_ascii_lowercase).collect();
        if exts.is_empty() {
            continue;
        }
        out.push(System {
            folder: folder.to_string(),
            name: if name.is_empty() { folder.to_string() } else { name.to_string() },
            exts,
            core: core.to_string(),
        });
    }
    Ok(out)
}

/// The extension of `path` in lower case
pub fn ext_lower(path: &Path) -> Option<String> {
    path.extension().and_then(OsStr::to_str).map(str::to_ascii_lowercase)
}

/// Dot files: hidden folders, and the "._name" files macOS leaves on FAT
fn hidden(name: &OsStr) -> bool {
    name.as_bytes().first() == Some(&b'.')
}

/// Follows symbolic links (there are none on FAT, but a PC test tree may
/// have them)
fn is_dir(e: &fs::DirEntry) -> bool {
    match e.file_type() {
        Ok(t) if t.is_symlink() => e.path().is_dir(),
        Ok(t) => t.is_dir(),
        Err(_) => false,
    }
}

fn is_file(e: &fs::DirEntry) -> bool {
    match e.file_type() {
        Ok(t) if t.is_symlink() => e.path().is_file(),
        Ok(t) => t.is_file(),
        Err(_) => false,
    }
}

/// The games of `sys` in `dir` and its folders (up to MAX_DEPTH), counted
/// as the lists show them (a playlist counts once)
pub fn count_games(dir: &Path, sys: &System) -> usize {
    count_games_at(dir, sys, 0)
}

fn count_games_at(dir: &Path, sys: &System, depth: usize) -> usize {
    let l = list_dir(dir, sys);
    let below: usize = if depth < MAX_DEPTH {
        l.dirs.iter().map(|d| count_games_at(d, sys, depth + 1)).sum()
    } else {
        0
    };
    l.games.len() + below
}

/// `dir` or one of its folders (up to MAX_DEPTH) has a game of `sys`
fn has_games_at(dir: &Path, sys: &System, depth: usize) -> bool {
    let Ok(rd) = fs::read_dir(dir) else { return false };
    let mut dirs = Vec::new();
    for e in rd.flatten() {
        if hidden(&e.file_name()) {
            continue;
        }
        if is_file(&e) && sys.accepts(&e.path()) {
            return true;
        }
        if depth < MAX_DEPTH && is_dir(&e) {
            dirs.push(e.path());
        }
    }
    // files first: most folders answer without going deeper
    dirs.iter().any(|d| has_games_at(d, sys, depth + 1))
}

/// What a folder of a system shows
pub struct Listing {
    /// folders that have games, sorted
    pub dirs: Vec<PathBuf>,
    /// games, sorted; the files of a multi-disc playlist (.m3u) or of a
    /// .cue sheet are left out, the playlist / sheet stands for them
    pub games: Vec<PathBuf>,
}

/// The folders and games of `dir`
pub fn list_dir(dir: &Path, sys: &System) -> Listing {
    let mut dirs = Vec::new();
    let mut games = Vec::new();
    if let Ok(rd) = fs::read_dir(dir) {
        for e in rd.flatten() {
            if hidden(&e.file_name()) {
                continue;
            }
            let path = e.path();
            if is_dir(&e) {
                if has_games_at(&path, sys, 1) {
                    dirs.push(path);
                }
            } else if is_file(&e) && sys.accepts(&path) {
                games.push(path);
            }
        }
    }

    // files referenced by the playlists and cue sheets of this folder
    let mut referenced: HashSet<Vec<u8>> = HashSet::new();
    for g in &games {
        let refs = match ext_lower(g).as_deref() {
            Some("m3u") if sys.accepts_ext("m3u") => m3u_entries(g),
            Some("cue") => cue_files(g),
            _ => continue,
        };
        for r in refs {
            let r = Path::new(r.strip_prefix("./").unwrap_or(&r));
            // only files of this folder can be hidden from it
            if r.parent().is_some_and(|p| p.as_os_str().is_empty()) {
                if let Some(name) = r.file_name() {
                    referenced.insert(name.as_bytes().to_ascii_lowercase());
                }
            }
        }
    }
    if !referenced.is_empty() {
        games.retain(|g| {
            g.file_name().is_none_or(|n| !referenced.contains(&n.as_bytes().to_ascii_lowercase()))
        });
    }

    dirs.sort_by(|a, b| natural_cmp(&dir_label(a), &dir_label(b)));
    games.sort_by(|a, b| natural_cmp(&game_label(a), &game_label(b)).then_with(|| a.cmp(b)));
    Listing { dirs, games }
}

/// A small text file (playlist, cue sheet), None if too large or unreadable
fn read_small(path: &Path) -> Option<String> {
    let len = fs::metadata(path).ok()?.len();
    if len > MAX_LIST_FILE {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The files listed by an .m3u playlist (one per line, # = comment)
fn m3u_entries(path: &Path) -> Vec<String> {
    let Some(text) = read_small(path) else { return Vec::new() };
    text.lines()
        .map(|l| l.trim_start_matches('\u{feff}').trim())
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        // "file|label" is a label extension some cores accept
        .map(|l| l.split('|').next().unwrap_or(l).trim().replace('\\', "/"))
        .collect()
}

/// The data files of a .cue sheet: `FILE "name.bin" BINARY`
fn cue_files(path: &Path) -> Vec<String> {
    let Some(text) = read_small(path) else { return Vec::new() };
    let mut out = Vec::new();
    for l in text.lines() {
        let l = l.trim_start_matches('\u{feff}').trim();
        let Some(head) = l.get(..5) else { continue };
        if !head.eq_ignore_ascii_case("FILE ") {
            continue;
        }
        let rest = l[5..].trim_start();
        let name = if let Some(q) = rest.strip_prefix('"') {
            q.split('"').next().unwrap_or("")
        } else {
            rest.split_whitespace().next().unwrap_or("")
        };
        if !name.is_empty() {
            out.push(name.replace('\\', "/"));
        }
    }
    out
}

/// What the list shows for a game: the file name without its extension
pub fn game_label(path: &Path) -> String {
    path.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned())
}

/// What the list shows for a folder: its name
pub fn dir_label(path: &Path) -> String {
    path.file_name().map_or_else(String::new, |s| s.to_string_lossy().into_owned())
}

/// The automatic save state RetroArch keeps next to the game
/// (`<rom without extension>.state.auto`, docs/retroarch-notes.md "Slots")
pub fn has_resume(rom: &Path) -> bool {
    rom.with_extension("state.auto").is_file()
}

/// Order for people: case-insensitive, numbers by value ("Disc 2" before
/// "Disc 10")
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let na = take_digits(&mut a);
                let nb = take_digits(&mut b);
                let (ta, tb) = (na.trim_start_matches('0'), nb.trim_start_matches('0'));
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                let ord = x.to_lowercase().cmp(y.to_lowercase());
                if ord != Ordering::Equal {
                    return ord;
                }
                a.next();
                b.next();
            }
        }
    }
}

fn take_digits(it: &mut std::iter::Peekable<std::str::Chars>) -> String {
    let mut s = String::new();
    while let Some(c) = it.peek().copied().filter(char::is_ascii_digit) {
        s.push(c);
        it.next();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn natural() {
        let mut v = vec!["Disc 10", "disc 2", "Disc 1", "abc", "Zelda", "007"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["007", "abc", "Disc 1", "disc 2", "Disc 10", "Zelda"]);
    }
}
