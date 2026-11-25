# RetroArch notes (stdin commands, save states, hidden menu)

Research for plan contracts C3 and C4 (`docs/plan-home-ui.md`). Everything
below was read from the RetroArch source unless it is marked **(inferred)**.

## Version checked

- Alpine aports `community/retroarch/APKBUILD` (master, checked on 2026-11-25):
  `pkgver=1.22.2`, `pkgrel=2`. Source: `github.com/libretro/retroarch/archive/v1.22.2`.
- The Alpine patches do not touch the code paths below. `config.patch` only
  edits the sample `retroarch.cfg` (paths, `menu_show_core_updater`).
  `ffmpeg9.patch` is for ffmpeg only.
- All references are to tag **v1.22.2** (`raw.githubusercontent.com/libretro/RetroArch/v1.22.2/...`).
- The build has the stdin interface: `qb/config.libs.sh:215-221`
  (`check_lib '' STDIN_CMD "$CLIB" fcntl`, then `HAVE_COMMAND=yes`).
  The current setup (CLOSE_CONTENT through the FIFO) relies on it.

## How stdin is read

- `input_driver_init_command()` (`input/input_driver.c:5112-5137`) creates
  the stdin handler when `stdin_cmd_enable = "true"`. It skips this when the
  input driver has claimed stdin. `udev` does not claim stdin: only
  `linux_terminal_claim_stdin()` sets that flag, and `udev_input.c` never
  calls it.
- `command_stdin_new()` (`command.c:342-371`) sets stdin to **non-blocking**
  with `socket_nonblock(STDIN_FILENO)`, but only `#ifdef HAVE_NETWORKING`.
  Alpine's build has networking on. **(inferred)** It is not disabled in the
  APKBUILD.
- `command_stdin_poll()` (`command.c:302-340`) runs `read_stdin()`
  (`libretro-common/streams/stdin_stream.c:128-141`), which loops on
  `read()` until it returns `<= 0`. Data goes into a 4096-byte buffer
  (`CMD_BUF_SIZE`, `command.c:72`). Everything up to the **last `\n`** is
  parsed, and a partial line is kept for the next poll. A buffer full of
  data with no newline is discarded.
- `command_parse_msg()` (`command.c:169-179`) splits on `\n`.
  `command_get_arg()` (`command.c:107-148`) checks two tables:
  - `map[]` (`command.h:469-551`): an **exact, case-sensitive** match of the
    whole line. `QUIT ` with a trailing space or `QUIT\r` is "unrecognized
    command" (a warning in the log). The command takes no argument. It sets
    `handle->state[<bind id>] = true`: it acts as a **virtual hotkey
    press**.
  - `action_map[]` (`command.h:442-467`): a prefix match followed by a space
    or the end of the line. It is executed **immediately inside the poll**
    with the text after the space as the argument.
- When polling happens: `input_driver_poll()` first does `memset(state, 0)`
  and then polls the handler (`input/input_driver.c:6416-6428`). It runs
  inside the core's `retro_run` (input-poll callback, `runloop.c:4597-4607`,
  `8060-8086`). It also runs in the menu branch (`runloop.c:6071`), when
  idle (`6340`), when paused (`7143-7147`) and when unfocused (`6690-6693`).
  So commands are read while running, paused or in the menu.
- Hotkeys are evaluated in `runloop_check_state()` from the bits gathered
  by `input_keys_pressed()`. A "map" command is therefore seen by exactly
  **one** hotkey check: the next frame after it was read.
- Commands from stdin are "other sources" (`input/input_driver.c:5604-5615`).
  They bypass the hotkey-enable block: "Do not block other source presses",
  `input/input_driver.c:5965-5967`. They work **without SELECT held and with
  the bind set to `nul`**.
- Replies (VERSION, GET_STATUS, GET_CONFIG_PARAM, LOAD_STATE_SLOT) are
  written to **stdout** (`stdin_command_reply`, `command.c:288-294`). In
  aArkOS stdout is the log file (`rootfs/run-core`), so the system menu
  cannot read replies.

