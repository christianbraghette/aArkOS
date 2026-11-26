# Phase 3 plan: the display through a DRM lease

Follows [plan-phase2.md](plan-phase2.md). The DRM lease worked on the R36S
(BOOT:/logs/lease-test.log, build ea1b70c22994; spike in
[drm-lease.md](drm-lease.md), tools in [src/lease/](../src/lease/README.md)):
- RetroArch ran on a lease with Mesa panfrost (Mali-G31);
- the extra planes took ARGB bars with 0 SETPLANE failures, and the game's
  flip rate did not change with the bar on or off;
- the **cursor plane** updates in about 0.2 ms; the **overlay plane** takes
  11–24 ms, because it waits for vblank.

The device also showed what is slow today. Opening a menu takes 310–350 ms,
and about 225 ms of that is `Borrowed::read`: reading the game's frame out
of write-combined memory with the CPU.

## Goals

1. **r36s-sysmenu owns the display.** It is DRM master from boot, and gives
   whoever is on screen (Home, RetroArch) a lease: connector + CRTC +
   primary plane.
2. **Menus on the overlay plane (WIN1).**
   - Full screen ARGB8888, premultiplied. The veil over the game is
     translucent NIGHT, blended by the VOP.
   - No `Borrowed::read`: opening a menu is pause + draw.
   - Closing = plane off: nothing to restore.
   - The game is still paused (SIGSTOP) while a menu is open, for its
     input.
3. **Pop-ups on the cursor plane (WIN2).** The volume and brightness bar
   appears over the running game **without pausing it**. Later: toasts such
   as low battery.
4. **Fallback:** if the daemon cannot be master, or the card has no
   overlay/cursor plane (QEMU bochs), it behaves as in Phase 2
   (pause + borrow).

## Contracts

**C10: lease service.** r36s-sysmenu listens on the unix stream socket
`/run/r36s/display.sock` (mode 0600).
- A client connects and writes `lease\n`.
- The daemon replies with one byte `L` and the lease fd as SCM_RIGHTS.
  The lease is connector + CRTC + primary plane, made with
  DRM_IOCTL_MODE_CREATE_LEASE (flags O_CLOEXEC; the client clears it
  itself if it execs).
- On failure the reply is `E<message>\n` and no fd.
- **The lease lives as long as the connection.** When the daemon sees EOF
  (the client and every process that inherited the socket have exited), it
  revokes the lease (DRM_IOCTL_MODE_REVOKE_LEASE).
- **One lease at a time.** A new request revokes the current one first: a
  stuck client can't keep the screen.
- **Between leases** the daemon shows the boot splash
  (`/usr/share/r36s/splash.ppm`) on the primary plane: at boot until Home,
  while a game starts, and when going down. It falls back to NIGHT if the
  splash can't be read. Never a frozen old frame, never the text console.
  (First NIGHT; changed after the device test, where blue showed between
  Home and a game.)
- **Power off / reboot from a game:** the splash goes on the overlay plane
  at once, over the game while it quits and saves its state.

**C11: lease clients.**
- `ui::lease::card_from_env() -> Option<std::fs::File>`: if
  `AARKOS_DRM_LEASE_FD=<n>` is set, the fd `n`, already open.
  `ui::kms::Output::open()` uses it instead of opening `/dev/dri/card0`.
  Home is a static binary, so LD_PRELOAD can't reach it; this is how it
  gets the lease.
- `aarkos-lease-run <command> [args…]` (`/usr/bin`, static):
  1. connects to C10 and gets the fd;
  2. clears FD_CLOEXEC on it and on the socket;
  3. sets `AARKOS_DRM_LEASE_FD`, and
     `LD_PRELOAD=/usr/lib/libaarkos-lease.so` (prepended to any existing
     value);
  4. execs the command.

  The socket stays open in the command, so the lease ends when it exits.
  If the daemon is unreachable, it execs the command unchanged and logs
  it (fallback: the command opens card0 itself).
- The frontend runs Home, RetroArch (run-core) and the RetroArch menu
  through `aarkos-lease-run`.
- The shim `src/lease/aarkos-lease-preload.c` ships as
  `/usr/lib/libaarkos-lease.so`.

**C12: planes.** `ui::kms` gets a `Planes` API for the master:
- find the overlay and the cursor plane of the CRTC;
- dumb ARGB8888 buffers;
- `show(plane, &Canvas, x, y, alpha_premultiply)` and `hide(plane)`, using
  legacy SETPLANE.

Menus: overlay plane at 0,0, 640x480. Pop-ups: cursor plane, only the
pop-up's rectangle.

## Steps

### 3.0 Main session (done)
- Reboot and power off show the splash at once (`/run/r36s/going-down`).
- `fsck.f2fs -a` on ROOT before mounting it.
- RetroArch notifications at scale 2.5.

### 3.1 Agents in parallel

**F: the daemon as display owner** (`src/sysmenu/**`, `src/ui/src/kms.rs`,
`src/ui/src/draw.rs` if needed)
- DRM master at start, kept for the whole session.
- The C10 server, polled in the daemon's loop.
- The C12 Planes API.
- Menus (quick, game, power, Settings) drawn on the overlay plane.
- The volume/brightness pop-up on the cursor plane without pausing tty1.
- `show_splash` on the primary plane.
- The fallback to the Phase 2 path, with a log line saying which path is
  used.
- The `menu timing` line stays: on the device "shown" must now be well
  under 150 ms.

**G: lease clients** (`src/ui/src/lease.rs` new, a new crate
`src/leaserun/`, `src/lease/**`, `rootfs/frontend`, `rootfs/run-core`)
- `ui::lease::card_from_env` (F calls it from `Output::open`).
- `aarkos-lease-run`.
- Frontend and run-core changes.
- The shim made production ready: quiet unless `AARKOS_LEASE_DEBUG`, and
  open/openat/open64/openat64 covered.
- Home needs nothing beyond `Output::open`.

**H: tests** (`tests/qemu/**`)
- A vkms variant of the harness (`QEMU_DISPLAY=vkms`): vkms with
  `enable_overlay=1` and `enable_cursor=1`, see `src/lease/qemu-test.sh`.
- Scenarios:
  - the daemon is master and gives leases;
  - Home runs on a lease;
  - fakera runs on a lease through the shim (fakera is dynamic glibc? see
    run.sh);
  - a menu is shown on the overlay plane (checked in
    `/sys/kernel/debug/dri/0/state`);
  - the pop-up appears on the cursor plane with the game NOT paused;
  - the lease is revoked when the client exits;
  - a second request revokes the first.
- All the existing scenarios keep passing on bochs (fallback path).

### 3.2 Integration (main session)
- Merge H, G, F.
- build.sh:
  - install `aarkos-lease-run` and `/usr/lib/libaarkos-lease.so`;
  - keep the lease-test tools.
- Run every scenario on bochs and on vkms, build, test on the device.

## Risks
- **The daemon becomes a single point of failure for the display.**
  supervise-daemon restarts it. Its lease dies with it, so Home exits on a
  DRM error and the frontend starts it again with a new lease; a game in
  RetroArch freezes until it is quit. That's acceptable in alpha; log it.
- **Overlay plane EBUSY** (docs/drm-lease.md §6): the game is paused while
  a menu is on WIN1, so there are no flips to collide with. Pop-ups use
  WIN2, which never makes a flip fail.
- **Suspend/resume with a lease:** the device must be tested (the VOP is
  re-enabled by the kernel; the planes the daemon showed must come back or
  be redrawn).
