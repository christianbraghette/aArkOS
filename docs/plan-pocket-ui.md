# The pocket UI: kit, screens, plugins

The look of aArkOS since 2026-11-30: handheld-menu pixel art in the sunset
colours of the splash. Mockups: [mockups/pocket/](mockups/pocket/) (drawn by
`tools/make-ui-mockups.py`; the same screens drawn by the real kit:
`cargo run -p ui --example pocket -- <dir>`).

## Rules of the look

- Every screen is drawn on a **320x240 logical canvas** and shown at 2x
  (`ui::pocket::paint::present`): one pixel size everywhere, no smooth
  scaling, no anti-aliasing.
- Colours come only from `rootfs/theme/aarkos.theme`; gradients are ordered
  dithering between two or three theme colours (`paint::Fill::gradient`).
- The font and icons are text files, `src/ui/art/font.txt` and `icons.txt`,
  read by `src/ui/build.rs` (into the binaries) and by the mockup script:
  the mockups and the device can't drift apart.
- The selected thing is the sunset (GOLD → PEACH → PINK) with NIGHT text;
  each system tints the information panel (`ui::pocket::look`).
- **Power:** nothing moves on its own. A screen is redrawn after a button
  that changed something, and for the clock (Home: every 30 s). No
  animation loop, no timer while idle.

## The kit (`src/ui/src/pocket/`)