## Command table

"Map" commands are virtual hotkey presses. They act on the **press edge**
(`HOTKEY_CHECK`, `runloop.c:5511-5519`, or an equivalent `old_*` static).

| Command | Args | Effect | Source |
|---|---|---|---|
| `SAVE_STATE` | none | `CMD_EVENT_SAVE_STATE`: saves to the **current** slot (`state_slot`). Asynchronous task. Ignored while the RetroArch menu is open. | `command.h:488`, `runloop.c:7019-7021`, `retroarch.c:3530-3541`, `command.c:2235-2258` |
| `LOAD_STATE` | none | Loads the current slot. Ignored while the menu is open. If RetroArch itself is paused, it runs one frame to show the result. | `command.h:487`, `runloop.c:7021`, `retroarch.c:3377-3400` |
| `LOAD_STATE_SLOT <n>` | slot number (decimal, `strtoul`) | Loads `<name>.state<n>` (n=0: `.state`) **directly**. It does **not** change `state_slot`. Runs at poll time, so it also works with the menu open. No hardcore check. Replies `LOAD_STATE_SLOT <n>` on stdout. | `command.h:459`, `command.c:741-769` |
| `SAVE_STATE_SLOT <n>` | - | **Does not exist in 1.22.2.** It exists only in `master` (`command.h:1314` on master), after 1.22.2. | `command.h:442-467` (absent) |
| `STATE_SLOT_PLUS` | none | `state_slot++`. Wraps 999 to 0. Shows "State slot: N". Ignored with the menu open. | `command.h:489-490`, `runloop.c:6886-6950` |
| `STATE_SLOT_MINUS` | none | `state_slot--`, **minimum -1 = "Auto"** (`.state.auto`). It does not wrap to 999. | same |
| `CLOSE_CONTENT` | none | `CMD_EVENT_CLOSE_CONTENT`. Only when `RUNLOOP_FLAG_CORE_RUNNING`. **Subject to `quit_press_twice`.** Goes back to the RetroArch menu (`MENU_TOGGLE` + pending close), or acts as `QUIT` when `quit_on_close_content` = 1 (or 2 when started from the command line). | `command.h:472`, `runloop.c:5842-5878`, `retroarch.c:3736-3757`, `8552-8566` |
| `QUIT` | none | Quits RetroArch. **Subject to `quit_press_twice`** (default `true`: the first press only shows "press again to quit"). Processed **before** the menu check, so it also works with the menu open. | `command.h:471`, `runloop.c:5880-5997`, `7292-7296`, `retroarch.c:3758-3761` |
| `MENU_TOGGLE` | none | Opens the menu, or closes it when content is running. Works even when every menu bind is `nul`. It does not work only when `menu_driver = "null"`. Acts on release (one frame later). | `command.h:470`, `input/input_driver.c:5973-5983`, `runloop.c:6000-6023` |
| `PAUSE_TOGGLE` | none | RetroArch pause on/off (also handled with the menu open). | `command.h:480`, `runloop.c:6512-6600` |
| `RESET` | none | Resets the core (also subject to a press-twice setting, `runloop.c:5810-5840`). | `command.h:473` |
| `SHOW_MSG <text>` | text | OSD message for 180 frames. The table says "No argument" but it takes the text. **Never send bare `SHOW_MSG`**: the argument pointer then points past the end of the string (`command.c:131-140`). | `command.h:449`, `command.c:733-739` |
| `GET_STATUS` | none | Replies `GET_STATUS PLAYING\|PAUSED <system_id>,<content basename>,crc32=<hex>` or `GET_STATUS CONTENTLESS`. | `command.c:1034-1072` |
| `GET_CONFIG_PARAM <key>` | key | Only `video_fullscreen`, `savefile_directory`, `savestate_directory`, `runtime_log_directory`, `log_dir`, `cache_directory`, `system_directory`, `netplay_nickname`, `active_replay`. Any other key (**including `state_slot`**) replies `unsupported`. | `command.c:424-488` |
| `VERSION` | none | Replies with the version. | `command.c:938-946` |
| `SAVE_FILES` / `LOAD_FILES` | none | Flush or reload SRAM (`.srm`). | `command.c:848-876` |
| `LOAD_CORE <path>` | core path | Loads a core. | `command.c:948-954` |
| others | - | `FAST_FORWARD(_HOLD)`, `SLOWMOTION(_HOLD)`, `REWIND`, `FRAMEADVANCE`, `MUTE`, `VOLUME_UP/DOWN`, replay commands, `DISK_*`, `SHADER_*`, `CHEAT_*`, `SCREENSHOT`, `FPS_TOGGLE`, `MENU_UP/DOWN/LEFT/RIGHT/A/B`, `OSK`, ... | `command.h:469-551`, `442-467` |

