# aArkOS plugins

A plugin adds things to the aArkOS menus: a tile in Settings with pages of
its own, an entry on the home row, a tile in the game menu. It never draws:
it says what is there and answers what happens. aArkOS draws everything,
so a plugin looks and sounds like the rest of the system.

Plugins are WebAssembly modules, run by an interpreter (wasmi) only while
one of their screens is shown, with a limit on the work each call may do
and on their memory. A plugin that goes wrong is switched off until the
menu closes, and the screen says so.

## Install one

Copy its folder to `EASYROMS/plugins/`:

```
EASYROMS/plugins/hello/
  plugin.toml   what it is and what it may do
  plugin.wasm   the module
  icons.txt     optional: its own 24x24 icons
```

## plugin.toml

```toml
name = "hello"                  # letters, digits, - and _ (up to 32)
version = "0.1.0"
description = "Says hello"
permissions = ["store"]         # what it may do; nothing listed, nothing given
slots = ["settings", "home"]    # where its items go
```

| permission | gives |
|------------|-------|
| `store`    | its own saved values (`/var/lib/r36s/plugins/<name>`) |
| `run`      | start one of its own programs (the screen is handed over, as for a game) |
| `files`    | read the games card (EASYROMS), never write it: `host::list`, `host::read` |
| `net`      | HTTP(S) GET: `host::http_get` (the menu waits for it: ask on a button press) |

Slots: `settings`, `home`, `game-menu`, `tools`, `about`. `home` and
`tools` belonged to the old home screen: Pegasus does not show them yet. Its own pages are
the slots `<name>/<page>`; they need not be listed.

## Programs

A plugin with the `run` permission can start programs it carries in its
folder: the reply `{"run": ["bin/scan", "--fast"]}` (in Rust:
`Reply::Run`) starts `EASYROMS/plugins/<name>/bin/scan --fast`. Only files
inside its own folder (a link out of it is refused), and only from
Settings over the home screen, never during a game. The home screen
(Pegasus) closes, the program gets the screen (it draws itself, a
640x480 DRM display, and reads the buttons from `/dev/input`), its
working directory is the program's folder, and the home screen comes back
when it exits. It must be built for
aarch64 Linux (static, or for Alpine's musl); its output goes to
`/run/r36s/program.log`.

## Write one in Rust

```sh
rustup target add wasm32-unknown-unknown
cd plugins/hello
cargo build --release --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/hello.wasm plugin.wasm
```

`src/plugin-sdk` (crate `aarkos-plugin`) has the types and the `export!`
macro; `plugins/hello` is a complete example. Any language that builds a
WebAssembly module works: the module exports `memory`, `alloc(len) -> ptr`,
`call(ptr, len) -> i64` (the reply: `ptr << 32 | len`) and optionally
`dealloc(ptr, len)`; messages and replies are JSON (docs/plan-pocket-ui.md,
"ABI"). The host functions it may import (module `env`) are listed in
`src/plugins/src/runtime.rs`.

Limits: each call may do about 20 million instructions and the module may
have 16 MB of memory; a file read or an HTTP body is at most 1 MB, and an
HTTP request gives up after 10 s without data.

## Icons

`icons.txt` uses the notation of aArkOS's own icons
(`src/ui/art/icons.txt`): `icon <name>`, then 24 rows of 24 letters from
the aArkOS palette (`k` outline, `w` snow, `p` pink, `o` peach, `g` gold,
`.` transparent, ...). An item's `icon` is one of these names or a
built-in one (`tools`, `settings`, `gba`, ...).
