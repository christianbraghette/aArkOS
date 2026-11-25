# Phase 2 plan: one UI, one theme

Follows [plan-home-ui.md](plan-home-ui.md) (Phase 1: Home, the system menu,
RetroArch hidden). The look is fixed by the mockups in
[mockups/](mockups/) (Smooth font) and [mockups/pixel/](mockups/pixel/)
(RGUI pixel font). They are drawn by `src/ui/examples/mockups.rs`, which is
the reference for sizes and colours.

## Goals

1. **FN opens fast**: the menu is on screen within 150 ms of releasing FN
   (today it takes about 1 s).
2. **One theme**: the colours come from one file, used by our programs and by
   RetroArch's RGUI, with the wallpaper tinted to match.
3. **One set of menus, the MinUI way**: few entries, each where you expect it.

   | How it opens | Screen | Entries |
   |---|---|---|
   | FN, no game running | Quick menu (03) | Brightness, Volume, Settings ›, Power › |
   | FN, in a game | Game menu (04) | Brightness, Volume, Continue, Save, Load, Options, Settings ›, Power ›, Quit game |
   | Hold POWER, or "Power ›" | Power menu (05) | Sleep, Reboot, Power off, Cancel |
   | "Settings ›" | Settings (06–10) | Display, Sound, System, Emulation, About |
   | Volume keys | Volume pop-up (11) | slider and percentage |

4. **Font setting**: Settings › Display › Font is either Pixel (the RGUI font,
   the default) or Smooth (DejaVu Sans).

## Settings

| Section | Setting | Values | Default |
|---|---|---|---|
| Display | Brightness | 5–100 % | 80 |
| | Screen off after | never, 1, 2, 5, 10 min | 5 min |
| | Dim before screen off | on, off | on |
| | Font | pixel, smooth | pixel |
| Sound | Volume | 0–100 % | 60 |
| System | Performance | powersave, balanced, performance | balanced |
| | Sleep after | never, 5, 10, 15, 30 min | 10 min |
| | Power key | sleep, power menu | sleep |
| | Date and time | year, month, day, hour, minute | (clock) |
| Emulation | RetroArch settings | opens RetroArch's menu | |
| | Reset RetroArch settings | asks first | |
| About | version, build id, storage, battery | read only | |

- **Power key:** "Power key" sets what a short press does. Holding it for 1 s
  always opens the power menu.
- **Screen off:** "Screen off after" turns the backlight off; any button turns
  it back on and that press is not passed to the game. "Dim before screen
  off" halves the brightness 15 s earlier.
- **Sleep:** "Sleep after" suspends when no button has been pressed for that
  long. It counts from the last press, so it also applies while the screen is
  off.
- **Date and time:** setting the date and time also writes the RTC
  (`hwclock -w`).

## Contracts

These are fixed in step 2.0. After that, change them only by agreement,
like C1–C4 in Phase 1.

**C5: settings store.** `/var/lib/r36s/settings` holds `key=value` lines.
`r36s-settings` keeps working for the boot and for scripts, with the new keys
`screen_off` (minutes, 0 = never), `dim` (0/1), `font` (pixel/smooth),
`sleep_after` (minutes, 0 = never) and `power_key` (sleep/menu).
- The daemon (r36s-sysmenu) reads the file once at start and keeps the
  values in memory (`ui::settings::Store`).
- It applies the changes on a background thread (`Applier`): brightness,
  backlight on/off and profile through sysfs, volume through `amixer`. When
  values pile up (a held key), only the last one is applied.
- It writes the file again after each change, and reads it again when
  someone else changed it (mtime), each time a menu opens.

**C6: theme.** `rootfs/theme/aarkos.theme` holds `name = 0xRRGGBB` lines,
using the names from the mockups: NIGHT, INDIGO, PURPLE, LAKE, SNOW,
LAVENDER, PINK, PEACH, GOLD, SUNSET, SHADOW.
- `src/ui/build.rs` turns it into `ui::theme` constants at compile time.
- `build.sh` turns it into `rootfs/rgui/aarkos.cfg` (RGUI colours) when it
  builds the image. That file is generated and no longer edited by hand.
- `ui::palette` is removed.