**`GET_STATE_SLOT` (or any command that reads the slot): none.**

## Slots

- `state_slot` is a config key (`configuration.c:2703`, `SETTING_INT`). It is
  read from `retroarch.cfg` at start, but **reset to 0 at every content
  load** by `command_event_set_savestate_auto_index()` (`command.c:1735-1758`,
  called at `runloop.c:4302`). The exception is `savestate_auto_index =
  "true"`, which picks the highest existing slot. A config value is
  therefore useless for picking a slot.
- **There is no absolute "set slot" at runtime** in 1.22.2. The ways to
  pick a slot:
  - `STATE_SLOT_PLUS` / `STATE_SLOT_MINUS` (relative; range -1..999,
    `runloop.c:6894-6910`).
  - `LOAD_STATE_SLOT n`: an absolute **load** that does not change the
    current slot.
  - The command-line option `-e N` / `--entryslot=N` (`retroarch.c:7590-7604`,
    `6723`, `7012`): at content load it sets `state_slot = N`
    (`runloop.c:4325-4330`, `4829-4830`). It then loads
    `<name>.stateN.entry`, or `<name>.stateN` if that file does not exist
    (`command.c:1421-1466`, `runloop.c:7667-7684`). When it does this,
    auto-load is skipped (`runloop.c:4351-4367`). The entry slot is set
    only when the load succeeds. If the load fails, auto-load runs, but
    `state_slot` stays N.
- How the current slot is known: RetroArch starts at 0 for each game (when
  `savestate_auto_index = "false"`, the default, `config.def.h:1382`). The
  system menu has to **track it itself**: +1/-1 per command it sends.
  This works only if nothing else changes the slot. Today the SELECT+left /
  SELECT+right hotkeys and the RGUI Quick Menu can change it.
- File name per slot (`runloop_get_savestate_path`, `runloop.c:7622-7645`):
  slot 0 = `<base>.state`, slot N>0 = `<base>.stateN` (no separator, for
  example `.state1`, `.state12`), slot -1 = `<base>.state.auto`.

### Where state files go (`savestates_in_content_dir = "true"`)

- `<base>` = the content path without its extension
  (`runloop_set_current_content_path`-style code, `runloop.c:8100-8138`,
  then `runloop_path_set_names`, `runloop.c:8140-8155`, `".state"`).
- With `savestates_in_content_dir`, the directory is the ROM's directory
  (`runloop.c:8224-8233`).
- **But `sort_savestates_enable` defaults to `true`** (`config.def.h:918`,
  key `sort_savestates_enable`, `configuration.c:1804`). It appends
  `/<core library_name>/` to that directory (`runloop.c:8283-8300`). The
  same happens to `.srm` files with `sort_savefiles_enable` (default
  `true`, `config.def.h:917`). Result with today's aArkOS config:
  `/roms/gba/mGBA/Game.state1`, not `/roms/gba/Game.state1`.
  The library_name comes from the core, for example "mGBA", "Snes9x" or
  "Beetle PSX" (spaces are possible).
