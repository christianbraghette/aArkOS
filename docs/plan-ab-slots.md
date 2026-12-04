# Plan: system slots A/B

Status: plan (2026-12-04), branch `worktree-ab-slots`. Nothing implemented yet.

## Goal

The system is updated as one immutable file, written next to the one in
use, and the firmware goes back to the old one by itself when the new one
does not start. Everything the system needs to run (kernel, initramfs,
modules, rootfs) is in that file, so they can never mix.

What stays outside the slots and keeps being updated in place, without a
way back (a failed write there means reflashing the card from a PC): the
loader (LOADER), the firmware (FIRMWARE) and the device trees (dtbs/).
They change rarely and the firmware does not depend on any slot.

`apk` no longer touches the kernel on the device: it is pinned already
(`build.sh`, `linux-stable=$KPKG`, because the extra modules in
`/lib/modules/$KVER/extra` are built for that exact version). With the
kernel inside the read-only slot, a kernel from apk would land in the
overlay where nothing starts it, with its modules shadowing the slot's.
The pin stays; the kernel changes only with a new system image.

## BOOT after the change

```
LOADER            (only after an update: written in front of BOOT, deleted)
FIRMWARE          firmware uImage, started by U-Boot
dtbs/             board trees, panel overlays, variants (as today)
config.txt        user settings (as today)
slot.txt          which slot boots (below)
SYSTEMA           system slot A: squashfs
SYSTEMA.txt       build.txt of the build in slot A (id, date, sums)
SYSTEMB           system slot B: squashfs (missing until the first update)
SYSTEMB.txt
logs/  README.txt  wipe.list  tweaks-*  recovery  wipe-*  splash.ppm
```

Gone: `extlinux/`, `SYSTEM`, `initramfs-stable`, `vmlinuz-stable`,
`config-*`, `rootfs.squashfs`, `build.txt` (replaced by `SYSTEMx.txt`).

BOOT grows from 1 GB to 2 GB (`FAT_SIZE_MB=2048`): one system is ~400 MB,
two are ~800 MB and need room to grow. Existing cards get reflashed
(alpha: no migration, ROOT starts right after p1).

## The slot image

One squashfs (zstd, as `rootfs.squashfs` today), no nesting:

```
/boot/Image          raw arm64 kernel (r36s-image.hook output, was /SYSTEM)
/boot/initramfs      the system's initramfs (was initramfs-stable)
/boot/config-*       kernel config
/lib/modules/$KVER/  modules, extra/ included
/...                 the rest of the rootfs, as today
```

No dtbs in the slot: the system already boots with the tree U-Boot gave the
firmware (`load_next` copies `/sys/firmware/fdt`, panel overlay applied,
then the cpu/gpu/undervolt edits), so dtbs/ stays on BOOT with the
firmware. While the system runs, BOOT is mounted on `/boot` and hides the
slot's `/boot`; the slot's kernel is still visible at `/media/root-ro/boot`.

## slot.txt

```
active=A      slot that last reached Home
try=B         slot on trial (empty: none)
tries=2       starts of the trial slot left
```

CRLF tolerated (edited on Windows). Written as `slot.txt.new` + rename.

### Firmware: which slot

1. `try` set and `tries` > 0: `tries` - 1, written and synced *before* the
   kexec, boot `try`.
2. `try` set and `tries` = 0: the trial never reached Home. Log
   `slot: B not confirmed, back to A`, clear `try`, boot `active`, and
   write a line for Settings to show (`slot-result`, as `tweaks-result`).
3. Otherwise boot `active`.

A slot is bootable only when both `SYSTEMx` and `SYSTEMx.txt` exist (the
.txt is written last by an update, deleted first, see below). If the
chosen slot isn't bootable, use the other one and log it.

### System: confirming

`rootfs/frontend`, where it confirms the tweak trial before Home: if the
command line has `r36s.system=X` and `slot.txt` has `try=X`, then
`active=X`, `try=` empty. Shared helper `/usr/libexec/r36s/slot`
(`confirm`, `status`), used by the frontend and Settings.

Two tries and not one: a power cut during the first start of a new
system should not throw it away.

## Firmware changes (`firmware/`)

- `config.fragment`: `CONFIG_BLK_DEV_LOOP`, `CONFIG_SQUASHFS`,
  `CONFIG_SQUASHFS_ZSTD` (zstd decompression is already in for the
  initramfs). busybox-static already has `losetup` and `mount -o loop`.
  Note the uImage size before/after.
