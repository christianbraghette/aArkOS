# archr-launcher on aArkOS

[archr-launcher](https://github.com/archr-linux/archr-launcher) is ArchR's
game launcher (Rust + SDL2, GPL-2.0-or-later): menus, settings, scraping,
RetroAchievements, themes, modules. aArkOS runs it as an optional UI in
place of Home (aarkos-home), with its code unchanged as far as possible, so
that both projects share one launcher.

## Source

- Our fork: a checkout next to this repository (`../archr-launcher`),
  branch `aarkos`, remote `upstream` = archr-linux/archr-launcher.
  aArkOS changes go there as small commits that upstream could take.
- Built by `tools/archr-launcher.sh` (sourced by build.sh) inside the
  rootfs chroot: Alpine's cargo, musl and SDL2 (dynamic; Alpine's `sdl2` is
  sdl2-compat on SDL3). Cached per commit in `$W/archr-launcher/<commit>/`.

## The ArchR compatibility layer (`rootfs/archr/`)

The launcher expects ArchR's system. aArkOS provides the parts it uses:

| ArchR | aArkOS |
|---|---|
| `/usr/share/archr/systems.cfg` (es_systems XML) | generated from `rootfs/systems.list` by `tools/make-archr-systems` |
| `/usr/bin/runemu.sh ROM -PSYS --core=C ...` | `rootfs/archr/runemu.sh`: `run-core C ROM` |
| `/storage/roms` | symlink to `/roms` (EASYROMS) |
| `/storage/.config`, `/storage/.cache` | directories on the ROOT overlay |
| `/etc/profile.d/001-functions` (`get_setting`) | `rootfs/archr/functions`, same `system.cfg` file |
| `systemctl poweroff/reboot/suspend/start/stop` | `rootfs/archr/systemctl` on OpenRC and our helpers |
| sway + Wayland, PulseAudio | SDL KMS/DRM (through the sysmenu DRM lease), ALSA |
| SDL-GameControllerDB | `rootfs/archr/gamecontrollerdb.txt` ("R36S Gamepad") |
| `archr-launcher-session` (systemd) | `rootfs/archr/archr-frontend` on tty1 |
| `archr-osd` (Wayland OSD) | not used: r36s-sysmenu does volume, brightness and the menu |

## Choosing the UI

`ui=archr` in BOOT:/config.txt starts the launcher; without it, Home. If the
launcher quits 3 times in a row right after starting, Home takes over (the
launcher's last lines go to BOOT:/logs/boot.log, stage `archr`).

## Hooking it up (to do when no build is running)

1. build.sh: `. "$HERE/tools/archr-launcher.sh"` near the top, and
   `build_archr_launcher` in `stage_rootfs` after `build_rust`.
2. rootfs/frontend, after the lease-test block:

   ```sh
   if grep -qs '^ui=archr' /boot/config.txt && [ -x /usr/libexec/r36s/archr-frontend ]; then
   	/usr/libexec/r36s/archr-frontend
   fi
   ```

   (it returns only when the launcher keeps failing: Home follows)
3. rootfs/config.txt: document `ui=archr`.

## Not working yet

- Netplay, Moonlight, Wi-Fi (`wifictl`), Bluetooth, updates (`archr-update`),
  backups, MangoHud: ArchR programs that aArkOS does not have. The launcher
  shows the pages; their actions fail. To hide or port, in the fork.
- Emulators other than RetroArch: aArkOS has only RetroArch cores.
- Recents and the game perf line of Home's frontend loop.
