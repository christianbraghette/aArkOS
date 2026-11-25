// SPDX-License-Identifier: GPL-3.0-or-later
//! Talking to the RetroArch running the game (plan contract C3, see
//! docs/retroarch-notes.md): its stdin command interface, the save state
//! slot it is on, the files of its save states.
//!
//! RetroArch reads its stdin (the FIFO below, held open by the frontend)
//! once per frame and treats each known line as a hotkey pressed for that
//! frame. So:
//! - commands are only written while RetroArch runs (after SIGCONT): lines
//!   written while it is stopped are all read in one poll and identical
//!   ones merge into one press;
//! - one line per write(2), never more than one command in it;
//! - a repeated command waits [`GAP`] for the previous one to be seen.

use std::ffi::OsString;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::procs::Proc;

/// RetroArch's stdin (stdin_cmd_enable): the frontend connects it to this FIFO
pub const FIFO: &str = "/run/r36s/retroarch.cmd";
/// Time between two commands: at least two frames, also for slow cores
pub const GAP: Duration = Duration::from_millis(100);
/// How long a quitting RetroArch gets to write its auto save state and exit
pub const QUIT_TIMEOUT: Duration = Duration::from_secs(10);
/// Save state slots offered by the menu: 0..SLOTS-1
pub const SLOTS: i32 = 4;
/// The automatic save state (written when RetroArch quits, loaded when the
/// game starts), offered by the menu as "Resume"
pub const AUTO: i32 = -1;

/// Write one command line to RetroArch's stdin (non-blocking, one write)
pub fn send(cmd: &str) -> io::Result<()> {
    let line = format!("{cmd}\n");
    let mut f = OpenOptions::new().write(true).custom_flags(libc::O_NONBLOCK).open(FIFO)?;
    let n = f.write(line.as_bytes())?;
    if n != line.len() {
        return Err(io::Error::new(io::ErrorKind::WriteZero, format!("short write ({n} bytes)")));
    }
    Ok(())
}

/// The running game, from RetroArch's command line
/// (`retroarch [options] -L <core> <rom>`: run-core passes the ROM last)
pub struct Game {
    pub proc: Proc,
    /// /usr/lib/libretro/<core>_libretro.so -> "<core>"
    pub core: Option<String>,
    pub rom: Option<PathBuf>,
}

impl Game {
    pub fn new(proc: Proc) -> Game {
        let (core, rom) = parse_cmdline(&proc.cmdline());
        Game { proc, core, rom }
    }

    /// Name to show: the ROM file name without its extension
    pub fn name(&self) -> Option<String> {
        Some(self.rom.as_ref()?.file_stem()?.to_string_lossy().into_owned())
    }

    /// Path of the save state of `slot` (AUTO, 0, 1, ...), next to the ROM
    /// (savestates_in_content_dir = true, sort_savestates_enable = false)
    pub fn state_path(&self, slot: i32) -> Option<PathBuf> {
        Some(state_path(self.rom.as_ref()?, slot))
    }
}

fn parse_cmdline(args: &[String]) -> (Option<String>, Option<PathBuf>) {
    let Some(l) = args.iter().position(|a| a == "-L") else { return (None, None) };
    let core = args.get(l + 1).and_then(|c| {
        let stem = Path::new(c).file_stem()?.to_string_lossy().into_owned();
        Some(stem.strip_suffix("_libretro").unwrap_or(&stem).to_string())
    });
    let rom = args.get(l + 2..).and_then(|rest| rest.last()).filter(|r| !r.starts_with('-')).map(PathBuf::from);
    (core, rom)
}

/// RetroArch's name for the state of `slot`: the content path without its
/// extension, then ".state" (slot 0), ".state<n>" or ".state.auto"
/// (runloop_get_savestate_path)
pub fn state_path(rom: &Path, slot: i32) -> PathBuf {
    let mut p = OsString::from(rom.with_extension(""));
    p.push(match slot {
        0 => ".state".to_string(),
        n if n < 0 => ".state.auto".to_string(),
        n => format!(".state{n}"),
    });
    PathBuf::from(p)
}