**C7: daemon commands.** `/run/r36s/sysmenu.cmd` is a FIFO owned by the
daemon. Home writes one line to it:
- `settings` opens Settings over Home;
- `power` opens the power menu (Home has no Power entry, so this is for the
  tests and for later use).

**C8: Home reload.** After a menu closes, if the font or the theme changed,
the daemon sends SIGUSR1 to Home, and Home reloads its fonts and redraws.

**C9: RetroArch from the daemon.**
- In a game, "Options" and Emulation › "RetroArch settings" both send
  `MENU_TOGGLE`, as today.
- Outside a game, "RetroArch settings" writes `retroarch` to
  `/run/r36s/launch` (C2) and sends SIGUSR2 to Home. Home then exits 0 and
  the frontend starts RetroArch on its own.

## Steps

### 2.0 Foundations (main session, sequential)

0. The user commits the Phase 1 leftovers on `phase1-integration` and merges
   them into `main`. Then the `phase1-*` worktrees and branches are removed.
1. Add timing logs to the menu opening, one line per stage: pause,
   `Borrowed::open`, `read`, settings, game view, first `write`. Measure on
   the device to confirm the culprits before fixing them. The likely ones,
   from the code:
   - `settings::list()` starts the shell script, which runs `amixer` and `awk`;
   - `GameView::new` decodes up to 4 slot thumbnails (PNG) before the first
     frame;
   - `Borrowed::read` copies 1.2 MB out of write-combined memory.
2. Theme (C6): add `aarkos.theme`, `ui/build.rs` and the generator in
   build.sh. Move the night-blue wallpaper tint from the mockups into
   `tools/make-splash.py`.
3. `ui::style`:
   - `Style` holds the four typefaces (`title`, `item`, `small`, `tiny`) as
     `Box<dyn Typeface>`, built from the `font` setting, plus the line
     heights;
   - `ui::widgets` holds the drawing helpers from the mockups (`header`,
     `footer`, `hint`, `row`, `pill_row`, `slider`, `panel`, `veil`, shadowed
     text), so every program draws the same way.
4. Settings store in Rust (C5), with unit tests.
5. Write C7–C9 into this file, with the exact signals and paths.

### 2.0 Done

- **Timing:** each opening logs `menu timing (ms): pause …, open …, read …,
  game …, settings …, shown …`. Under QEMU it's about 120 ms; 50–80 ms of
  that is `pause`, which includes a deliberate 40 ms wait for the last page
  flip. The device numbers are still to measure.
- **Settings:** the shell call (`r36s-settings list`) is gone from the
  opening. The system menu uses `Store`, and `init-sysmenu` checks the
  settings file. `r36s-settings` knows the new keys.
- **Theme:**
  - `rootfs/theme/aarkos.theme` is the one source;
  - `ui::theme` is generated from it, and so is the RGUI preset (build.sh
    `rgui_theme`; `rootfs/rgui/aarkos.cfg` is removed);
  - the RGUI theme lines are forced in `retroarch-aarkos.cfg`;
  - the wallpaper is tinted toward NIGHT (`tools/make-splash.py`,
    regenerated).
- **Drawing:**
  - `ui::style::Style::load(FontStyle)` builds the typefaces and pre-renders
    the ASCII glyphs;
  - `ui::widgets` has `header`/`header_with`, `footer`, `hint`/`hints`/
    `hints_c`, `row` (with `Value::{None, Text, Arrow, TextArrow, Slider,
    Level}`), `choice`, `slider`, `panel`, `separator`, `osd`, `title`,
    `text`/`text_r`/`text_c`, `fit`/`fit_left`, `veil`, `background` and
    `load_wallpaper`;
  - the mockups are drawn with these widgets, so the mockups and the real
    screens can't drift apart.
- **Old colours:** `ui::palette` is only aliases of `ui::theme` now, so the
  Phase 1 screens still build. A and B stop using it; the integration step
  deletes it.

### 2.1 Four agents in parallel (one worktree each, separate files)

**A: Home** (`src/home/`)
- Redraw `view.rs` with `ui::widgets` and `ui::style` (mockups 01–02).
- The Settings entry sends `settings` over C7.
- Handle SIGUSR1 (C8) and SIGUSR2 (C9).

**B: System menu** (`src/sysmenu/src/{main,menu,procs,retroarch}.rs`, new
`power.rs` and `osd.rs`)
- Quick menu, game menu and power menu (mockups 03–05).
- Fix the opening delay using the timings from 2.0. Use the settings kept in
  memory, draw the first frame before decoding the thumbnails, and decode
  each slot's thumbnail only when it is first shown.