- To get the files next to the ROM, set `sort_savestates_enable = "false"`
  (and `sort_savefiles_enable = "false"` for `.srm`).
  `sort_savestates_by_content_enable` defaults to `false` (`config.def.h:920`).
- State files are **compressed** (rzip) by default
  (`savestate_file_compression`, `config.def.h:1438`,
  `task_save.c:1182-1185`). The system menu needs only their names and
  mtimes, never their contents.

## Auto save / load

- File: `<base>.state.auto` (`command.c:1367-1391`: `name.savestate` +
  `".auto"`). Its thumbnail is `<base>.state.auto.png`.
- `QUIT` with `savestate_auto_save = "true"`: **yes, it saves**. The path is
  `runloop_check_state` -> `RUNLOOP_STATE_QUIT` (`runloop.c:7292-7296`) ->
  `CMD_EVENT_QUIT` -> `retroarch_main_quit()`. In there, when the shutdown
  has not started yet and the core is not the dummy core, it calls
  `command_event_save_auto_state()` and then
  `content_wait_for_save_state_task()` (`retroarch.c:8619-8631`). The auto
  save is **synchronous**: `content_auto_save_state()` writes the file
  directly, and also the PNG with `take_screenshot(..., use_thread=false)`
  (`tasks/task_save.c:1330-1390`). The function also waits for any pending
  `SAVE_STATE` task. With `config_save_on_exit = "true"` it then writes
  `retroarch.cfg` (`retroarch.c:8670-8672`).
- `CLOSE_CONTENT`:
  - With `quit_on_close_content = 0` (the default, `config.def.h:797`), it
    opens the menu with "pending close content". The core is unloaded via
    `CMD_EVENT_UNLOAD_CORE`, which auto-saves when `savestate_auto_save` is
    on (`retroarch.c:3608-3630`). RetroArch then stays in its menu.
  - With `quit_on_close_content = 1` it calls `CMD_EVENT_QUIT` directly
    (`retroarch.c:3740-3744`), with the same auto save as `QUIT`.
- SIGTERM/SIGINT **(inferred)**: the unix handler
  (`frontend/drivers/platform_unix.c:2710-2737`) increments a counter.
  The DRM/KMS context reports `quit` from it (`gfx/drivers_context/drm_ctx.c:483`).
  The video "alive" check fails, so `RUNLOOP_TIME_TO_EXIT` takes the same
  quit path, which includes the auto save. A **second** signal calls
  `exit(1)` at once (no save). A SIGSTOPped RetroArch handles SIGTERM only
  after SIGCONT.
- `savestate_auto_load` is applied **once, when content is loaded**
  (`runloop.c:4361-4367`). It does not apply when an entry slot was loaded
  (`--entryslot` or a playlist entry slot), or with cheevos hardcore. The
  load is asynchronous (a task, `tasks/task_save.c:1548-1600`).

## Thumbnails

- Key: `savestate_thumbnail_enable` (`configuration.c:1792`). The **default
  is `false` on ARM**: it is `true` only on `__x86_64__`
  (`config.def.h:1424-1428`). aArkOS must set it to `"true"`.
- Name: `<state file path>` + `.png` (`tasks/task_screenshot.c:318-327`, the
  `savestate` branch). Examples: `Game.state.png` (slot 0), `Game.state1.png`,
  `Game.state.auto.png`. It sits in the same directory as the state, so it
  is affected by `sort_savestates_enable` too.
- Format: 24-bit RGB PNG (`rpng_save_image_bgr24`, `tasks/task_screenshot.c:118-123`),
  not scaled.
  - Software-rendered cores: the size is the core's output frame (for
    example 240x160 for GBA, 256x224 for SNES), taken from
    `frame_cache_data`, not from the screen, so overlays drawn by
    r36s-sysmenu cannot end up in it.
  - Hardware-rendered cores **(inferred)**: they may use a viewport read at
    screen size (`take_screenshot`, `task_screenshot.c:598-640`).
