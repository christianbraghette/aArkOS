#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# DRM lease spike in QEMU, as root in WSL/Linux:
#   bash src/lease/qemu-test.sh
#
# Boots the aArkOS kernel (aarch64 "virt") with the vkms virtual KMS driver
# (enable_overlay=1: primary + overlay + cursor plane per CRTC, like the
# R36S VOP), the real build rootfs.squashfs as a read-only disk (overlay +
# tmpfs on top, chroot), and runs in the guest:
#   T1  lease-demo + lease-client (RetroArch's KMS calls, no GPU) via the shim
#   T2  the same without the shim (-n): the client must NOT get the display
#   T3  lease-demo + the real RetroArch (gl driver, KMS context, Mesa
#       kms_swrast on vkms, menu without content) via the shim
#   T4  stress: bar toggled every 100 ms on the overlay plane, then on the
#       cursor plane; counts the lessee page flips that fail (EBUSY)
# While the bar is on, the kernel's atomic state (debugfs dri/0/state) is
# dumped: it shows the lessee's framebuffer on the primary plane and the
# lessor's ARGB bar on the overlay plane of the same CRTC.
# Output: PASS/FAIL lines, the full serial log in $LEASE_WORK/serial.log.
#
# Environment:
#   WORKDIR      build.sh's folder (default /root/r36s-build), read only:
#                kernel (rootfs/boot/SYSTEM), modules, busybox, rootfs.squashfs
#   LEASE_CHROOT Alpine edge aarch64 chroot used to compile against musl
#                (default /root/aarkos-lease-alpine, created when missing:
#                needs network and qemu-aarch64 binfmt, as build.sh)
#   LEASE_WORK   work folder (default /root/aarkos-lease-qemu), wiped
#   QEMU_TIMEOUT seconds (default 900)
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"
B="${WORKDIR:-/root/r36s-build}"
R="$B/rootfs"
A="${LEASE_CHROOT:-/root/aarkos-lease-alpine}"
W="${LEASE_WORK:-/root/aarkos-lease-qemu}"
TIMEOUT="${QEMU_TIMEOUT:-900}"
die() { echo "qemu-test.sh: $*" >&2; exit 2; }

for f in "$R/boot/SYSTEM" "$R/bin/busybox" "$B/kver" "$B/rootfs.squashfs"; do
	[ -e "$f" ] || die "$f missing: run build.sh once first"
done
command -v qemu-system-aarch64 >/dev/null || die "qemu-system-aarch64 not installed"
K="$(cat "$B/kver")"

# --- 1. compile against musl in the Alpine chroot (same as README.md)
if [ ! -x "$A/usr/bin/gcc" ]; then
	echo "qemu-test.sh: creating the build chroot $A"
	rm -rf "$A"
	mkdir -p "$A"
	curl -fsSL https://dl-cdn.alpinelinux.org/alpine/v3.24/releases/aarch64/alpine-minirootfs-3.24.4-aarch64.tar.gz |
		tar -xz -C "$A"
	printf '%s\n' https://dl-cdn.alpinelinux.org/alpine/edge/main \
		https://dl-cdn.alpinelinux.org/alpine/edge/community > "$A/etc/apk/repositories"
	cp /etc/resolv.conf "$A/etc/"
	chroot "$A" /sbin/apk add --no-cache build-base libdrm-dev linux-headers
