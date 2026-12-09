# Plan: A/B slots

Status (2026-12-05), branch `worktree-ab-slots`: step 1 done and checked on the device (build dabd81b3a670): trial passed, trial failed -> rollback to B at the 3rd start, rollback logged at Home; U-Boot times unchanged (main_loop 0.99 s, kernel 1.43 s). Steps 2-6 written (GPT + FWA/FWB, system slots, overlay per slot, update, menus and Settings); step 7, the device tests, open. Open question for step 2: whether the boot ROM / miniloader minds a GPT without "uboot"/"trust" partitions.

Update (2026-12-09), branch `slot-squashfs`: a slot is now one partition holding one squashfs (SYSTEMA/SYSTEMB, 1 GB each) with everything: the firmware uImage (gzip), the device trees, the modules and the system. U-Boot reads them with `sqfsload` (measured: same time as the FIT, 0.34 s read + 0.30 s gunzip; see the measurements in the U-Boot notes). FWA/FWB, `fw.itb`, `fw-extract` and BOOT:/SYSTEMx are gone; the sections below are updated to it.

## Goal

An update is written next to the running system, never over it, and the
device goes back to the old one by itself when the new one does not reach
Home. A slot holds everything above the loader:

```
slot A = partition SYSTEMA (squashfs)  +  ROOT:/overlay-A
slot B = partition SYSTEMB (squashfs)  +  ROOT:/overlay-B
```

`SYSTEMx` is one squashfs with the firmware, the device trees, the
modules and the rootfs: they can never mix. Only the loader (TPL + miniloader, U-Boot,
BL31) stays a single copy, written in place by the firmware as today.

`apk` no longer touches the kernel on the device. It is pinned already
(`build.sh`, `linux-stable=$KPKG`: the extra modules are built for that
exact version); the kernel changes only with a new system image.

## The card

```
sector 0
├─ GPT (sectors 1-33)
├─ LOADER from sector 64 (as today)
├─ U-Boot environment, two copies (redundant), in the gap before p1
├─ p1 SYSTEMA  1 GB    squashfs written raw; a type of our own,
│                       "required": a PC gives it no letter
├─ p2 SYSTEMB  1 GB    same (empty until the first update)
├─ p3 BOOT     128 MB  FAT, visible on a PC
├─ p4 ROOT  2 GB   ext4      (first boot)
└─ p5 EASYROMS     exFAT     (first boot, rest of the card)
```

MBR -> GPT: five partitions. `sfdisk --label gpt` in `build.sh`;
`first_boot` (`rootfs/init`) appends p4/p5 with `sfdisk --append` and
moves the backup GPT to the end of the card (`--relocate gpt-bak-std`).
To check on the device first: the RK3326 boot ROM still finds the loader
at sector 64 with a GPT in front, and Windows gives SYSTEMA/SYSTEMB no letter.

### SYSTEMx (p1, p2)

One squashfs (zstd), written raw. GPT type
`E14F14DA-ADD3-4542-94ED-5BA4A7AFBE47` (ours), attribute
`RequiredPartition`. Besides the rootfs:

```
/firmware/FIRMWARE                          firmware uImage (gzip)
/firmware/firmware.txt                      what it was built from
/firmware/dtbs/rk3326-r36s-<family>.dtb     board trees
/firmware/dtbs/variants/<family>-<name>.dtbo board variants
/firmware/dtbs/overlays/<panel>.dtbo        panel overlays
/firmware/dtbs/board-ids.txt                board ID resistor ranges
/lib/modules/$KVER/                         the kernel's modules
```

U-Boot loads FIRMWARE and the trees with `sqfsload`; the firmware mounts
its own slot on `/fw` (modules, panel and board search, `kexec` of itself)
and the system's slot on `/media/root-ro`.

### BOOT (p3)

```
SYSTEMA.txt              build.txt of slot A's build: slot A bootable
SYSTEMB.txt              same for B (missing until the first update)
config.txt               user settings (as today), cmdline_extra= (new)
mipi-panel.dtbo          the panel of this device (was dtbs/mipi-panel.dtbo)
panel-ids.txt            learnt panel ids (was dtbs/overlays/panel-ids.txt)
LOADER                   only after an update, deleted once written
logs/ README.txt wipe.list tweaks-* recovery wipe-* no-frontend splash.ppm
```

Gone: `extlinux/`, `SYSTEM`, `initramfs-stable`, `vmlinuz-stable`,
`config-*`, `rootfs.squashfs`, `build.txt`, `.update/`. What the user or
the device writes stays on BOOT; what a build ships is in a slot.

## The slot image

```
/boot/Image          raw arm64 kernel (r36s-image.hook, was BOOT:/SYSTEM)
/boot/initramfs      the system's initramfs (was initramfs-stable)
/boot/config-*       kernel config
/lib/modules/$KVER/  modules, extra/ included
/...                 the rest of the rootfs, as today
```

No dtbs in it: the system boots with the tree U-Boot gave the firmware
(`load_next` copies `/sys/firmware/fdt`, then the cpu/gpu/undervolt edits),
and that tree comes from the same slot's FWx.