- Timing:
  - `SAVE_STATE` writes the state in a task, and the PNG is written in that
    task's callback (`save_state_cb`, `task_save.c:1128-1143`) as **another
    threaded task** (`use_thread=true`). The PNG therefore appears
    **after** the state file.
  - When the state already exists, `content_save_state` first loads it into
    the undo buffer (`task_push_load_and_save_state`, `task_save.c:1438-1443`).
  - The auto save writes its PNG synchronously.
- When thumbnails are enabled, OSD messages are delayed by 12 frames
  (`task_save.c:1170-1177`).

## Hiding the menu

What opens RGUI during a game, and how to switch each one off:

| Source | Key | Default | Set to |
|---|---|---|---|
| Joypad hotkey | `input_menu_toggle_btn` (also `_axis`, `_mbtn`) | none | `"nul"` |
| Keyboard hotkey | `input_menu_toggle` | `f1` (`config.def.keybinds.h:1606-1611`) | `"nul"` (unknown name -> `RETROK_UNKNOWN`, `input_driver.c:3825-3836`). This matters only if a keyboard-type evdev device exists. |
| Gamepad combo | `input_menu_toggle_gamepad_combo` | `0` = none on this platform (`config.def.h:929-939`; values in `input/input_defines.h:213-225`) | `"0"` |
| Autoconfig menu bind | `input_menu_toggle_btn` in the autoconfig file, read regardless of the hotkey-enable button (`input_driver.c:5732-5786`) | `rootfs/R36S-Gamepad.cfg` has none | keep it that way |
| Close content | `CLOSE_CONTENT` / `input_close_content_btn` goes **back to the menu** unless `quit_on_close_content = "1"` | 0 | `"1"` (or keep the bind `nul`) |
| Startup without content | the dummy core opens the menu (`runloop.c:6019-6020`) | - | do not start RetroArch without content |

- **`MENU_TOGGLE` on stdin still works** with all of the above, because
  stdin presses are never blocked (`input_driver.c:5965-5967`). The only
  requirement is `menu_driver` != `"null"` (`runloop.c:6003-6004`). Keep
  `menu_driver = "rgui"`.
- Once RGUI is open with every toggle bind removed, the user leaves it with
  Quick Menu -> "Resume", or the system menu sends `MENU_TOGGLE` again.
- After content closes:
  - `QUIT` exits the process.
  - `quit_on_close_content = "1"` makes `CLOSE_CONTENT` (button or stdin)
    exit as well.
  - When RetroArch was started from the command line with a core and content
    and the content fails to load, it **exits** instead of showing the menu
    (`retroarch.c:8005-8013`), unless `--load-menu-on-error` is given.

## Config keys verified

