# DRM lease + hardware plane for pop-ups over a running game

Phase 2 spike (agent E). The question: can aArkOS draw pop-ups (a volume
bar, a battery warning, a toast) over a **running** game with no copies and
no added latency? The idea is a DRM lease plus a plane of the display
controller that the game does not own.
Prototype: [`src/lease/`](../src/lease/README.md).

Every claim is marked **[verified]** (run or read in the source, the source
is given), **[QEMU]** (seen with vkms in QEMU, not on the R36S) or
**[inferred]**.

## 1. Summary

- The mechanism **works in QEMU** with the aArkOS kernel 7.3.6, vkms, the
  real build rootfs and the **real Alpine RetroArch 1.22** (gl driver, KMS
  context, Mesa GBM/EGL). The LD_PRELOAD shim hands the lease to RetroArch,
  RetroArch builds its EGL scanout buffers on it, and the lessor shows an
  ARGB bar on a plane that it kept, on the same CRTC. **[QEMU]**
- The R36S VOP (vopb, the one that drives the DSI panel) has **3 windows**:
  WIN0 primary, WIN1 overlay, WIN2 cursor. WIN1 and WIN2 take ARGB8888 with
  per-pixel, premultiplied alpha and cannot scale. That is enough for
  pop-ups. **[verified in the source]**
- **Recommendation**: go ahead, after one device test (section 8). Draw the
  pop-ups on the **cursor plane (WIN2)** through legacy SETPLANE, not on the
  overlay plane. A cursor-plane update is a "legacy cursor update": it is
  not synchronised with the game's page flips, so it can never make a game
  flip fail with `EBUSY`. A failed flip makes RetroArch leak a GBM buffer
  (section 6). Keep WIN1 as the fallback.
- r36s-sysmenu would become the lessor (DRM master for the whole session).
  It gives a lease to whatever owns the screen, Home or RetroArch.

## 2. The display hardware of the R36S

The panel is on DSI, driven by **vopb**. `kernel/dts/rk3326-r36s-common.dtsi` only
enables `&vopb` and `&vopb_mmu` (`&dsi`'s port goes to `dsi_in_vopb`/
`dsi_in_vopl`, but vopl stays `disabled` from `px30.dtsi`). So we have one
CRTC, `rockchip,px30-vop-big`. **[verified]**