fi
rm -rf "$A/build"
mkdir -p "$A/build"
cp "$HERE"/*.c "$HERE/Makefile" "$A/build/"
chroot "$A" /bin/sh -c "cd /build && make"

# --- 2. initramfs: busybox, modules, our binaries, the guest scripts
rm -rf "$W"
IR="$W/ir"
mkdir -p "$IR"/{bin,sbin,usr/bin,usr/sbin,lib,dev,proc,sys,sq,up,nr,lease}
cp "$R/boot/SYSTEM" "$W/Image"
cp "$R/bin/busybox" "$IR/bin/"
ln -s busybox "$IR/bin/sh"
cp "$R/lib/ld-musl-aarch64.so.1" "$IR/lib/"
M="lib/modules/$K"
mkdir -p "$IR/$M"
cp "$R/$M"/modules.* "$IR/$M/"
(cd "$R/$M" && cp --parents \
	kernel/drivers/gpu/drm/vkms/vkms.ko.gz kernel/drivers/gpu/drm/drm_shmem_helper.ko.gz \
	kernel/drivers/gpu/drm/clients/drm_client_lib.ko.gz kernel/drivers/gpu/drm/drm_kms_helper.ko.gz \
	kernel/drivers/gpu/drm/drm.ko.gz kernel/drivers/i2c/i2c-core.ko.gz kernel/fs/configfs/configfs.ko.gz \
	kernel/drivers/virtio/virtio_mmio.ko.gz kernel/drivers/block/virtio_blk.ko.gz \
	kernel/fs/squashfs/squashfs.ko.gz kernel/fs/overlayfs/overlay.ko.gz "$IR/$M/")
cp "$A/build/lease-demo" "$A/build/lease-client" "$A/build/libaarkos-lease.so" "$IR/lease/"

cat > "$IR/init" <<'EOF'
#!/bin/sh
# guest /init: vkms + the build rootfs (read only) as a chroot
/bin/busybox --install -s 2>/dev/null
export PATH=/usr/sbin:/usr/bin:/sbin:/bin
mount -t proc proc /proc
mount -t sysfs sys /sys
mount -t devtmpfs dev /dev
for m in virtio_mmio virtio_blk squashfs overlay; do modprobe $m; done
# enable_overlay: one OVERLAY plane per CRTC besides primary and cursor
modprobe vkms enable_overlay=1 enable_cursor=1
n=0; while [ ! -e /dev/vda ] || [ ! -e /dev/dri/card0 ]; do
	n=$((n + 1)); [ $n -gt 100 ] && break; sleep 0.1
done
mount -t squashfs -o ro /dev/vda /sq || echo "FAIL mount rootfs.squashfs"
mount -t tmpfs up /up
mkdir -p /up/u /up/w
mount -t overlay overlay -o lowerdir=/sq,upperdir=/up/u,workdir=/up/w /nr
for d in proc sys dev; do mount --bind /$d /nr/$d; done
mount -t debugfs debugfs /nr/sys/kernel/debug
mount -t tmpfs tmp /nr/tmp
mount -t tmpfs run /nr/run
cp /lease/lease-demo /lease/lease-client /nr/usr/local/bin/
cp /lease/libaarkos-lease.so /nr/usr/local/lib/
cp /lease/guest.sh /nr/tmp/
chroot /nr /bin/sh /tmp/guest.sh
echo TEST-DONE
poweroff -f
EOF
chmod 755 "$IR/init"

cat > "$IR/lease/guest.sh" <<'EOF'
#!/bin/sh
# guest tests, inside the rootfs chroot
export PATH=/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin HOME=/root
export AARKOS_LEASE_PRELOAD=/usr/local/lib/libaarkos-lease.so
mkdir -p /root
dmesg -n 1
check() { if eval "$2"; then echo "PASS $1"; else echo "FAIL $1"; fi; }
state() { echo "--- debugfs dri/0/state ($1)"; grep -E '^(plane|crtc|connector)|crtc=|fb=|crtc-pos|src-pos|format=|active=' /sys/kernel/debug/dri/0/state; }
show() { echo "--- $1"; cat "$1"; }

echo "=== T1 lease-demo + lease-client (shim)"
lease-demo -i 2000 lease-client 9 > /tmp/t1.log 2>&1 &
sleep 3.2; state "T1, bar on" > /tmp/t1-on.txt
sleep 2;   state "T1, bar off" > /tmp/t1-off.txt
wait
show /tmp/t1.log; cat /tmp/t1-on.txt /tmp/t1-off.txt
check "T1 shim redirected open(/dev/dri/card0)" 'grep -q "aarkos-lease: open(/dev/dri/card0) -> dup" /tmp/t1.log'
check "T1 lessee sees 1 connector, 1 crtc" 'grep -q "sees 1 connectors, 1 crtcs" /tmp/t1.log'
check "T1 lessee drmSetMaster returns 0" 'grep -q "drmSetMaster = 0" /tmp/t1.log'
check "T1 lessee SETCRTC ok" 'grep -q "SETCRTC ok" /tmp/t1.log'
check "T1 lessee page flips, none failed" 'grep -Eq "LEASE-CLIENT-RESULT flips=[1-9][0-9]* fails=0" /tmp/t1.log'
check "T1 overlay SETPLANE never failed" 'grep -q "setplane_fail=0" /tmp/t1.log && ! grep -q "toggles=0 " /tmp/t1.log'
check "T1 lessee kept flipping while the bar was on" 'grep "bar OFF" /tmp/t1.log | grep -Eq "flips in the last 2.0 s: [1-9]"'
check "T1 lessor GETFB2 of the lessee fb has a handle" 'grep -q "borrowable" /tmp/t1.log'
check "T1 bar on: overlay plane has an ARGB fb on the CRTC" 'grep -A3 "type=OVL" /tmp/t1-on.txt | grep -q "crtc=crtc-0" || grep -q AR24 /tmp/t1-on.txt'

echo "=== T2 lease-demo -n (no shim): the client must not get the display"
lease-demo -n -i 2000 lease-client 3 > /tmp/t2.log 2>&1
show /tmp/t2.log
check "T2 without the shim the client cannot modeset" '! grep -q "SETCRTC ok" /tmp/t2.log'

echo "=== T3 lease-demo + RetroArch (gl, KMS context, kms_swrast on vkms)"
cat > /tmp/ra.cfg <<'CFG'
video_driver = "gl"
video_context_driver = "kms"
video_vsync = "true"
video_threaded = "false"
audio_driver = "null"
input_driver = "null"
input_joypad_driver = "null"
menu_driver = "rgui"
config_save_on_exit = "false"
ui_companion_enable = "false"
ui_companion_start_on_boot = "false"
desktop_menu_enable = "false"
CFG
QT_QPA_PLATFORM=offscreen lease-demo -i 3000 retroarch --config /tmp/ra.cfg --verbose > /tmp/t3.log 2>&1 &
LD=$!
# RetroArch on llvmpipe under TCG is slow to start: wait until it flips
# steadily (>= 10 flips in one 3 s window), then two more bar toggles
n=0; while [ $n -lt 150 ] && kill -0 $LD 2>/dev/null &&
	! grep -Eq "lessee flips in the last 3.0 s: [1-9][0-9]" /tmp/t3.log; do sleep 1; n=$((n + 1)); done
sleep 3; state "T3 a" > /tmp/t3-state.txt
sleep 3; state "T3 b" >> /tmp/t3-state.txt
sleep 1
kill -0 $LD 2>/dev/null && RA_ALIVE=1 || RA_ALIVE=0
kill -TERM $LD 2>/dev/null; wait $LD
grep -E "lease-demo|aarkos-lease|\[KMS\]|\[EGL\]|\[GL\]|\[DRM\] Found|rror|atal" /tmp/t3.log | head -80
echo "--- tail of /tmp/t3.log"; tail -25 /tmp/t3.log
cat /tmp/t3-state.txt
check "T3 shim redirected RetroArch's open(/dev/dri/card0)" 'grep -q "aarkos-lease: open(/dev/dri/card0) -> dup" /tmp/t3.log'
check "T3 RetroArch created its GBM/EGL scanout FB on the lease" 'grep -q "\[KMS\] New FB" /tmp/t3.log'
check "T3 RetroArch still running when stopped" '[ $RA_ALIVE = 1 ]'
check "T3 RetroArch flipped (>= 10/3 s) while the bar was on" 'grep "bar OFF" /tmp/t3.log | grep -Eq "flips in the last 3.0 s: [1-9][0-9]"'
check "T3 overlay SETPLANE never failed" 'grep -q "setplane_fail=0" /tmp/t3.log'

echo "=== T4 stress: bar toggled every 100 ms, overlay plane vs cursor plane"
for p in overlay cursor; do
	lease-demo -p $p -i 100 lease-client 8 > /tmp/t4-$p.log 2>&1
	grep -E "PAGE_FLIP|RESULT" /tmp/t4-$p.log | sort | uniq -c
	echo "INFO T4 $p: $(grep -h RESULT /tmp/t4-$p.log | tr '\n' ' ')"
done
check "T4 cursor plane: no lessee flip failed" 'grep -Eq "LEASE-CLIENT-RESULT flips=[1-9][0-9]* fails=0" /tmp/t4-cursor.log'
check "T4 cursor plane: SETPLANE never failed" 'grep -q "setplane_fail=0" /tmp/t4-cursor.log'
EOF

(cd "$IR" && find . | cpio -o -H newc 2>/dev/null | gzip -1) > "$W/initrd.gz"

# --- 3. boot
echo "qemu-test.sh: booting (log: $W/serial.log)"
timeout "$TIMEOUT" qemu-system-aarch64 -M virt -cpu cortex-a53 -m 2048 -smp 4 \
	-kernel "$W/Image" -initrd "$W/initrd.gz" -append "console=ttyAMA0 rdinit=/init quiet" \
	-drive "file=$B/rootfs.squashfs,if=none,format=raw,readonly=on,id=rootfs" \
	-device virtio-blk-device,drive=rootfs \
	-display none -serial "file:$W/serial.log" -no-reboot || true
tr -d '\r' < "$W/serial.log" > "$W/guest.log"
grep -E "^(PASS|FAIL|INFO) " "$W/guest.log" || true
grep -q TEST-DONE "$W/guest.log" || { echo "FAIL no TEST-DONE (timeout or crash), see $W/guest.log"; exit 1; }
! grep -q '^FAIL ' "$W/guest.log"