| Key | Status | Source |
|---|---|---|
| `input_close_content_btn` | correct (meta bind `close_content`, prefix `input`) | `configuration.c:347`, `296`, `5192-5198` |
| `input_exit_emulator_btn` | correct (meta bind `exit_emulator` = `RARCH_QUIT_KEY`) | `configuration.c:343/345` |
| `input_menu_toggle_btn` | correct | `configuration.c:340` |
| `input_state_slot_increase_btn` / `input_state_slot_decrease_btn` | correct | `configuration.c:363-364` |
| `"nul"` disables a joypad bind | yes: the exact string `nul` -> `joykey = NO_BTN` | `configuration.c:6830-6852` |
| `input_menu_toggle_gamepad_combo` | correct (the plan's `menu_toggle_gamepad_combo` is **wrong**) | `configuration.c:2558` |
| `input_quit_gamepad_combo` | correct, default 0 | `configuration.c:2560`, `config.def.h:942` |
| `quit_press_twice` | correct, **default `true`** | `configuration.c:1812`, `config.def.h:979` |
| `quit_on_close_content` | correct, 0 disabled / 1 enabled / 2 CLI only | `configuration.c:2421`, `menu/menu_defines.h:526-532` |
| `savestate_auto_save`, `savestate_auto_load`, `savestate_auto_index`, `savestate_thumbnail_enable`, `savestate_file_compression` | correct | `configuration.c:1789-1794` |
| `savestates_in_content_dir`, `sort_savestates_enable`, `sort_savefiles_enable`, `sort_savestates_by_content_enable` | correct | `configuration.c:1803-1808` |
| `state_slot` | exists, but reset to 0 on content load | `configuration.c:2703`, `command.c:1750-1752` |
| `stdin_cmd_enable` | correct | `configuration.c:2218` |
| `config_save_on_exit` | correct | `configuration.c:1813` |

## Risks

1. **`quit_press_twice` defaults to `true`**. It applies to stdin `QUIT`
   **and** `CLOSE_CONTENT` (`runloop.c:5851-5872`, `5893-5915`). A single
   command only shows "Press again..." for 3 s (`QUIT_DELAY_USEC`,
   `runloop.c:248`). Today's `rootfs/retroarch.cfg` does not set it, so the
   single `CLOSE_CONTENT` that r36s-sysmenu sends (`src/sysmenu/src/procs.rs:98`)
   most likely **does not close the game**. Set `quit_press_twice = "false"`.
2. **Identical commands collapse.**
   - All lines read in one poll set one bit. Five `STATE_SLOT_PLUS` lines
     that arrive together are one press.
   - The same command in **two consecutive polls** is seen as "held"
     (no new edge), so the second one is lost.
   - Everything written while RetroArch is SIGSTOPped is read in **one**
     poll after SIGCONT.
   - Fix: send repeated commands one at a time, with a gap of at least two
     frames (100 ms or more, which is safe on RK3326) after SIGCONT.
3. **Order within one frame** follows `runloop_check_state`, not the order
   of the lines:
   close (5842) -> quit (5880, **returns at once**) -> menu (6000) ->
   *(menu open: stop at 6529)* -> pause -> slot +/- (6886) ->
   save/load (7019).
   - `STATE_SLOT_PLUS` + `SAVE_STATE` in one write works: the slot changes
     first.
   - `SAVE_STATE` + `QUIT` in one write **loses the save** (QUIT returns
     first). It is harmless only if the auto save is what you want.
4. **With the RetroArch menu open**, `SAVE_STATE`, `LOAD_STATE` and
   `STATE_SLOT_*` are ignored (`runloop.c:6529-6531`). `LOAD_STATE_SLOT n`
   still runs (action map), and so do `QUIT` and `CLOSE_CONTENT`.
5. **`STATE_SLOT_MINUS` from 0 goes to -1 ("Auto")**. A `SAVE_STATE` there
   overwrites `.state.auto`.
6. **The slot can drift** from what the system menu tracks:
   - the SELECT+left/right hotkeys;
   - the Quick Menu slot setting;
   - `--entryslot`;
   - `savestate_auto_index`;
   - a dropped command (risk 2).
7. **Blocking tasks**: saves and loads are `TASK_TYPE_BLOCKING`. A
   `SAVE_STATE` sent while another blocking task (load, save, screenshot)
   is still running is **silently dropped** (`task_save.c:1198-1207`).
   Leave time after a load or save before the next one.
8. **Is it done?** No reply reaches the system menu (stdout is the log).
   - Completion of a `SAVE_STATE`: watch the state file's mtime, then the
     `.png` (written last).
   - Completion of a `QUIT`: the process exits.
9. **Lines**: end every command with `\n` and send it in **one** `write()`
   (under `PIPE_BUF`, so atomic). No `\r`, no trailing spaces, upper case.
   - Unknown lines are logged and ignored.
   - A bare `SHOW_MSG` reads out of bounds.
10. **stdin EOF / blocking**:
    - `read_stdin` loops until `read() <= 0`. This is safe only because
      stdin is non-blocking.
    - `O_NONBLOCK` is set on the **shared open file description** of the
      FIFO, so it also applies to the frontend's fd 3. This is harmless: the
      frontend never reads it.
    - EOF (no writer) just returns 0 each frame. The frontend holds the FIFO
      read-write, so EOF never happens.
11. **Polls per frame**: a core that calls `input_poll` more than once per
    `retro_run` clears the command bit before the hotkey check (the
    `memset` in `input_driver.c:6421`). **(inferred)** This is rare.
    Run-ahead replaces the extra polls with a null poll (`runahead.c:1098-1112`).
12. **The second SIGTERM** calls `exit(1)` without an auto save
    (`platform_unix.c:2723`).

## Recommendations for contracts C3/C4

### C3 (system menu -> RetroArch FIFO)

- **Load slot n**: `LOAD_STATE_SLOT n\n`. It is absolute, does not change
  the current slot, and works even when the RetroArch menu is open. Write it
  after SIGCONT, or before (it is a single line, so collapsing is not a
  problem).
- **Save slot n**: 1.22.2 has no `SAVE_STATE_SLOT`. The system menu keeps
  `cur` (0 at every game start; RetroArch is restarted for each game). After
  SIGCONT it sends `|n-cur|` single `STATE_SLOT_PLUS`/`MINUS` lines, about
  100 ms apart, and then `SAVE_STATE`. `SAVE_STATE` may be sent in the same
  write as the last step. Then `cur = n`. Rules:
  - limit the slots to 0..N and never go below 0;
  - remove the slot hotkeys (see C4) so that `cur` cannot drift.
  - Completion: the `.stateN` mtime changes, then `.stateN.png` appears.
- **Slot preview**: `<rom dir>/<rom name>.state.png` (slot 0),
  `...stateN.png`, `...state.auto.png` ("Resume"). This holds only with
  `sort_savestates_enable = "false"`. Otherwise the files are in the
  `<rom dir>/<core library_name>/` subfolder.
- **Quit game**: `QUIT\n` with `quit_press_twice = "false"`. RetroArch
  writes `.state.auto` (+ png) synchronously and then exits. Do not put
  `SAVE_STATE` in the same write.
- **Advanced**: `MENU_TOGGLE\n`. It works with every menu bind set to
  `nul`. Send it after SIGCONT.
- **Power off / Restart**: send `QUIT`, wait for RetroArch to exit (the
  auto save is done when the process is gone; use a timeout, for example
  10 s), then act. A single SIGTERM should give the same result
  **(inferred)**, but RetroArch must not be SIGSTOPped.
- **Sleep**: the safest choice is the same as above (`QUIT`, then sleep,
  then on wake Home with "Resume"). The alternative is `SAVE_STATE` to a
  chosen slot while RetroArch stays alive.
- **CLOSE_CONTENT**: replace it with `QUIT` (or set
  `quit_on_close_content = "1"`, which makes both equivalent).

### C4 (`rootfs/retroarch.cfg`)

```
stdin_cmd_enable = "true"
quit_press_twice = "false"
quit_on_close_content = "1"
savestate_auto_save = "true"
savestate_auto_load = "true"
savestate_auto_index = "false"
savestate_thumbnail_enable = "true"
savestates_in_content_dir = "true"
sort_savestates_enable = "false"
sort_savefiles_enable = "false"
menu_driver = "rgui"                     # not "null": MENU_TOGGLE needs it
input_menu_toggle_btn = "nul"
input_menu_toggle = "nul"
input_menu_toggle_gamepad_combo = "0"
input_quit_gamepad_combo = "0"
input_exit_emulator_btn = "nul"
input_exit_emulator = "nul"              # keyboard Esc by default
input_close_content_btn = "nul"          # or keep SELECT+START (it quits with quit_on_close_content = 1)
input_state_slot_increase_btn = "nul"    # the system menu owns the slot
input_state_slot_decrease_btn = "nul"
```

- SELECT+R1/L1 (save/load to the current slot) can stay. They act on the
  slot the system menu last selected.
- Fast forward (SELECT+R2) can stay.
- With `config_save_on_exit = "true"`, these values are written back to the
  user's `retroarch.cfg` at each quit. Nothing in the code above forces the
  defaults back.
