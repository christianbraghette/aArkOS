# Pegasus, the home screen

The home screen of aArkOS is [Pegasus Frontend](https://pegasus-frontend.org/)
with an aArkOS theme in the pocket look. The menus (FN, Settings, power)
stay aArkOS's own: the system menu draws them over Pegasus.

## What is in it

| Part | Where | What it does |
|---|---|---|
| Pegasus | `build.sh` `build_pegasus` | Built from source at a fixed commit (2026-11-11), Qt 5.15 and SDL2, kept in `$W/pegasus/<commit>-<hash>/`. With `src/pegasus/theme-without-games.patch`: with no games the theme opens all the same (Settings, and where the games go) instead of Pegasus's error page. Alpine's package in testing is a 2024 build of alpha16. |
| Loading screen | `SplashLayer.qml` | Replaces Pegasus's own before the build. It shows the system splash (`/usr/share/r36s/splash.ppm`) with "Loading games…", a 16-block level filled by the scan's progress and the scan's stage, in the theme's font and colours. There is no animation. |
| Theme | `rootfs/pegasus/theme/` | QML. The pocket kit's layout (`src/ui/src/pocket/page.rs`): the carousel of places and the game list, at 320x240 logical, shown at 2x. |
| Pictures, font, sounds | `src/pegasus-art`, `tools/make-pixel-font.py` | Exported from the UI kit at build time. Pictures are drawn by `ui::pocket`, the font becomes a TTF, the blips become WAV files. The theme draws nothing of its own. |
| Games | `make-metadata` | One collection per line of `rootfs/systems.list`. |
| Start | `pegasus` (`/usr/libexec/r36s/pegasus`) | Writes Pegasus's configuration and starts Qt on KMS (eglfs_kms). Logs when the theme is on screen. |
| Launch | `pegasus-launch` | Writes the launch line and stops Pegasus (C2). |
| Gamepad | `sdl_controllers.txt` | The R36S gamepad mapped for SDL by the letters on the buttons. |

## How it fits the rest

- **Display.** The frontend starts Pegasus through `aarkos-lease-run`
  (C11). Qt opens the display card and the shim hands it the lease.
  The system menu keeps its overlay plane, so FN, the volume pop-up and
  Settings draw over Pegasus (C12).
- **Games.** The theme calls `game.launch()`. Pegasus runs
  `pegasus-launch <core> <rom>`, which writes `game<TAB><core><TAB><rom>`
  to `/run/r36s/launch` and sends SIGTERM to Pegasus. The frontend then
  runs the game and starts Pegasus again afterwards. Pegasus is not
  resident during a game, so the game has the memory.
- **Settings.** The "Settings" place writes `settings` to the system
  menu's FIFO (C7). The system menu opens its own Settings over Pegasus.
  To hand the screen on (Settings ›
  Emulation › RetroArch settings), the system menu stops Pegasus with
  SIGTERM (C9).
- **Recents.** These are the frontend's (`~/.config/aarkos/recents`, C2).
  Pegasus's own play times are lost, since it is stopped at each launch.
- **Favourites.** Pegasus's own (Y in a list).
- **Menu sounds.** They play through Qt Multimedia (ALSA plugin, dmix) and
  follow `menu_sounds` (C5), read again on a button press (C8).
- **Pegasus's own settings.** START on the places opens them, drawn in the
  pocket look: theme, scan at start, file checks, data sources, reload.
  `MenuLayer.qml` replaces Pegasus's menu before the build and loads the
  page, `theme/PegasusMenu.qml`, over any theme. Changes are kept in
  `~/.config/pegasus-frontend/settings.txt`. What does nothing on the
  console, or could lock the user out (buttons), is left out.

## Device checks (by feel, plus the log lines)

1. From power-on and after each game, how long until the list is ready.
   `boot.log` has `pegasus: theme on screen after N s, M MB resident`
   (first device test: 8.25 s, 116 MB).
2. Free RAM during a heavy game (PSP, N64). Pegasus is not running then.
3. `current_avg` with the list idle. Pegasus polls the gamepad every
   16 ms (`GamepadManagerSDL2`, 60 wake-ups a second) and the battery every
   30 s.
4. FN, the volume keys and Settings over Pegasus: the overlay plane over a
   Qt (GBM) scanout.
5. The image's size: Qt 5 plus qt5-qtbase-x11, which brings X11 and GTK
   libraries.

## Known limits

- Multi-disc games are not folded into one entry (`.cue`/`.m3u` sets).
  Every file with a system's extension is listed.
- Box art comes from Pegasus's media folders (`<system>/media/<game>/`)
  and from Skraper's. Save state thumbnails are not shown.
- The plugins' `home` and `tools` slots have no screen: the theme does not
  show them (their `settings`, `game-menu` and `about` items are in the
  system menu).

## Trying the theme on a PC

The theme runs in any Pegasus 5.15 build. It was checked in an Alpine
x86_64 chroot: Pegasus built at the same commit, run on Xvfb at 640x480
with fake games, and driven by xdotool (keyboard: Return, Escape, F, I,
Q/E, PgUp/PgDn).