Window data in our kernel source,
`/root/r36s-build/firmware/linux-7.3.6/drivers/gpu/drm/rockchip/rockchip_vop_reg.c`
(`px30_vop_big_win_data`, `px30_win{0,1,2}_data`; upstream:
[rockchip_vop_reg.c](https://elixir.bootlin.com/linux/latest/source/drivers/gpu/drm/rockchip/rockchip_vop_reg.c)):

| VOP window | DRM plane type | Formats | Scaling | Alpha |
|---|---|---|---|---|
| WIN0 | PRIMARY | `formats_win_full`: XRGB/ARGB/XBGR/ABGR8888, RGB/BGR888, RGB/BGR565, NV12/21/16/61/24/42 | yes (`px30_win_scl`), 1/8 to 8x | regs present, but the driver never blends win0 |
| WIN1 | OVERLAY | `formats_win_lite`: XRGB/ARGB/XBGR/ABGR8888, RGB/BGR888, RGB/BGR565 | **no** (`DRM_PLANE_NO_SCALING`) | per-pixel |
| WIN2 | CURSOR | `formats_win_lite` (same) | **no** | per-pixel |

- vopl (`px30_vop_lit`) would have a single WIN1 as primary. It is not used.
- Alpha (`rockchip_drm_vop.c`, `vop_plane_atomic_update`): for any window
  with index > 0 whose format has alpha, the driver programs
  `SRC_ALPHA_EN | SRC_COLOR_M0(ALPHA_SRC_PRE_MUL) | SRC_BLEND_M0(ALPHA_PER_PIX)`
  with `DST_FACTOR_M0(ALPHA_SRC_INVERSE)`. So ARGB8888 is
  **premultiplied**: the pop-up pixels must be multiplied by alpha first
  (`lease-demo.c` does it). **[verified]**
- No `zpos`, no `alpha`, no `pixel blend mode` properties. Only `rotation`,
  when the window has mirror bits, and px30 has none. The stacking order is
  fixed by the hardware: WIN0 < WIN1 < WIN2. **[inferred]** from the VOP
  layout and from the driver never programming a layer order for px30.
  To check on the device.
- The cursor plane is a full universal plane. SETPLANE/atomic can give it
  any size and position within the CRTC (`vop_plane_atomic_check` uses
  `drm_atomic_helper_check_plane_state`, `can_position = true`). The driver
  has `atomic_async_check/update` **only for the cursor plane**
  (`vop_plane_atomic_async_check`: `plane != crtc->cursor` gives `-EINVAL`). **[verified]**
- Buffers go through `vopb_mmu` (IOMMU), so a 640x40 dumb buffer needs no
  CMA. **[inferred]**

Rockchip's out-of-tree BSP kernels differ (they have zpos and more
windows). We run mainline, so the table above applies.

## 3. DRM lease rules (kernel 7.3.6, `drivers/gpu/drm/drm_lease.c`, `drm_auth.c`)

Kernel doc: [DRM lease uAPI](https://docs.kernel.org/gpu/drm-uapi.html#drm-leases),
[drm_lease.c](https://elixir.bootlin.com/linux/latest/source/drivers/gpu/drm/drm_lease.c). **[verified in the source]**

- `DRM_IOCTL_MODE_CREATE_LEASE` needs a master that is not itself a lessee
  (no sub-leases). `validate_lease()` needs **at least one CRTC and one
  connector**. If the lessor set `DRM_CLIENT_CAP_UNIVERSAL_PLANES`, it also
  needs **at least one plane**, listed explicitly. Without the cap, the
  kernel adds the CRTC's primary **and cursor** planes by itself
  (`fill_object_idr`). So to keep the cursor plane for ourselves, the lessor
  **must** set UNIVERSAL_PLANES and list the primary plane. Encoders cannot
  be leased; the lessee sees the encoders of its connectors.
- The lessee's fd is a clone of the lessor's file (`file_clone_open`) with
  a new `drm_master` whose `lessor` is ours. It is **master of its lease**
  while the lessor is the device's current master
  (`drm_is_current_master_locked`: `drm_lease_owner(master) == dev->master`).
  If the lessor stops being master (it drops master, or a VT switch), the
  lessees lose access too.
- `SET_MASTER` on a lessee fd returns **0** (it is already current
  master). `DROP_MASTER` on a lessee fd returns **-EINVAL** ("Attempt to
  drop lessee"). So the shim does not need to intercept master calls:
  RetroArch calls `drmSetMaster` at init (`drm_ctx.c:760`) and
  `drmDropMaster` at exit (`:651`), and ignores both results. Seen in QEMU:
  `drmSetMaster = 0`, `drmDropMaster = -1 (Invalid argument)`. **[QEMU]**
- Object checks: `_drm_lease_held_master()` returns true for the top-level
  owner. **The lessor can still use every object, leased ones included.**
  So it can put its own plane on the leased CRTC, read the CRTC and the
  planes, and GETFB2 the lessee's framebuffer. Framebuffer ids are not
  leasable objects, so GETFB2 with a handle works for the master or for
  CAP_SYS_ADMIN. The lessee only sees its own objects, plus encoders and fbs.
  **[verified + QEMU]** In QEMU the lessee saw 1 connector, 1 CRTC, 2
  encoders, 1 plane.
- A new non-master `open()` of card0 made while the lessor is master points
  at the lessor's master (`drm_master_open`). So the current
  `ui::kms::Borrowed` (its own `open`, GETCRTC, GETFB2, PRIME map) keeps
  working from any root process. **[inferred]** from the source;
  GETFB2 from the lessor fd was verified in QEMU (`handle 3 (borrowable)`).
- Revoking (`DRM_IOCTL_MODE_REVOKE_LEASE`) or the lessee closing every fd
  ends the lease. After a revoke the lessee's KMS ioctls fail with EACCES
  (they do not crash).

Known users of leases: the AGL
[drm-lease-manager](https://git.automotivelinux.org/src/drm-lease-manager/plain/README.md)
(daemon, one lease per connector, fd handed over a unix socket by
`libdlmclient`; "must be the only process to directly open the DRM device",
which is the same role we want for r36s-sysmenu); the Wayland
[`wp_drm_lease_device_v1`](https://wayland.app/protocols/drm-lease-v1)
protocol (VR headsets: SteamVR, Monado). Neither uses an LD_PRELOAD shim.
Their clients take the lease fd natively. We found no project that preloads
a lease into an unmodified app. **[verified, links]**

## 4. How the clients open the card

RetroArch 1.22.2, `gfx/drivers_context/drm_ctx.c` (`gfx_ctx_drm_init`) and
`gfx/common/drm_common.c`. Read at
[v1.22.2](https://github.com/libretro/RetroArch/blob/v1.22.2/gfx/drivers_context/drm_ctx.c). **[verified]**
- `dir_list_new("/dev/dri")`, then `open(gpu, O_RDWR)` for each entry until
  one works. Our shim catches `open` (RetroArch imports `open`, checked with
  `readelf` on the rootfs binary). A render node or panfrost's card node
  fails `drmModeGetResources` and RetroArch moves on.
- `drm_get_connector`: the first connected connector with modes.
  `drm_get_encoder`: **`connector->encoder_id`**, and the CRTC is
  `encoder->crtc_id`. **So the CRTC must already be lit when RetroArch
  starts.** On the device it always is (fbcon or the previous client).
  `lease-demo` lights it with a black frame if it is off (that happened
  in QEMU).
- `drmSetMaster`, then `gbm_create_device(fd)`. EGL uses the GBM platform.
  Frames go out with `drmModePageFlip(..., DRM_MODE_PAGE_FLIP_EVENT)`, a
  **legacy, non-blocking** flip. There is one `drmModeSetCrtc` at the first
  frame and one at exit, `drm_restore_crtc()` with the CRTC it found.
- GBM/EGL on a lease fd: Mesa only needs a KMS fd. `fstat`/`drmGetVersion`
  on the clone give the same device and driver ("rockchip", so kmsro) as
  card0. kmsro then opens panfrost's **render node** itself
  (`renderonly`); the shim leaves that alone. Buffers are imported into the
  lease fd by PRIME, and GEM handles are per file, so this is fine.
  In QEMU, Mesa used `kms_swrast` on vkms, and RetroArch printed
  `[KMS] New FB: 1024x768` and flipped on the lease. **[QEMU]** The kmsro +
  panfrost path is **[inferred]**, to be checked on the device.

SDL: the rootfs `libSDL2` is **sdl2-compat on SDL3 3.4**.
`src/video/kmsdrm/SDL_kmsdrmvideo.c` **[verified]**:
- it scans `/dev/dri/card*` with `open(device, O_RDWR | O_CLOEXEC)`
  (interposable; libSDL3 imports `open`). It loads libdrm/gbm with
  `dlopen`/`dlsym`, so a preload could **not** wrap the drm* functions, only
  libc calls. That is one more reason to rely on the kernel's master
  semantics and not on wrappers;
- `KMSDRM_Available`: `drmSetMaster` + `drmAuthMagic(fd, 0)`. AUTH_MAGIC
  needs DRM_MASTER, which the lessee is, so it does not return -EACCES and
  the device is accepted **[inferred]**;
- `KMSDRM_VideoInit` then tries `KMSDRM_DropMaster` ("for Vulkan"). On a
  lessee that is `-EINVAL`, so SDL **closes the fd** and reopens the
  card in `KMSDRM_GBMInit`. The shim simply gives it a new dup. **[inferred]**
- SDL uses **atomic** (with UNIVERSAL_PLANES) when it can. It looks for a
  cursor plane only for a mouse cursor; with the cursor plane not leased it
  has none (no mouse on the R36S anyway). RetroArch's `sdl2` video driver is
  not what aArkOS uses (`video_driver = "gl"`, `rootfs/retroarch.cfg`).

## 5. Design proposal

```
 r36s-sysmenu (started before the frontend, root)
   open card0, UNIVERSAL_PLANES, master for the whole session
   keeps: cursor plane WIN2 (pop-ups), [overlay WIN1 spare]
   leases: connector + CRTC + primary WIN0  ──fd──▶  the screen owner
                                                     (Home, or RetroArch via the shim)
```

- **Who holds master**: r36s-sysmenu. It is already a long-lived root
  daemon that owns the volume/brightness keys, so it is the right place to
  draw their pop-ups. It must start before the frontend (OpenRC
  `before`/`need` on the inittab frontend), open the card first and never
  drop master.
- **Getting the fd to the client**: a unix socket of the daemon (e.g.
  `/run/r36s/drm.sock`). The frontend asks for a lease
  (`lease\n` gives one fd with SCM_RIGHTS, the same pattern as
  drm-lease-manager). It then starts the client with the fd inherited and
  `AARKOS_DRM_LEASE_FD=<n>`:
  - RetroArch: `LD_PRELOAD=/usr/lib/libaarkos-lease.so` in `run-core`;
  - aarkos-home (Rust, `ui::kms::Output`): it takes the fd from the
    environment natively, no shim (a few lines in `kms.rs`).
  The frontend is a shell script, so it needs a tiny helper
  (`r36s-lease-exec <cmd>`: connects, receives the fd, sets the env,
  `exec`s). One lease per client run. The daemon revokes the previous
  lease before it creates a new one, so a crashed client can never keep
  the screen.
  A simpler variant for a first version: the daemon itself forks the client
  (like `lease-demo`). It does not fit the current frontend loop as well.
- **Pop-ups**: one ARGB8888 dumb buffer, about 480x48, on the cursor plane
  via legacy `drmModeSetPlane`. Show/hide/redraw cost one ioctl. Measured
  in QEMU: 2 to 28 ms *for the lessor*, which blocks only the daemon. The
  game is not blocked.
- **The existing pause-and-borrow menus keep working**: SIGSTOP the game,
  `Borrowed` (GETCRTC, GETFB2 of the primary plane's fb, map, draw, resume).
  The lessor and any root fd can still read and write the lessee's
  framebuffer (section 3). Later the full system menu could move to the
  overlay plane as well, so the game is no longer touched. That is not
  needed now.
- **Home**: Home's own SETCRTC and flip are fine on a lease. While Home runs,
  the daemon can show the same pop-ups over it.

## 6. Risks

1. **EBUSY on the game's flip (overlay plane only)**. A legacy SETPLANE on
   WIN1 is a normal atomic commit that pulls in the CRTC state. If the
   game's next non-blocking PageFlip arrives before that commit's
   `flip_done`, the kernel rejects it with `-EBUSY`
   (`drm_atomic_helper.c`, `stall_checks`: "[CRTC] busy with a previous
   commit"). RetroArch's `gfx_ctx_drm_queue_flip()` then returns false
   with `next_bo` still locked and never released (`drm_ctx.c`). After a few
   of these the GBM surface runs out of buffers and the game can freeze.
   **[verified in the source]**, not reproduced: 0 failures in 76 toggles
   at 100 ms in QEMU (T4).
   **Fix: use the cursor plane.** `drm_atomic_helper_update_plane()` sets
   `legacy_cursor_update` when the plane is `crtc->cursor`. The commit then
   completes `flip_done` at once ("Legacy cursor updates are fully
   unsynced"), and on the VOP it is a real async update when only the
   fb/position changes. **[verified]** T4 cursor: 0 failures. **[QEMU]**
   Hiding the cursor plane is a normal (non-async) commit, still with
   `legacy_cursor_update`, so it does not stall the game either.
2. **Hardware blending on the VOP** (WIN2 over WIN0, premultiplied alpha,
   position near the bottom) is the one thing QEMU cannot prove. vkms
   blends in software. The device test decides it.
3. **The VOP cursor window might be limited** in size or bandwidth. Some
   VOPs limit their cursor/lite windows. The driver sets no limit for px30
   **[verified]**. If WIN2 misbehaves, use WIN1 and keep risk 1 small:
   change the overlay only right after a game flip event (the daemon can
   sample the primary plane's fb id), or accept rare EBUSY.
4. **Mode changes**: the lessee can SETCRTC any mode of its connector. A
   pop-up larger than the new mode fails `check_plane_state`. The daemon
   must clip to the current mode (GETCRTC before each show). On the R36S
   there is one mode (640x480).
5. **Lessee crash**: its fds close, so the lease ends; the CRTC keeps the
   last frame until the next owner sets its own (then SETCRTC/flip by
   Home). The daemon should also revoke it. **[inferred]**
6. **Daemon crash**: the lessor's fd closes, the lessee loses master, and
   RetroArch's flips fail (the game freezes on screen) until RetroArch
   quits. The fbdev/fbcon restore runs on the last close. OpenRC must
   restart the daemon, and the frontend must get a new lease for the next
   client. That is a new single point of failure for the display, so the
   daemon must stay small and robust.
7. **Suspend/resume**: the daemon stays master across suspend, and the
   kernel restores the atomic state (including the cursor plane) on resume
   (`drm_mode_config_helper_resume`). **[inferred]** The pop-up must be
   hidden before suspending.
8. **VT switches / fbcon**: a lease is only valid while the lessor is
   master. Nothing in aArkOS switches VTs while a game runs. fbcon does not
   take the display back while a master exists. **[inferred]**
9. **The shim** catches only libc `open*`. A client that opens the card
   through `fopen`, or musl-internal syscalls, would not get the lease. It
   would then fail (not master), which is safe. RetroArch, SDL3 and libdrm
   all use `open`. **[verified with readelf]** The shim must stay a musl
   build.
10. **sdl2/SDL3 drivers** (other emulators or ports, later) take extra
    steps (DropMaster, then reopen) that only work because the shim returns
    a new dup each time. **[inferred]**, test them when there is a user.

## 7. What was verified, and how

- Kernel facts: read in `/root/r36s-build/firmware/linux-7.3.6` (the same
  7.3.6 sources as the Alpine `linux-stable` 7.3.6 we ship; `boot/config`:
  `CONFIG_ROCKCHIP_VOP=y`, `CONFIG_DRM_ROCKCHIP=m`, `CONFIG_DRM_VKMS=m`).
- RetroArch/SDL facts: read at the tags above. `readelf` on the rootfs
  binaries shows RetroArch importing `open`, `drmSetMaster` and
  `drmDropMaster`, and libSDL3 importing `open`.
- `src/lease/qemu-test.sh`: the aArkOS kernel in QEMU `virt`, `vkms
  enable_overlay=1` (1 primary, 8 overlay, 1 cursor plane), the real
  `rootfs.squashfs`. Results:
  - T1: the shim redirected `open("/dev/dri/card0")`. The lessee saw only
    its objects, SETCRTC'd and page-flipped about 36/s (TCG). The overlay
    bar went on and off 4 times with SETPLANE ok, and the lessee kept its
    flip rate with the bar on. The debugfs atomic state showed **plane 35
    (primary) = lessee's XR24 fb, plane 40 (overlay) = lessor's AR24
    768x40 fb, both on crtc-0** at the same time. GETFB2 of the lessee's fb
    from the lessor gave a handle.
  - T2: without the shim the same client cannot modeset (EACCES, SET_MASTER
    EBUSY). So the shim is what makes it work.
  - T3: the real RetroArch with gl/KMS/EGL (Mesa 26.3.1 llvmpipe via
    kms_swrast) started on the lease (`[KMS] New FB`) and flipped while the
    bar was shown: 11 to 12 flips per 3 s, which is the speed of RGUI on
    llvmpipe under TCG. The debugfs state showed RetroArch's fb on the
    primary plane and the lessor's AR24 bar on the overlay plane at the
    same time. (It needs `ui_companion_enable = "false"` and
    `QT_QPA_PLATFORM=offscreen`, as `run-core` already does, otherwise
    the Alpine build's Qt companion aborts it.)
  - T4: bar toggled every 100 ms, overlay plane, then cursor plane: no
    lessee flip failed in either case, and no SETPLANE failed.
- **Not verified**: anything on the real VOP, panfrost/kmsro on a lease, a
  game core running (T3 ran RetroArch's menu without content), suspend.

## 8. The device test that decides it

See `src/lease/README.md`, "Test on the R36S". In short, with the frontend
off:

```sh
./lease-demo -p cursor ./lease-client 20       # 1. hardware blend on WIN2
./lease-demo ./lease-client 20                 # 2. same on WIN1
QT_QPA_PLATFORM=offscreen ./lease-demo -p cursor retroarch --verbose \
  --appendconfig /usr/share/r36s/retroarch-aarkos.cfg -L /usr/lib/libretro/gambatte_libretro.so <rom>
```

**Go** if, with RetroArch and a game: the bar blinks over the game, its dark
part is see-through (premultiplied alpha blended by the VOP), the game stays
at full speed (`lessee flips in the last 3.0 s` about 180 in both states,
no freeze after many toggles), and `aarkos-lease:` plus `borrowable` appear
in the log. **No-go / fallback** if WIN2 shows garbage or nothing: test
WIN1 (`-p overlay`). If neither blends, keep the pause-and-borrow menus.

## 9. Integration notes (not done in this spike)

- build.sh: build `src/lease` against musl (see the README; the cleanest
  way is to compile **inside build.sh's rootfs chroot** after an
  `apk add --virtual .lease-build build-base libdrm-dev linux-headers`
  and `apk del` afterwards, or in a separate Alpine chroot as
  `qemu-test.sh` does), then install `libaarkos-lease.so` to `/usr/lib/`
  (and `lease-demo` to `/usr/libexec/r36s/` while we experiment).
- r36s-sysmenu: take master at startup, own the lease socket, draw pop-ups
  on the cursor plane (raw ioctls as in `ui::kms`: CREATE_LEASE is
  `DRM_IOWR(0xC6, struct drm_mode_create_lease)`, REVOKE is `0xC9`).
- `rootfs/run-core`: `LD_PRELOAD` + `AARKOS_DRM_LEASE_FD`; `rootfs/frontend`
  gets the lease for each client; `ui::kms::Output` takes
  `AARKOS_DRM_LEASE_FD` natively.
- tests/qemu: the vkms + squashfs boot in `src/lease/qemu-test.sh` could
  become a scenario (it runs the real RetroArch, which bochs + fakera
  cannot).
