# aArkOS

<p align="center">
  <img src="docs/images/splash.png" width="480" alt="aArkOS boot splash: the name in pixel letters over a mountain at sunset, reflected in a lake">
</p>

An operating system for the **R36S** retro handheld (Rockchip RK3326) built on
**Alpine Linux** with a mainline kernel (the version and drivers of Alpine's
`linux-stable`). Games run in **RetroArch** with the libretro cores packaged by Alpine.

> **Status: alpha.** Builds are not compatible with each other: always flash
> the full image or copy the whole update. Developed and tested on one clone
> board (clone v12 (v1), panel 8: ST7703 640x480). See
> [docs/known-issues.md](docs/known-issues.md).

## Features

- **Mainline kernel**, one for the firmware and the system: small, with the
  boot's drivers built in, and every driver of Alpine's `linux-stable` for
  hardware the console has or can be plugged into it as a module (the build
  fails if a USB, HID or SDIO device is lost), plus the panel and gamepad
  drivers and Xbox and Switch controllers.
- **Firmware/recovery** (`FIRMWARE`): that kernel with its initramfs, started
  by U-Boot. It shows the splash and the charge screen, then mounts the
  system and switches to it. It also has a boot menu (hold VOLUME UP), a recovery menu (hold
  VOLUME DOWN) and a display panel search (hold VOLUME UP + VOLUME DOWN).
- **Display panel library**: 21 panel overlays. The panel is detected from its
  controller ID, and `config.txt` can force one.