/// Its thumbnail: the state path + ".png" (savestate_thumbnail_enable)
pub fn thumb_path(state: &Path) -> PathBuf {
    let mut p = state.as_os_str().to_owned();
    p.push(".png");
    PathBuf::from(p)
}

/// RetroArch's current save state slot. RetroArch has no command to read it
/// or to set it (1.22.2), only STATE_SLOT_PLUS / MINUS, and it starts every
/// game at 0; RetroArch is started again for every game, so the slot is
/// kept per RetroArch process.
#[derive(Default)]
pub struct SlotTracker {
    game: Option<Proc>,
    cur: i32,
}

impl SlotTracker {
    /// The current slot of `game` (0 if it is a new game)
    pub fn current(&mut self, game: Proc) -> i32 {
        if self.game != Some(game) {
            self.game = Some(game);
            self.cur = 0;
        }
        self.cur
    }

    /// Save to `slot` (0..SLOTS-1): step the current slot there one command
    /// at a time, then SAVE_STATE. RetroArch must be running.
    pub fn save(&mut self, game: Proc, slot: i32) -> io::Result<()> {
        let slot = slot.clamp(0, SLOTS - 1);
        let mut cur = self.current(game);
        while cur != slot {
            let (cmd, d) = if slot > cur { ("STATE_SLOT_PLUS", 1) } else { ("STATE_SLOT_MINUS", -1) };
            send(cmd)?;
            cur += d;
            self.cur = cur;
            std::thread::sleep(GAP);
        }
        send("SAVE_STATE")
    }
}

/// Load the state of `slot` (AUTO, 0, 1, ...). LOAD_STATE_SLOT is absolute
/// and leaves the current slot alone; RetroArch parses the number with
/// strtoul into an unsigned int that it passes on as an int, so "-1" is the
/// auto state.
pub fn load(slot: i32) -> io::Result<()> {
    send(&format!("LOAD_STATE_SLOT {slot}"))
}

/// Quit RetroArch (it writes the auto save state first): QUIT, or SIGTERM
/// if the FIFO cannot be written. RetroArch must be running.
pub fn quit(game: Proc) {
    if let Err(e) = send("QUIT") {
        ui::log::log("sysmenu", &format!("{FIFO}: cannot send QUIT ({e}), stopping RetroArch"));
        game.signal(libc::SIGTERM);
    }
}

/// Quit RetroArch and wait until it has exited (its auto save state is then
/// complete); false on timeout
pub fn quit_and_wait(game: Proc) -> bool {
    quit(game);
    game.wait_exit(QUIT_TIMEOUT)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(s: &str) -> Vec<String> {
        s.split(' ').map(String::from).collect()
    }

    #[test]
    fn cmdline() {
        let mut a = args(
            "retroarch --verbose --appendconfig /usr/share/r36s/retroarch-aarkos.cfg -L /usr/lib/libretro/mgba_libretro.so",
        );
        a.push("/roms/gba/A game.gba".into());
        let (c, r) = parse_cmdline(&a);
        assert_eq!(c.as_deref(), Some("mgba"));
        assert_eq!(r, Some(PathBuf::from("/roms/gba/A game.gba")));
        let (c, r) = parse_cmdline(&args("retroarch --verbose --appendconfig /usr/share/r36s/retroarch-aarkos.cfg"));
        assert!(c.is_none() && r.is_none());
        let (_, r) = parse_cmdline(&args("retroarch -L /usr/lib/libretro/x_libretro.so"));
        assert!(r.is_none());
    }

    #[test]
    fn paths() {
        let rom = Path::new("/roms/snes/Super Game (E) v1.1.sfc");
        assert_eq!(state_path(rom, 0), Path::new("/roms/snes/Super Game (E) v1.1.state"));
        assert_eq!(state_path(rom, 3), Path::new("/roms/snes/Super Game (E) v1.1.state3"));
        assert_eq!(state_path(rom, AUTO), Path::new("/roms/snes/Super Game (E) v1.1.state.auto"));
        assert_eq!(thumb_path(&state_path(rom, 2)), Path::new("/roms/snes/Super Game (E) v1.1.state2.png"));
    }
}
