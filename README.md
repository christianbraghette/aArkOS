# aArkOS

An operating system for the **R36S** retro handheld (Rockchip RK3326) built on
**Alpine Linux** with the mainline kernel from Alpine's `linux-stable`
package. Games run in **RetroArch** with the libretro cores packaged by Alpine,
so the kernel, the cores and the rest of the system update with `apk`.

> **Status: alpha.** Builds are not compatible with each other: always flash
> the full image or copy the whole update. Developed and tested on one clone
> board ("type 1", panel 8: ST7703 640x480).

## Features

- **Mainline kernel** (Alpine `linux-stable`) plus a handful of out-of-tree
  modules (MIPI-DSI panel driver, buttons, analog sticks, rumble).
- **Firmware/recovery** (`FIRMWARE`): a small kernel and initramfs started by
  U-Boot. It shows the splash and the charge screen and boots Alpine with
  kexec. It also has a boot menu (hold VOLUME UP), a recovery menu (hold
  VOLUME DOWN) and a display panel search (hold VOLUME UP + VOLUME DOWN).
- **Display panel library**: 21 panel overlays. The panel is detected from its
  controller ID, and `config.txt` can force one.
- **Home** (`aarkos-home`), the first screen: a simple folder launcher
  (Recents, then the systems that have games, then the games), Tools
  (system info, settings reset, restart, power off, recovery) and Advanced
  (RetroArch's own menu). Games run in RetroArch with its menu hidden; a
  game is saved when it is quit and resumes from there.
- **System menu** (press **FN**, also during a game): continue, save and
  load state, quit game, volume, brightness, performance profile,
  screenshot, sleep, restart, power off, reboot to recovery. It is drawn
  over whatever is on screen, without a compositor, and the game pauses
  while it is open.
- **Hotkeys**: VOLUME UP/DOWN = volume, FN + VOLUME = brightness, power key
  short press = sleep. In a game, hold SELECT: + START quit the game (back
  to Home), + R1/L1 save/load state, + R2 fast forward.
- **zram** compressed swap (512 MB, lzo-rle) for the 1 GB of RAM.
- **Logs** readable from a PC: `BOOT:/logs/boot.log` is a single timeline
  of the boot, from U-Boot to Home and the games.

## Repository layout

| Path | Contents |
|---|---|
| `build.sh` | builds the SD card image (run as root on Debian/Ubuntu or WSL2) |
| `bootloader/` | U-Boot patches, device tree and defconfig for the RK3326 handhelds |
| `kernel/dts/` | board families `rk3326-r36s-<family>.dts` (+ `-common.dtsi`), board variant overlays (`variants/`), display panel overlays (`overlays/`); see docs/boards.md |
| `kernel/modules/` | out-of-tree kernel modules (`panel-generic-dsi.c`, `Kbuild`) |
| `firmware/` | the firmware/recovery system: init, kernel config fragment, images |
| `rootfs/` | files installed into Alpine: init scripts, services, frontend, settings, RetroArch configuration, Tools |
| `src/` | aArkOS programs. Rust workspace (`Cargo.toml`): `ui/` (shared UI library: drawing, fonts, input, KMS), `home/` (Home, the launcher), `sysmenu/` (system menu). C: `gamepad/` (merged controller), `input/` (keys/PMIC helper, also in the firmware) |
| `tools/` | build helpers: splash, panel overlay import |
| `tests/` | `qemu/run.sh`: UI scenarios in QEMU with fake gamepad and display (frames saved as PNG, PASS/FAIL checks) |
| `art/` | design drafts for the splash and the RetroArch theme, with their scripts |
| `reference/` | reference device trees: the factory DTS (`original.dts`, the authoritative hardware description), earlier hand-made trees |
| `docs/` | plans and notes |
| `out/` | build output (not in git) |

## Building

The build has been used so far on WSL2 with Ubuntu 24.04, run as root:

```sh
sudo bash build.sh                     # all stages: uboot rootfs modules firmware image
sudo bash build.sh rootfs modules image   # only some stages
```

The work directory is `/root/r36s-build` (override with `WORKDIR=`); the
results are written to `out/`:

- `out/alpine-r36s.img`: the whole card (loader + BOOT partition)
- `out/alpine-r36s-update.zip`: the BOOT files, to update a card in place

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

## Installing

1. Write `out/alpine-r36s.img` to a microSD card (e.g. with balenaEtcher or
   Raspberry Pi Imager).
2. At the first boot, aArkOS creates two more partitions on the card:
   - **ROOT** (ext4, 2 GB): your changes to the system;
   - **EASYROMS** (exFAT, the rest of the card): games in `/roms/<system>`,
     BIOS files in `/roms/bios`, saves next to the games.
3. To update a card, copy the content of `alpine-r36s-update.zip` onto the
   BOOT partition, replacing the files. Your `config.txt`, boot entries,
   panel choice and logs are kept.

The `README.txt` on the BOOT partition explains its files, the boot and
recovery menus and the reset options (`wipe-system`, `wipe-games`).

## License

aArkOS is free software: you can redistribute it and/or modify it under the
terms of the **GNU General Public License version 3** or (at your option) any
later version. See [LICENSE](LICENSE).

Some files come from other projects and keep their original license, as
stated in their `SPDX-License-Identifier` header or below:

| Files | License | Origin |
|---|---|---|
| `kernel/modules/panel-generic-dsi.c` | GPL-2.0 | ArchR generic MIPI-DSI panel driver, based on the Rocktech jh057n00900 driver (Purism) |
| `kernel/dts/rk3326-r36s-*.dts*`, `kernel/dts/variants/` | GPL-2.0+ OR MIT | written for aArkOS from the factory device trees and Arch R's mainline trees, structure following mainline RK3326 trees |
| `kernel/dts/overlays/*.dtso` | GPL-2.0+ OR MIT | generated with ArchR's panel converter from vendor device trees |
| `bootloader/` | GPL-2.0+ (U-Boot) | U-Boot device trees and patches; `0001-*.patch` by Danil Zagoskin, recipe as in ArchR |
| `reference/` | vendor (decompiled DTBs; the Rockchip BSP trees they come from are GPL-2.0) | factory device tree and earlier trees, kept for reference only, not used by the build |

The kernel module is built as a separate module for the Linux kernel (GPL-2.0)
and is not combined with the GPLv3 programs. The images include the DejaVu Sans fonts (Bitstream Vera / DejaVu
license) for Home and the system menu; the Rust programs use crates under MIT/Apache-2.0
licenses (see `src/Cargo.lock`). The OS
images also contain Alpine Linux packages, each under its own license.

## Acknowledgements

aArkOS learned a lot from [ArchR](https://github.com/archr-linux/Arch-R),
[ROCKNIX](https://github.com/ROCKNIX/distribution) and
[dArkOS](https://github.com/christianhaitian/dArkOS), and it stands on
[Alpine Linux](https://alpinelinux.org), [U-Boot](https://u-boot.org),
[RetroArch and libretro](https://www.libretro.com). Home takes
ideas, but no code, from MinUI.