- `load_next`: in place of the extlinux entry, the slot.
  `mount -o loop,ro $B/SYSTEMx /slot`, then
  `kexec -l /slot/boot/Image --initrd=/slot/boot/initramfs`, the same dtb
  handling as today, and `--append` from a fixed command line in the
  firmware (today's APPEND of `alpine`) plus `r36s.system=X` and
  `r36s.firmware`. Then `umount /slot`. kexec has copied everything into
  RAM at `kexec -l`, so the slot does not need to stay mounted. Keep the
  background preload.
- The kernel command line: today the user can edit it in extlinux.conf.
  It moves to `config.txt` as an optional `cmdline_extra=` line appended
  to the fixed one (for `console=tty1`, `r36s.nooverlay`, `r36s.shell`).
- Boot menu (VOLUME UP): the two slots, `System A - <id> <date>` /
  `System B - ...`, with the active one marked. Choosing one boots it once
  without changing `slot.txt`.
- Recovery menu: "Boot menu" stays; a new item "Switch system (A/B)"
  makes the other slot `active`, if it is bootable.
- `apply_update`: still moves the staged base files (FIRMWARE, dtbs, README,
  wipe.list, LOADER) into place. The slot is no longer part of it.
- Gone: all the extlinux helpers (`default_label`, `list_entries`,
  `entry_get`), `CONF`, `r36s.next=` becomes `r36s.next=A|B`.

## U-Boot (`bootloader/`)

Drop the extlinux fallback (U-Boot booting extlinux.conf when FIRMWARE is
missing): there is no extlinux.conf anymore, and FIRMWARE is required.

## Initramfs (`rootfs/init`)

- Slot from `r36s.system=X` on the command line. Without it (should not
  happen: only the firmware starts the system), `fail`.
- Step 4: `mount -t squashfs -o loop,ro $B/SYSTEMX $RO` (was
  `$B/rootfs.squashfs`).
- Step 5: the upper layer per slot, `ROOT:/overlay-X/{upper,work}` (see
  "Overlay").

## Overlay: one upper layer per slot

The upper layer holds what was changed on top of one exact system (Settings,
RetroArch's config, Wi-Fi networks, extra apk packages). On top of another
system it can break things (a file that the new rootfs changed, kept
in its old form). So:

- `ROOT:/overlay-A`, `ROOT:/overlay-B`.
- An update copies the running slot's upper into the new slot's
  (`cp -a`, after removing the target), so settings carry over. A
  rollback finds the old slot's upper untouched: the device is exactly
  as it was before the update.
- Not enough room on ROOT for the copy: the update fails with a clear
  message before touching anything.
- `wipe-system` formats ROOT: both uppers go.
- Games, saves and BIOS files are on EASYROMS and are not affected.

## Update (`rootfs/r36s-update`, `build.sh`)

The zip keeps its name and place (`EASYROMS:/updates/*.zip`). Content:

```
SYSTEM            the slot image (squashfs), written as SYSTEMx
FIRMWARE  LOADER  dtbs/  README.txt  wipe.list
build.txt         id, date, SHA-256 of every file above
```

The zip stores SYSTEM without compressing it again (`zip -0` for that
file: it is already zstd).

Install, in the running system, to the other slot X:

1. Check the zip as today (newest build, its id against
   `SYSTEMx.txt` of the active slot, room on BOOT for SYSTEM plus the base
   files).
2. `rm -f $B/SYSTEMX.txt` (slot X no longer bootable), then
   `unzip -p zip SYSTEM > $B/SYSTEMX`, sync, SHA-256 against build.txt.
   Slot X is not in use, so nothing needs the firmware here.
3. Copy the upper layer (Overlay above).
4. Base files: unpacked into `BOOT:/.update` + `.ready` as today; the
   firmware moves them at the next start (`apply_update`).
5. `SYSTEMX.txt` = the zip's build.txt, then `slot.txt`: `try=X`, `tries=2`.
   Sync, delete the zip, reboot.

A power cut at any step before 5 leaves the active slot booting as if
nothing happened; a half-written SYSTEMX has no .txt and is never booted.
The next update overwrites it.

Settings > System > Update (`src/sysmenu/src/update.rs`): the installed
build is `SYSTEMx.txt` of the running slot (`r36s.system=`), not
`/boot/build.txt`. Settings > About shows the slot letter too, and the
other slot's build ("previous system").

## Build (`build.sh`)

- `stage_rootfs`: no extlinux.conf; the image hook writes `/boot/Image`
  (rename in `rootfs/r36s-image.hook`); `/boot/initramfs` from mkinitfs
  (or renamed after it).
- `stage_image`: `mksquashfs` no longer excludes `boot/*`, only
  `boot/dtbs` and `boot/extlinux` (which are no longer made). The output
  is `SYSTEMA` on the FAT, with `SYSTEMA.txt` and `slot.txt` (`active=A`).
  No SYSTEMB in the card image.
- The update zip: the files above; build id over all of them (SYSTEM
  included).
- `FAT_SIZE_MB=2048`.
- README.txt: new BOOT table, boot menu text, update text.

## Steps

1. Firmware kernel: loop + squashfs; uImage size noted. Firmware boots a
   slot (`load_next`, fixed cmdline, `cmdline_extra=`), the initramfs
   mounts `SYSTEMx`; `build.sh` makes SYSTEMA. Only slot A, no slot.txt
   logic. Test: QEMU boot chain (virt), then a card.
2. `slot.txt`: firmware choice, trial counter, fallback; confirm in the
   frontend; `slot` helper. Test in QEMU with a broken slot B (e.g. a
   SYSTEMB whose initramfs `fail`s): two starts, then back to A.
3. Per-slot upper + copy on update.
4. `r36s-update` writes the other slot; zip format; Settings Update/About.
5. Boot menu and recovery item; U-Boot fallback removed; README.
6. Device tests: fresh flash, update A -> B, update B -> A, forced
   rollback, power cut while writing the slot, power cut during the first
   start of the new slot (one try left, still boots it).

Each step is a commit; quick tests for the firmware/init/build steps, the
QEMU UI suite only for the Settings step.

## Open points

- `tries=2`: or 3? Two means a power cut on the first start is survived.
- What counts as "started": Home reached (proposed). A crash later
  (in a game) does not roll back.