## Which slot: U-Boot bootcount

`CONFIG_ENV_IS_IN_MMC` (today `ENV_IS_NOWHERE`), on the boot card,
`CONFIG_SYS_REDUNDAND_ENVIRONMENT`, `CONFIG_BOOTCOUNT_LIMIT`,
`CONFIG_BOOTCOUNT_ENV`. Offsets: in the gap before p1, after the end of
the loader (check where trust.img ends; p1 starts at 32 MB).

Two copies, because U-Boot rewrites the whole environment at every save
and during a trial it saves at every start: a write cut by a power loss
leaves a bad CRC, and with one copy U-Boot would fall back to its built-in
default (`slot=A`), maybe a half-written A. With two, each save goes to
the older copy and a bad one is ignored: at worst the last save is lost.

```
slot=A                 slot to start
upgrade_available=0    1 = slot on trial
bootcount=0            starts of the trial slot (U-Boot counts and saves,
                       only while upgrade_available=1)
bootlimit=2
altbootcmd=            the trial failed: slot=<other>, upgrade_available=0,
                       bootcount=0, rollback=<failed slot>, saveenv, boot
rollback=              set by altbootcmd; read and cleared by the system
                       (logged, shown in Settings)
```

Built-in default environment: `slot=A`, `upgrade_available=0`.

The counter is U-Boot's, not the firmware's: a firmware B that does not
start at all still rolls back. That needs every failed start to become a
new start: the watchdog (already on) or the user powering off and on.

Confirming: `rootfs/frontend`, before Home (where it confirms the tweak
trial today): if `upgrade_available=1` and `slot` is the slot it runs
from (`r36s.system=`), `fw_setenv upgrade_available 0 bootcount 0`.
Shared helper `/usr/libexec/r36s/slot` (`confirm`, `status`, `switch`)
around `fw_printenv`/`fw_setenv` (built from our U-Boot tree, static;
`/etc/fw_env.config` with both copies), used by the frontend, Settings and
`r36s-update`. Several variables in one save: `fw_setenv -s -`, one
"name value" per line.

Only the slot variables are taken from the saved environment
(`CONFIG_ENV_WRITEABLE_LIST`, list in
`bootloader/0003-env-slot-variables.patch`): bootcmd, altbootcmd and the
rest always come from the U-Boot that runs, so a new loader is never
overridden by an environment an older one saved.

U-Boot puts the state it started with in the device tree:
`/chosen/aarkos,slot|trial|bootcount|rollback`. The firmware reads it
there (no tools needed to read); it needs `fw_setenv` only for the
recovery "Switch system" (step 6: a musl build then, the glibc static
one is 715 KB).

A slot is bootable only when `SYSTEMx.txt` exists (an update writes it
last and deletes it first). The firmware checks it: slot not bootable ->
the other one, logged.

## U-Boot (`bootloader/`)

`CONFIG_BOOTCOMMAND`: `sqfsload mmc ${d}:${slotpart}` (1 for A, 2 for
B) of `/firmware/FIRMWARE` and of the board `.dtb`/variant from
`/firmware/dtbs`, `config.txt` and `mipi-panel.dtbo` from `mmc ${d}:3`;
`fdt apply` as today. The panel search's `overlays/<panel>.dtbo`
(config.txt `panel=`) from the slot. `bootm` gunzips the uImage. Nothing
started on trial: `reset`, so bootcount reaches the limit. The
extlinux fallback (`bootflow scan`) is dropped: FIRMWARE is required.

## Firmware (`firmware/`)

- `config.fragment`: `CONFIG_BLK_DEV_LOOP`, `CONFIG_SQUASHFS`,
  `CONFIG_SQUASHFS_ZSTD`, `CONFIG_EFI_PARTITION` (GPT). busybox-static has
  `losetup` and `mount -o loop`. Note the uImage size before/after.
- Mounts BOOT (by label, as today) and unpacks its own FWx into `/fw`
  (`fw-extract`: the panel library and board trees of the panel/board
  search; the time it takes is logged).