- The power key moves into the daemon. Remove `rootfs/powerkey` and the
  `r36s-powerkey` service.
- Volume pop-up (11): see risk R1.
- Wire in C's `settings_ui::run` and `idle::Idle`.

**C: Settings and power saving** (new `src/sysmenu/src/settings_ui.rs`,
`idle.rs` and `clock.rs`)
- `settings_ui::run(&mut Ctx) -> Exit` draws and drives screens 06–10. `Ctx`
  holds the screen, input, style and settings. It returns when the user
  leaves Settings, or when an entry needs the daemon (RetroArch settings).
- `idle::Idle` has `input()`, `tick(now) -> Option<Action>` (Dim, ScreenOff,
  Wake, Sleep) and `swallow_next()`.
- Date and time setting, including `hwclock -w`.
- Reset RetroArch settings: copy `/usr/share/r36s/retroarch.cfg` over the
  user's `retroarch.cfg`.
- Help lines under a list (System, Emulation) are wrapped to the screen
  width. The mockup's Emulation line is too long for the pixel font.

**D: Tests** (`tests/qemu/`)
- `fakepad` also creates a power key device, with short and long presses.
- New scenarios:
  - `init-quick-menu`: FN with Home on screen, sliders change the settings
    file, Settings opens;
  - `init-power`: long POWER opens the power menu, short POWER suspends
    (stubbed), Cancel closes it;
  - `init-settings`: every section opens, each value changes and is saved,
    and the font change sends SIGUSR1 to Home;
  - `init-idle`: with short timeouts, dim, screen off, wake (the press is
    swallowed) and sleep;
- Update `init-game-menu` for the new entry order. Its check "one command
  per read, >= 80 ms apart" failed once from QEMU jitter (66 ms between the
  first two commands, just after SIGCONT): make it tolerant, for example
  ≥ 50 ms.
- A timing check: from FN release to the first `write`, read from the
  logs, must be under 300 ms under QEMU (just a guard; the device target is
  150 ms).
- Screenshots of each scenario go to `tests/qemu/out/` and are compared by
  eye with the mockups.

Each agent works in `../aArkOS-worktrees/<letter>-<name>` on its own
`phase2-*` branch (automatic worktree isolation doesn't work on this
machine). Agents don't touch build.sh while a build is running.

### 2.2 Integration (main session, sequential)

- Merge D first, then C, B and A. Run `tests/qemu/run.sh all` after each
  merge.
- Build the image and check it on the device (checklist below).

## Risks and open decisions

- **R1: volume pop-up over a running game.** Drawing into the game's
  framebuffer doesn't last: the next page flip covers it. For now the pop-up
  pauses the game while it is shown (about 1 s, longer while the keys are
  held), the same way the menus borrow the screen. Over Home there's no
  problem. To look at later: RetroArch's `SHOW_MSG` notification.
  Not now: a Wayland compositor. It would add RAM, a frame of input lag when
  something is drawn on top, and a rewrite of Home and the menu as Wayland
  clients.
- **R2: suspend while a game runs.** "Sleep after" pauses RetroArch, as the
  power key already does. Check that audio comes back after resume.
- **R3: Pixel font and Latin-1.** Game names outside Latin-1 (Japanese, for
  example) show `?` with the Pixel font. Smooth covers them, and the setting
  lets the user choose.
- **R4: settings changed by `r36s-settings` while the daemon runs** (scripts,
  ssh). The daemon reloads the file when its mtime changes, checked once
  each time a menu opens.

## Device checklist

- FN opens the quick menu over Home, and the game menu in a game, with no
  delay you can see. Continue resumes the game.
- Sliders change brightness and volume straight away. Values survive a
  reboot.
- A long POWER press opens the power menu from Home and from a game. A short
  press sleeps (or opens the menu if Power key = power menu).
- Settings › Display › Font switches Home and the menus straight away.
- Screen off, dim and sleep happen after the chosen times. The waking press
  isn't passed to the game.
- RetroArch's menu (Options) uses the same colours as Home, over the tinted
  wallpaper.
- The volume pop-up appears with the volume keys, over Home and in a game.