| module     | what                                                          |
|------------|---------------------------------------------------------------|
| `art`      | font faces (Regular, Bold, Small), 24x24 icons, `Icon` (built-in or a plugin's `Pixmap`) |
| `paint`    | pixel-rounded shapes, dithered fills, `Frame`, background (wallpaper, vaporwave floor, snow), 2x present |
| `parts`    | stateless parts: tile, row, pill hints, status bar, bubble, scroll bars, segments, toggle, choice, carousel, toast, OSD |
| `page`     | the model: `Page` of `Item`s with a `Control`, `Layout` (Carousel, List, Grid, Dialog), `navigate` (the buttons), `Screen` trait, `Ui` (stack of screens, sounds, drawing) |
| `sound`    | menu blips (Move, Select, Back, Change, Error, Launch), synthesized, played through `aplay` so they pass the dmix |
| `registry` | slots filled by `Provider`s; `SlotScreen` shows a slot |
| `look`     | icon and accent colour of each ROM folder |

A program never handles the d-pad itself: it gives pages and answers
`Outcome`s (`Activate`, `Changed`, `Back`, `Key` for the buttons the page
doesn't use) with `Response`s (`Push`, `Pop`, `Toast`, `Select`, `App(..)`).
The same buttons and sounds everywhere follow from that.

Sounds: the `menu_sounds` setting (on by default; `r36s-settings set
menu_sounds 0`). One `aplay` process per blip, started by a button press:
the sound card is closed while nobody touches the buttons. `Launch` is
handed to `aplay` before Home exits (`Sounds::play_detached`).

## Status

- [x] Kit, with tests (`cargo test -p ui pocket`).
- [x] Home (`src/home/src/screens.rs`): home row, lists, X = play the last
      game again, L2/R2 by letter, home.state and the launch contract
      unchanged (tests/qemu/init-home expectations hold: A opens the first
      entry, DOWN + A launches the second game).
- [x] System menu (`r36s-sysmenu`, `src/sysmenu/src/session.rs`): one
      loop for every menu. Quick menu over Home (a List: Brightness,
      Volume, Settings, Power; the panel: clock, battery, levels); game
      menu (a 4-column Grid with its own `draw_info`: slot picture, slot
      choice with L1/R1, levels; Restart and Quit game want a second A);
      Settings (the `settings` slot: the built-in groups are the
      `system` provider, settings_ui.rs; Date and time is a page of
      choices and "Set the clock"); Power (a Dialog); the volume OSD and
      the performance overlay in the pocket font. Lease mode: a
      transparent logical layer on the overlay plane; borrow mode: the
      paused frame scaled down and veiled.
- [x] Settings › Tweaks (from phase4-boot, tweaks.rs): a tile and a page
      of the `system` provider; "Apply and test" asks for the request
      "reboot"; the test screen (tweak_test.rs) is a `well` on the veiled
      backdrop (`--preview <ppm> tweaks [0|1|2]`).
- [x] Removed `ui::widgets`, `ui::style`, `ui::font` (DejaVu, fontdue),
      `ui::pixelfont` (RGUI) and the `font` setting; the fonts are no longer
      installed. Home gets SIGUSR1 when `menu_sounds` changes (C8).
- [x] Plugin host (below): `src/plugins` (wasmi 2, manifest, JSON wire
      types, one `Provider` per plugin, loaded on first use), the SDK
      `src/plugin-sdk` (crate `aarkos-plugin`), the example `plugins/hello`
      (a Settings tile with its own page, an entry on the home row) and the
      authors' guide `plugins/README.md`. Wired into Home (the home row)
      and the system menu (Settings).
- [x] `{"run":[..]}` from a plugin: a program of its own folder (relative
      path, checked by the host and again by the frontend on the real
      path). Launch line `program<TAB><path>[<TAB><arg>...]` (C2), written
      by Home, or by r36s-sysmenu from Settings over Home (then SIGUSR2,
      as for "retroarch"); refused during a game. QEMU: init-frontend.
- [x] `files` (read /roms: `files_list`, `files_read`, on the real path)
      and `net` (`http_get` through busybox wget, 10 s timeout, 1 MB);
      big answers wait in the host for `result(out, cap)`.
- [ ] On the device: https through busybox wget (ssl_client and the CA
      bundle in the image).
- [ ] The system menu over a plugin's program (FN), on the device.
- [ ] On the device: the menus over a game on the overlay plane, the
      sounds through dmix while RetroArch is paused.

## Plugins (WebAssembly)

Goal: things people add (a weather tile, a scraper, a Wi-Fi tool, a
theme switcher) hook into the UI without touching aArkOS, and look like
the rest because **plugins never draw**: they declare items in slots and
answer events; the kit draws them.

**Runtime:** [wasmi](https://github.com/wasmi-labs/wasmi), an interpreter
in plain Rust (no JIT, small, builds static for musl). Plugins do little
work per event; an interpreter on the A35 is plenty, and it keeps the
binaries small. Each call runs with a fuel limit, so a plugin in a loop
can't freeze the menu; one that traps or runs out is disabled for the
session (and the toast says so).

**Where:** `EASYROMS/plugins/<name>/` (the user copies a folder):

```
plugin.toml    name, version, what it may do, its slots
plugin.wasm    the module
icons.txt      optional: its own 24x24 icons, same notation as ours
```

```toml
name = "weather"
version = "0.1.0"
# what it may ask for; nothing listed = nothing
permissions = ["store", "net"]
slots = ["home", "settings"]
```

**Permissions** (the host only gives what the manifest lists, and the
plugin's Settings page shows them):

| permission | gives |
|------------|-------|
| `store`    | its own key/value file (`/var/lib/r36s/plugins/<name>`) |
| `files`    | read-only access to the games card (`/roms`) |
| `run`      | `Request::Run`: start a program of its own folder (the screen is handed over, as for a game; over Home only) |
| `net`      | HTTP(S) GET through the host (busybox wget) |

**ABI** (one module = one `Provider` in the registry): JSON messages in
linear memory, so plugins can be written in any language with a small SDK
(a Rust crate `aarkos-plugin` first).

- the plugin exports `memory`, `alloc(len) -> ptr` and
  `call(ptr, len) -> u64` (result: `ptr << 32 | len` of a JSON reply);
- the host exports to it (`env`): `log(ptr, len)`, `store_get`,
  `store_set`, `now() -> i64`, `files_list`, `files_read`, `http_get` and
  `result` (each refuses, -1, what the manifest does not allow; the list
  and its signatures: `src/plugins/src/runtime.rs`);
- messages (host → plugin): `{"op":"items","slot":"settings"}`,
  `{"op":"info","slot":..,"id":..}`, `{"op":"event","slot":..,"id":..,
  "event":"activate" | {"changed": <control>}}`;
- replies: `[{"id":..,"label":..,"control":{"toggle":true},"icon":"tools",
  "order":1000, "help":..}]` for items, and for events `"none"`,
  `"refresh"`, `{"toast":..}`, `{"error":..}`, `{"open":{"id":..,"title":..,
  "layout":"list"}}`, `"close"`, `{"run":[..]}`.

Controls in JSON mirror `ui::pocket::page::Control` (action, open, choice,
toggle, level, info, detail, mark). Icons: a built-in name or one of its
`icons.txt`.

**Cost when idle: zero.** Plugins are loaded when a screen with their slot
opens and called only on that screen's events; nothing of theirs runs in
the background (a plugin that wants fresh data gets it when its screen
opens).

**Slots** (`ui::pocket::registry::slot`): `home` (after the systems),
`settings` (a tile → its own pages), `game-menu`, `tools`, `about`. Its own
pages are slots named `<plugin>/<page>`.