- `load_next`: in place of the extlinux entry, the slot from `fw_printenv
  slot`: `mount -o loop,ro $B/SYSTEMx /slot`,
  `kexec -l /slot/boot/Image --initrd=/slot/boot/initramfs`, dtb as today,
  `--append` = the fixed command line (today's APPEND of `alpine`) +
  config.txt `cmdline_extra=` + `r36s.system=X r36s.firmware`; then
  `umount /slot` (kexec holds everything in RAM after `kexec -l`). Keep
  the background preload.
- Boot menu (VOLUME UP): `System A - <id> <date>` / `System B - ...`, the
  running one marked; boots the chosen one once, without changing the
  environment.
- Recovery menu: new "Switch system (A/B)": `slot=<other>` if bootable.
- `apply_update` and `.update/` go away. `loader_update` stays.
- Panel learning writes `BOOT:/mipi-panel.dtbo` and `BOOT:/panel-ids.txt`.
- Gone: extlinux helpers (`default_label`, `list_entries`, `entry_get`),
  `CONF`; `r36s.next=` becomes `r36s.next=A|B`.

## Initramfs (`rootfs/init`)

- Slot from `r36s.system=X`. Without it, `fail` (only the firmware starts
  the system).
- `mount -t squashfs -o loop,ro $B/SYSTEMX $RO` (was rootfs.squashfs).
- Upper layer `ROOT:/overlay-X/{upper,work}`.
- `first_boot`: GPT, p4/p5 after p3, backup GPT relocated.

## Overlay: one per slot, copied on update

Every change to the system (Settings, RetroArch config, Wi-Fi networks,
extra apk packages) is in the running slot's overlay. An update copies it
(`cp -a`, target removed first) into the new slot's overlay, so changes
carry over from update to update. A rollback finds the old slot's overlay
untouched: the device is exactly as before the update, without what a
broken new system may have written.

Not enough room on ROOT for the copy: the update fails before touching
anything. `wipe-system` formats ROOT (both overlays). Games, saves and
BIOS files are on EASYROMS.

(Stacked layers with a merge, no copy, were considered and dropped: a
merge tool with whiteout/opaque handling and power-cut recovery, for a
few MB saved.)

## Update (`rootfs/r36s-update`, `build.sh`)

Zip, same place (`EASYROMS:/updates/*.zip`):

```
SYSTEM      the slot squashfs (written raw onto SYSTEMx)
LOADER      the loader
README.txt  wipe.list
build.txt   id, date, SHA-256 of every file above
```

`SYSTEM` stored, not compressed again (`zip -0`, it is zstd already).

In the running system, slot A running, B written. No restart to install:
Settings > System > Update > Install runs `update install <zip>` in the
background (state in `/run/r36s/update.state`, shown live by the page):

1. Check the zip (its id against `SYSTEMA.txt`; SYSTEM fits in p2).
2. `rm -f $B/SYSTEMB.txt`: B no longer bootable.
3. `SYSTEM` -> `dd` onto p2 (SYSTEMB), read back, SHA-256.
4. `$B/SYSTEMB.txt` = the zip's build.txt; `/run/r36s/update.pending`.

At the next shutdown (Restart now, or any restart / power off), the stop of
the `r36s-update` service runs `update switch`, after Home and USB are
stopped, so the changes made after the install go along too:

5. `ROOT:/overlay-A` -> `ROOT:/overlay-B` (`cp -a`).
6. `LOADER`, `README.txt`, `wipe.list` onto BOOT (the firmware writes the
   loader at the next start, as today).
7. `fw_setenv slot B upgrade_available 1 bootcount 0`, sync, zip deleted.

A power cut before step 7 leaves `slot=A`: A starts as if nothing
happened, and the next install overwrites B.

Settings > System > Update (`src/sysmenu/src/update.rs`): installed build
= `SYSTEMx.txt` of the running slot. Settings > About: slot letter, the
other slot's build ("previous system"), and a rollback if `rollback=` is
set.

## Build (`build.sh`)

- `stage_rootfs`: no extlinux.conf; `rootfs/r36s-image.hook` writes
  `/boot/Image`; `/boot/initramfs`; `u-boot-tools` and `/etc/fw_env.config`.
- `stage_image`: `mksquashfs` keeps `boot/` (no dtbs, no extlinux in it).
  The slot squashfs (rootfs + `/firmware` + the kernel's modules) -> p1;
  BOOT with `SYSTEMA.txt`; GPT. `SLOT_SIZE_MB=1024`, `FAT_SIZE_MB=128`.
- U-Boot environment in the image: none (U-Boot starts from its built-in
  default, `slot=A`) or written with `mkenvimage` at both offsets.
- The update zip as above; build id over all its files.
- README.txt: card layout, boot/recovery menu, update.

## Steps

1. **U-Boot**: environment on the SD card, two copies, bootcount,
   `altbootcmd`; `fw_setenv` from the system. On the device: trial,
   confirmation, rollback (a slot that does not start), power cut during
   a save. Uses the current layout (both "slots" pointing to the same
   files) to test the mechanism alone.
2. **GPT + FWA/FWB**: card layout, bootcommand by `fwpart`, `first_boot`
   in GPT. On the device: boot ROM, Windows, first boot.
3. **System slot**: firmware kernel with loop + squashfs, `load_next`
   from `SYSTEMx`, initramfs mounts it, `build.sh` builds SYSTEMA.
   QEMU boot chain, then a card.
4. **Overlay per slot** + `slot` helper + confirmation in the frontend.
5. **Update**: `r36s-update` writes the other slot; zip format.
6. **Menus and Settings**: boot menu, "Switch system", Update/About;
   README.
7. **Device tests**: fresh flash, update A -> B, B -> A, forced rollback,
   power cut while writing the slot, during the first start of the new
   slot, during a U-Boot save.

One commit per step; quick tests for U-Boot/firmware/init/build, the QEMU
UI suite for step 6.

## Open points

- `bootlimit=2`, or 3.
- "Started" = Home reached: a crash later, in a game, does not roll back.
