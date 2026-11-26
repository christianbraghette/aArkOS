# DRM lease spike: pop-ups over a running game

Experiment for Phase 2: a lessor process keeps DRM master and one extra
hardware plane, and gives the game (RetroArch) a **DRM lease** with only the
connector, the CRTC and the primary plane. The lessor draws pop-ups (volume
bar, ...) on its own plane; the display controller blends them over the
game. Nothing is copied and the game does not wait. Background, findings and
the design: [docs/drm-lease.md](../../docs/drm-lease.md).

| File | What it is |
|---|---|
| `aarkos-lease-preload.c` | `libaarkos-lease.so`, an LD_PRELOAD shim (in aArkOS: `/usr/lib/libaarkos-lease.so`). When `AARKOS_DRM_LEASE_FD` holds an inherited fd number of a DRM primary node, `open`/`open64`/`openat`/`openat64` (and glibc's fortify `__open_2`...) of the primary node of the **same device** (same `st_rdev`, e.g. `/dev/dri/card0`) return `dup(lease fd)`. Render nodes and other cards open normally. Quiet unless `AARKOS_LEASE_DEBUG` is set (lease-demo sets it): then it logs the first redirect to stderr. |
| `lease-demo.c` | The lessor. Becomes master, makes the lease, runs a command with the lease (shim preloaded), and shows/hides a semi-transparent ARGB8888 bar every 3 s on the plane it kept. It logs the lessee's page flips and checks GETFB2 on the lessee's framebuffer. When it exits it restores the CRTC. |
| `lease-client.c` | A small stand-in for RetroArch's KMS context (open card0, SETCRTC, PageFlip loop, drmSet/DropMaster). Use it to test without a GPU or a game. |
| `qemu-test.sh` | The whole mechanism in QEMU with `vkms`: the real build rootfs, the real RetroArch. |
| `Makefile` | Native build (Alpine/musl). |

## Production path (Phase 3)

In aArkOS the spike became the display path (docs/plan-phase3.md, C10 and
C11):

1. **r36s-sysmenu** is the DRM master. It listens on
   `/run/r36s/display.sock`; a client sends `lease\n` and gets `L` plus a
   lease fd (connector + CRTC + primary plane), or `E<message>\n`. The
   lease lives as long as that connection; a new request revokes the old
   lease.
2. **`aarkos-lease-run <command> [args...]`** (`src/leaserun`, static,
   `/usr/bin`) asks for the lease, clears FD_CLOEXEC on the lease fd and on
   the socket, sets `AARKOS_DRM_LEASE_FD=<fd>`, puts
   `/usr/lib/libaarkos-lease.so` first in `LD_PRELOAD` and execs the
   command. The command keeps the socket, so the lease ends when it exits.
   If the daemon does not answer (no socket, error, 2 s timeout) it logs a
   `lease` line to BOOT:/logs/boot.log and execs the command unchanged:
   the command opens card0 itself, as in Phase 2.
3. **Home** (`aarkos-home`, static: LD_PRELOAD can't reach it) takes the
   fd with `ui::lease::card_from_env()`, which `ui::kms::Output::open()`
   uses instead of opening card0.
4. **RetroArch** (musl-dynamic) opens `/dev/dri/card0`; the shim hands it
   the lease.

`rootfs/frontend` runs Home through `aarkos-lease-run`, `rootfs/run-core`
runs RetroArch (games and its own menu) through it; both run the program
directly when `/usr/bin/aarkos-lease-run` is missing.

## Build (musl, aarch64)

RetroArch on Alpine is musl-dynamic, so the shim **must** be built for musl
(a glibc `.so` will not load). This works: an Alpine edge aarch64 chroot in
WSL, run through `qemu-aarch64` binfmt (the same binfmt that build.sh sets
up). Its gcc 15 / musl / libdrm 2.4.13x match the device rootfs.

```sh
# once, as root in WSL (needs network)
A=/root/aarkos-lease-alpine
mkdir -p $A
curl -fsSL https://dl-cdn.alpinelinux.org/alpine/v3.24/releases/aarch64/alpine-minirootfs-3.24.4-aarch64.tar.gz | tar -xz -C $A
printf '%s\n' https://dl-cdn.alpinelinux.org/alpine/edge/main https://dl-cdn.alpinelinux.org/alpine/edge/community > $A/etc/apk/repositories
cp /etc/resolv.conf $A/etc/
chroot $A /sbin/apk add --no-cache build-base libdrm-dev linux-headers

# build
rm -rf $A/build && mkdir $A/build
cp src/lease/*.c src/lease/Makefile $A/build/
chroot $A /bin/sh -c 'cd /build && make'
ls $A/build/{libaarkos-lease.so,lease-demo,lease-client}
```

`qemu-test.sh` does both steps by itself. Other toolchains:
- `aarch64-linux-gnu-gcc` (glibc). Fine for a static test tool, wrong for
  the shim.
- `musl-gcc` and `zig cc` are not installed in this WSL. `zig cc -target
  aarch64-linux-musl -shared` would probably work too, but it is untested.
- build.sh's own rootfs chroot (`/root/r36s-build/rootfs`) has no
  compiler. Do not install one there: that folder is read only for us.

## Test in QEMU (no device)

```sh
MSYS_NO_PATHCONV=1 wsl.exe -u root -e bash -c 'cd /mnt/c/Users/chris/Desktop/aArkOS-worktrees/E-lease && bash src/lease/qemu-test.sh'
```

Needs a previous build.sh (kernel, modules, `rootfs.squashfs`). The script
boots the aArkOS kernel with `vkms enable_overlay=1`, mounts the real
rootfs, and runs T1 to T4 (see the script header). It prints PASS/FAIL. The
full log is in `/root/aarkos-lease-qemu/guest.log`.

## Test on the R36S (ssh, as root)

1. Copy the three binaries (from `/root/aarkos-lease-alpine/build`) to the
   device, for example `scp libaarkos-lease.so lease-demo lease-client root@r36s:/tmp/`.
2. Free the display. No other process may be DRM master. The frontend is
   respawned by inittab on tty1, so turn it off for one boot:
   ```sh
   touch /boot/no-frontend && reboot          # then ssh in again
   rc-service r36s-sysmenu stop               # it would SIGSTOP the game on FN
   ls -l /proc/*/fd 2>/dev/null | grep dri/card   # must list nothing
   ```
   (Undo afterwards: `rm /boot/no-frontend && reboot`.)
3. **Mechanism alone, no GPU**. You should see a moving bar plus, every 3
   s, a blue/dark semi-transparent bar near the bottom, blended over it:
   ```sh
   cd /tmp && ./lease-demo ./lease-client 20
   ./lease-demo -p cursor ./lease-client 20     # the same on the VOP cursor window (WIN2)
   ```
4. **The real thing**: a game under RetroArch.
   ```sh
   export QT_QPA_PLATFORM=offscreen   # as run-core: Qt must not abort RetroArch
   cd /tmp && ./lease-demo retroarch --verbose --appendconfig /usr/share/r36s/retroarch-aarkos.cfg \
       -L /usr/lib/libretro/gambatte_libretro.so "/roms/gb/<some game>.gb" 2>&1 | tee /tmp/lease.log
   ./lease-demo -p cursor retroarch ...           # second run, cursor plane
   ```
   Quit with Ctrl+C or the RetroArch quit hotkey. lease-demo stops
   RetroArch, revokes the lease and restores the console.
5. What to look for:
   - `aarkos-lease: open(/dev/dri/card0) -> dup of lease fd ...` (the shim
     worked);
   - the game runs at full speed and the bar blinks over it **without
     tearing or flicker of the game**. The bar's dark part must be
     see-through;
   - the `bar ON/OFF` lines: `SETPLANE ok`, and `lessee flips in the last
     3.0 s` around 180 (60 fps) in **both** states. If it drops while the bar
     is on, the VOP is not blending in hardware as we expect;
   - `GETFB2 of the lessee fb ...: 640x480 ... (borrowable)`: the current
     system menu's pause-and-borrow path still works with the lease;
   - RetroArch's log has no `[KMS]` errors, and the game does not freeze
     after a few toggles (see "EBUSY" in docs/drm-lease.md: the overlay
     plane can make a game page flip fail; the cursor plane should not);
   - `dmesg | tail` shows no `rockchip-vop` / IOMMU errors.
   - Send back `/tmp/lease.log` and `cat /sys/kernel/debug/dri/0/state`
     (run it while the bar is on).