- **Home screen**: [Pegasus Frontend](https://pegasus-frontend.org/),
  built from source, with an aArkOS theme (recently played, the systems
  that have games, favourites, Settings; `rootfs/pegasus/README.md`).
  Games run in RetroArch with its menu hidden; a game is saved when it is
  quit and resumes from there.
- **System menu** (press **FN**, or hold the power key anywhere): Sleep,
  Settings, Restart and Power off (these two ask for a second A). In a game
  FN opens the game menu: continue, save and load state (slots with a
  picture), restart, quit game, RetroArch's options, Settings and Power
  (the system menu). It is drawn on a hardware plane over whatever is on
  screen (DRM lease, no compositor), and the game pauses while it is open.
- **Settings**: display (brightness, screen off after, dim), sound (volume,
  menu sounds), system (performance profile, sleep after, power key,
  performance overlay, USB to a computer, date and time, update), network (Wi-Fi), tweaks,
  emulation (RetroArch's settings, reset them), about (version, kernel,
  card, battery, memory, temperature).
- **Performance**: CPU up to 1512 MHz (the RK3326's rated maximum), GPU up
  to 600 MHz, memory up to 786 MHz, each with the voltage it needs on a
  shared logic rail; three profiles (Powersave, Balanced, Performance) and a
  performance overlay over the games (CPU, GPU, memory, temperature, power).
- **Tweaks** (Settings > Tweaks, or `config.txt`): memory, CPU and GPU top
  speeds (overclocks included), CPU and logic undervolt. New values are a trial: after a
  restart a five-minute test (CPU, GPU and memory under load, memory test,
  memory speed changes) keeps them only if it passes, and a freeze puts
  the last good values back by itself.
- **Battery**: the Rockchip kernel's RK817 fuel gauge and charger drivers
  on the mainline kernel (a smoothed %, full-charge and rest calibration,
  charging at up to 2 A), in Alpine and on the charge screen alike; the
  console powers off by itself when the battery runs out. See
  [docs/battery.md](docs/battery.md).
- **Board families**: one mainline device tree per family of R36S boards
  (clone, original, Soysauce), variant overlays, both card slots; see
  [docs/boards.md](docs/boards.md).
- **Hotkeys**: VOLUME UP/DOWN = volume, FN + VOLUME = brightness, power key
  short press = sleep. In a game, hold SELECT: + START quit the game (back
  to the home screen), + R1/L1 save/load state, + R2 fast forward.
- **USB to a computer** (Settings > System, off by default): with a cable
  from the OTG port to a computer, the games card and the logs show up as
  a phone's files do (MTP, no driver needed), and/or a console on a USB
  serial port (a login as root). On the clone board the cable decides
  between host and device; on the original and Soysauce boards USB
  adapters do not work while it is on. See [USB to a computer](#usb-to-a-computer).
- **Wi-Fi** (Settings > Network) on a USB adapter in the OTG port (the
  R36S has none built in; drivers and firmware for the common Realtek,
  MediaTek and Atheros adapters are in the image): the networks around, a
  password typed on the on-screen keyboard the first time, saved networks
  joined by themselves, forget one to type its password again.
- **zram** compressed swap (512 MB, lzo-rle) for the 1 GB of RAM.
- **Logs** readable from a PC: `BOOT:/logs/boot.log` is a single timeline
  of the boot, from U-Boot to the home screen and the games; a kernel panic or oops
  of the boot before is kept across a reset (`logs/pstore/`).
- **Watchdog**: the SoC's watchdog resets a console that hangs.

## Screenshots

Mockups of the Pocket UI (`tools/make-ui-mockups.py`): every screen is
drawn in 320x240 pixel art with the system's own font, icons and colours,
and shown at 2x on the 640x480 panel. They are the design the UI kit
follows; a few things in them (colour and font settings, favourites)
are not built yet.

<table>
  <tr>
    <td><img src="docs/mockups/pocket/01-home.png" width="320" alt="Home: the selected system and its last played game, the systems in a row below"><br><sub><b>Home</b>: the systems with games, the last one played</sub></td>
    <td><img src="docs/mockups/pocket/02-games.png" width="320" alt="A system's game list with the selected game's details"><br><sub><b>Games</b>: a system's list</sub></td>
  </tr>
  <tr>
    <td><img src="docs/mockups/pocket/05-game-menu.png" width="320" alt="Game menu: save slot with its picture, resume, save, load, options, restart, quit game"><br><sub><b>Game menu</b> (FN in a game): save states with a picture</sub></td>
    <td><img src="docs/mockups/pocket/07-volume.png" width="320" alt="Volume pop-up and a save message over a running game"><br><sub><b>Pop-ups</b> over the running game</sub></td>
  </tr>
  <tr>
    <td><img src="docs/mockups/pocket/03-settings.png" width="320" alt="Settings tiles"><br><sub><b>Settings</b></sub></td>
    <td><img src="docs/mockups/pocket/04-settings-display.png" width="320" alt="Display settings: brightness, screen off after, dim"><br><sub><b>Settings &gt; Display</b></sub></td>
  </tr>
  <tr>
    <td><img src="docs/mockups/pocket/06-power.png" width="320" alt="Power menu: sleep, restart, power off"><br><sub><b>Power</b> (hold the power key)</sub></td>
    <td><img src="docs/mockups/pocket/08-kit.png" width="320" alt="The Pocket UI kit: fonts, icons, buttons, rows"><br><sub><b>The kit</b>: font, icons and components</sub></td>
  </tr>
</table>

## Repository layout

| Path | Contents |
|---|---|
| `build.sh` | builds the SD card image (run as root on Debian/Ubuntu or WSL2) |
| `bootloader/` | U-Boot patches, device tree and defconfig for the RK3326 handhelds |
| `kernel/dts/` | board families `rk3326-r36s-<family>.dts` (+ `-common.dtsi`), board variant overlays (`variants/`), display panel overlays (`overlays/`); see docs/boards.md |
| `kernel/build-kernel.sh`, `kernel/config/` | the kernel: Alpine's config, what is taken off it (`trim.config`), what is built in (`boot.config`); `kernel/check-aliases` checks that no device is lost |
| `kernel/modules/` | our kernel drivers: the panel driver, the gamepad, the memory and bus speed drivers, the battery (`rk817-bsp/`), and patches to in-tree drivers (`*.patch`) |
| `firmware/` | the firmware/recovery system: init, kernel config fragment, images |
| `rootfs/` | files installed into Alpine: init scripts, services, frontend, settings, RetroArch configuration, Tools |
| `src/` | aArkOS programs. Rust workspace (`Cargo.toml`): `ui/` (shared UI library: drawing, fonts, input, KMS, the egui front end), `sysmenu/` (system menu), `plugins/` (plugin host), `pegasus-art/` (the Pegasus theme's pictures). C: `input/` (keys/PMIC helper, also in the firmware) |
| `tools/` | build helpers: splash, panel overlay import |
| `tests/` | `qemu/run.sh`: UI scenarios in QEMU with fake gamepad and display (frames saved as PNG, PASS/FAIL checks) |
| `art/` | design drafts for the splash and the RetroArch theme, with their scripts |
| `docs/` | design notes and investigations (see Documentation below) |
| `out/` | build output (not in git) |

## Building

The build has been used so far on WSL2 with Ubuntu 24.04, run as root:

```sh
sudo bash build.sh                     # all stages: uboot rootfs firmware kernel image
sudo bash build.sh firmware kernel image   # only some stages
```

The work directory is `/root/r36s-build` (override with `WORKDIR=`); the
results are written to `out/`:

- `out/alpine-r36s.img`: the whole card (loader + BOOT partition)
- `out/alpine-r36s-update.zip`: the BOOT files, to update a card in place

Releases: pushing a tag `v*` runs `.github/workflows/release.yml`, which
builds everything on GitHub and makes a draft release with
`aArkOS-<tag>.img.zip` (the image, zipped) and `aArkOS-<tag>-update.zip`;
publish it by hand.

Host tools used by the build (not yet checked on a clean install): bash,
curl, git, make, gcc, `gcc-aarch64-linux-gnu`, `qemu-user-static` and binfmt
support (the Alpine root filesystem is prepared in an aarch64 chroot),
`device-tree-compiler`, `cpp`, bison, flex, bc, `libssl-dev` (U-Boot and the
firmware kernel), python3 with `python3-pil` and `fonts-dejavu-core`,
`squashfs-tools`, `dosfstools`, `mtools`, `fdisk` (sfdisk), cpio, xz-utils.
Rust: `build.sh` installs rustup for root when missing, then the stable
toolchain with the `aarch64-unknown-linux-musl` target; crates are pinned by
`src/Cargo.lock`.

Do not edit `build.sh` while a build is running: bash reads it while it runs.

Optional parts, off by default: `VULKAN=1` (PanVK, Vulkan on the Mali-G31)
and `MUPEN=1` (the Mupen64Plus-Next N64 core; N64 runs on parallel_n64
otherwise).

Tests:

```sh
cd src && cargo test                     # unit tests of the Rust programs (host)
sudo bash tests/qemu/run.sh all          # UI scenarios in QEMU (bochs display)
sudo QEMU_DISPLAY=vkms bash tests/qemu/run.sh all   # lease-mode scenarios
```

## Installing

1. Write `out/alpine-r36s.img` to a microSD card (e.g. with balenaEtcher or
   Raspberry Pi Imager).
2. At the first boot, aArkOS creates two more partitions on the card:
   - **ROOT** (ext4, 2 GB): your changes to the system;
   - **EASYROMS** (exFAT, the rest of the card): games in `/roms/<system>`,
     BIOS files in `/roms/bios`, saves next to the games.
3. To update a card, put `alpine-r36s-update.zip` (or the `-update.zip` of
   a [release](https://github.com/christianbraghette/aArkOS/releases)) in
   the `updates` folder of EASYROMS (*Games* over
   [USB to a computer](#usb-to-a-computer), or the card in a PC), then
   Settings > System > Update > Install. The card holds two systems, A and B
   (partitions `SYSTEMA` and `SYSTEMB`, each one squashfs with the
   kernel, the device trees, the firmware and the system): the update is written to the one not in use while you keep playing, checked
   against the zip's `build.txt` (SHA-256). The next restart
   (Restart now, or whenever you like) copies your changes to the system
   (`ROOT:/overlay-A` or `-B`) to it and starts it on trial. If it does not
   reach the home screen within two starts, U-Boot goes back to the previous system by
   itself. Settings > System > Update shows the build in use, the previous
   one and the one in `updates`; why an install failed is in
   `logs/boot.log`. The recovery menu (hold VOLUME DOWN at power on) can
   switch between the two systems. Your `config.txt`, panel choice, logs,
   games and saves are kept. Only the loader is a single copy, rewritten
   when it changes.

The `README.txt` on the BOOT partition explains its files, the boot and
recovery menus and the reset options (`wipe-system`, `wipe-games`).

## Performance and tweaks

The speeds, voltages and governors, how each tweak reaches the device tree,
the tweaks test and the thermal throttling are described in
[docs/performance.md](docs/performance.md). In short:

| `config.txt` key | Values | Default |
|---|---|---|
| `ddr` | 528, 666, 786, 924, 1032 MHz, `boot` (333) | 786 |
| `cpu_max` | 1512, 1560, 1608 MHz | 1512 |
| `gpu_max` | 400, 600 MHz | 600 |
| `cpu_uv` | 0-150 mV | 0 |
| `logic_uv` | 0-100 mV | 0 |

Settings > Tweaks writes them; a change made by hand in `config.txt` is a
trial too and is tested at the next start. `BOOT:/tweaks-result` says how
the last trial ended.

## Logs and troubleshooting

Everything is on the BOOT partition, readable from a PC:

- `logs/boot.log`: one timeline, seconds since power on, from U-Boot to the
  games (the boot before: `logs/previous/`). The tweaks test writes each
  step and a heartbeat every 5 s (temperatures, voltages, speeds) here, so
  the last line after a hang says where it stopped.
- `logs/system.log`: kernel messages of the firmware and of Alpine, and the
  system state 30 s after the boot (modules, regulators, memory speed
  statistics, GPIOs, storage).
- `logs/pstore/`: the kernel's dump of a panic or oops of the boot before,
  kept in RAM across a reset (a power off loses it). Alpine's kernel has no
  console record in pstore, so a hang without a panic leaves nothing here:
  the heartbeat in `boot.log`, or the serial console (`ttyS5`, 1500000
  baud), are what show it.
- `logs/retroarch.log`: RetroArch.

## USB to a computer

Settings > System > USB to a computer, then a cable from the OTG port (the
one for adapters, not the charging port) to the computer:

- **Files**: the console shows up as a portable device with two storages,
  *Games* (the EASYROMS card, `/roms`) and *Logs* (`BOOT:/logs`, read
  only). Windows, macOS (with an MTP app) and Linux need no driver.
- **Console**: a USB serial port (COMx on Windows, `/dev/ttyACM0` on Linux);
  open it with any terminal (PuTTY, `screen`, `picocom`) and press Enter
  for the login prompt (`root`, no password).
- **Files + console**: both, one device.

The console runs `rootfs/usb-gadget` (configfs gadget, `umtprd` for MTP).
The clone board follows its ID pin (OTG adapter = host, computer = device);
the original and Soysauce boards have no ID pin known, so the port is a
device while the setting is on and a host otherwise.

While a computer uses it, the console does not sleep (that would cut the
computer off, mid-copy): sleep, from the power key, the power menu or the
idle timer, turns the screen off and pauses the game, and the console
sleeps once the cable comes out. A press before that turns the screen back
on. With less than 20% of battery it sleeps all the same.

Limitations:

- **A computer does not charge the console.** Only the charging port
  charges. A computer's 5 V on the OTG port never reaches the PMIC's
  charger (measured on the clone: `PLUG_IN` stays 0, also with the RK817's
  OTG switch closed by hand), so the battery keeps discharging while the
  console is connected.
- **Clone, USB-C to USB-C cable:** seen by the computer only when it is
  plugged in before powering on; plugged in later, nothing happens (no
  reset either). A USB-A to USB-C cable works at any time.
- **Clone, 5 V out:** the port gives 5 V to a USB device only through an
  OTG adapter (its ID pin turns the RK817's boost on); with anything else
  on the port the boost is off, so the console's 5 V never meets a
  computer's. In sleep the port gives no 5 V: a Wi-Fi dongle or gamepad
  there connects again at wake up.
- **Original and Soysauce:** USB adapters (Wi-Fi, gamepads) do not work
  while USB to a computer is on.

Recovery: hold VOLUME DOWN while powering on (boot menu, board and panel
choice, wipe data, shell), or create an empty file named `recovery` on
BOOT. A black screen after the firmware: try `ddr=boot` in `config.txt`.

## Documentation

| Document | |
|---|---|
| [docs/known-issues.md](docs/known-issues.md) | problems not fixed yet, or not yet understood |
| [docs/performance.md](docs/performance.md) | speeds, voltages, profiles, tweaks and their test, throttling; the hangs under load |
| [docs/battery.md](docs/battery.md) | the fuel gauge and the charger: the Rockchip drivers, board values, compared with the other systems |
| [docs/boards.md](docs/boards.md) | the R36S board families, device trees, variants and panels |
| [docs/contracts.md](docs/contracts.md) | the interfaces between the home screen, the frontend, the system menu, RetroArch and the display |
| [docs/drm-lease.md](docs/drm-lease.md) | drawing over a running game with a DRM lease and a hardware plane |
| [docs/retroarch-notes.md](docs/retroarch-notes.md) | RetroArch internals aArkOS relies on (stdin commands, save states, hidden menu) |
| [docs/plan-pocket-ui.md](docs/plan-pocket-ui.md) | the Pocket UI plan |

## License

aArkOS is free software: you can redistribute it and/or modify it under the
terms of the **GNU General Public License version 3** or (at your option) any
later version. See [LICENSE](LICENSE).

Some files come from other projects and keep their original license, as
stated in their `SPDX-License-Identifier` header or below:

| Files | License | Origin |
|---|---|---|
| `kernel/modules/panel-generic-dsi.c` | GPL-2.0 | ArchR generic MIPI-DSI panel driver, based on the Rocktech jh057n00900 driver (Purism) |
| `kernel/modules/rk817-bsp/rk817_battery.c`, `rk817_charger.c` | GPL-2.0+, GPL-2.0-only | the Rockchip kernel's RK817 drivers (develop-6.12), changed for mainline as their headers list |
| `kernel/modules/*.c`, `*.patch`, `rk817-bsp/rk817_bsp_core.c` | GPL-2.0 | kernel modules and patches to Linux drivers; `rtl8xxxu.patch` holds ArchR's fixes, `dwc2.patch` ROCKNIX's |
| `kernel/dts/rk3326-r36s-*.dts*`, `kernel/dts/variants/` | GPL-2.0+ OR MIT | written for aArkOS from the factory device trees and Arch R's mainline trees, structure following mainline RK3326 trees |
| `kernel/dts/overlays/*.dtso` | GPL-2.0+ OR MIT | generated with ArchR's panel converter from vendor device trees |
| `bootloader/` | GPL-2.0+ (U-Boot) | U-Boot device trees and patches; `0001-*.patch` by Danil Zagoskin, recipe as in ArchR |

The kernel modules are built as separate modules for the Linux kernel
(GPL-2.0) and are not combined with the GPLv3 programs. The images include the DejaVu Sans fonts (Bitstream Vera / DejaVu
license) for the system menu; the Rust programs use crates under MIT/Apache-2.0
licenses (see `src/Cargo.lock`). The OS
images also contain Alpine Linux packages, each under its own license.

## Acknowledgements

aArkOS learned a lot from [ArchR](https://github.com/archr-linux/Arch-R),
[ROCKNIX](https://github.com/ROCKNIX/distribution) and
[dArkOS](https://github.com/christianhaitian/dArkOS), and it stands on
[Alpine Linux](https://alpinelinux.org), [U-Boot](https://u-boot.org),
[RetroArch and libretro](https://www.libretro.com).
