# Contracts between the programs

The interfaces between the home screen (Pegasus), the frontend, the system menu daemon
(r36s-sysmenu), RetroArch and the display. Code and tests name them by
number (C2, C7...). Change one only together with every side of it.

**C1: the `ui` crate** (`src/ui/`). The shared library: drawing (`draw`,
`pocket`), input, the display (`kms`, `lease`), settings, status, theme,
log. Its modules are documented in the code.

**C2: the home screen and the frontend** (`/run/r36s/launch`, one line,
then the home screen exits; `rootfs/frontend`, `rootfs/pegasus/`):

- `game<TAB><core><TAB><rom>`: the frontend runs `run-core <core> <rom>`,
  then starts the home screen again;
- `retroarch`: RetroArch with its menu, no game (written by the daemon,
  C9);
- `program<TAB><path>[<TAB><arg>...]`: a plugin's own program, a file
  inside `/roms/plugins/<name>/` (checked again on the real path), run in
  its folder with the display handed over as for a game;
- no file when the home screen exits: it crashed; it starts again (after
  three quick exits in a row: the console login).

The home screen is Pegasus with the aArkOS theme
(`rootfs/pegasus/README.md`). Its launch command `pegasus-launch` writes
the `game` line and stops Pegasus with SIGTERM, so it exits by signal.
Where it was is Pegasus's own memory (`api.memory`). The recents are
`/root/.config/aarkos/recents` (`<core><TAB><rom>` per line, the most
recent first, at most 20): the theme reads them, only the frontend writes
them, before it starts a game. The theme's "Settings" writes `settings` to
the daemon's FIFO (C7).

**C3: the system menu and RetroArch** (the FIFO `/run/r36s/retroarch.cmd`,
RetroArch's stdin; `src/sysmenu/src/retroarch.rs`). The details are in
[retroarch-notes.md](retroarch-notes.md), "Recommendations"; in short:

- a command counts as one key press for one frame: commands are sent
  after SIGCONT, one per line, about 100 ms apart when repeated;
- load slot n: `LOAD_STATE_SLOT n`; save to slot n: `STATE_SLOT_PLUS` /
  `MINUS` from the current slot, then `SAVE_STATE` (RetroArch 1.22 has no
  `SAVE_STATE_SLOT`);
- thumbnails next to the ROM: `<rom>.state.png`, `<rom>.stateN.png`,
  `<rom>.state.auto.png`;
- quit the game: `QUIT` (the auto save state is written first); RetroArch's
  own menu: `MENU_TOGGLE`;
- power off, restart, sleep during a game: `QUIT`, wait for RetroArch to
  exit (10 s at most), then the action.

**C4: RetroArch's configuration** (`rootfs/retroarch.cfg`,
`rootfs/retroarch-aarkos.cfg`): the "C4" block of
[retroarch-notes.md](retroarch-notes.md) (quit without asking twice, auto
save states, thumbnails, no key opens the menu, no slot hotkeys: the
system menu keeps the slot).

**C5: the settings** (`/var/lib/r36s/settings`, `key=value` lines;
`ui::settings`, `rootfs/r36s-settings`). The daemon reads the file once,
keeps the values in memory, applies changes on a background thread and
writes the file after each change; it reads it again when someone else
changed it, each time a menu opens. `r36s-settings` is for the boot and
for scripts; while the daemon runs, its `set` goes through C7. Keys:
volume, brightness, profile, screen_off, dim, sleep_after, power_key,
perf_overlay, menu_sounds, usb_pc (off | files | console | both: applied by
`/usr/libexec/r36s/usb-gadget`, at boot by the r36s-usb service), wifi (1 | 0:
Wi-Fi on USB adapters, applied by `/usr/libexec/r36s/wifi`; udev starts an
adapter when it comes, if on; on by default).

**C6: the theme** (`rootfs/theme/aarkos.theme`, `name = 0xRRGGBB` lines).
`src/ui/build.rs` makes the `ui::theme` constants from it; `build.sh`
makes RetroArch's RGUI colours from it.

**C7: daemon commands** (the FIFO `/run/r36s/sysmenu.cmd`, one command per
line; `src/sysmenu/src/cmd.rs`): `settings` (Settings over the home screen), `power`
(the power menu), `set KEY VALUE` (a setting, from `r36s-settings set`),
`tweak-test` (the screen of the tweaks test, from `rootfs/tweak-test`).

**C8: the home screen reads the settings again.** The theme reads the
settings (C5) at start and again on a button press, at most every 3 s, so
that a change made in Settings (menu sounds) holds once the menu closes.

**C9: the daemon hands the home screen's display on.** In a game,
"Options" and "RetroArch settings" send `MENU_TOGGLE` (C3). Over the home
screen, the daemon writes the launch line (C2: `retroarch`, or a plugin's
`program`) and sends SIGTERM to Pegasus (`pegasus-fe`); the frontend runs
it.

**C10: the lease service** (`/run/r36s/display.sock`, unix stream, mode
0600; `src/sysmenu/src/display.rs`). r36s-sysmenu is the DRM master. A
client writes `lease\n`; the reply is the byte `L` and the lease fd
(SCM_RIGHTS: connector, CRTC, primary plane), or `E<message>\n`. The lease
lives as long as the connection, one at a time (a new request revokes the
current one). Between leases the daemon shows the boot splash.

**C11: lease clients.** `ui::lease::card_from_env()` takes the fd from
`AARKOS_DRM_LEASE_FD`; `aarkos-lease-run <command>` (`src/leaserun/`) gets
a lease (C10), sets that variable and `LD_PRELOAD` to the shim
(`src/lease/aarkos-lease-preload.c`), and execs the command (unchanged if
the daemon can't be reached). The frontend runs the home screen, RetroArch and
plugin programs through it.

**C12: planes** (`ui::kms`). The master shows ARGB canvases on the overlay
plane (the menus, full screen) and the cursor plane (pop-ups such as the
volume bar, over a game that keeps running); without them (QEMU bochs) the
menus pause the program and borrow its frame.
