#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Run an aArkOS UI scenario in QEMU (aarch64 "virt" + bochs-display), as root
# in WSL/Linux:   bash tests/qemu/run.sh [init-<scenario>]   (default: init-sysmenu)
#
# The guest is a tiny initramfs: busybox, the DRM/input modules, the aArkOS
# programs (Rust, aarch64 musl) and the test helpers:
#   drmapp    DRM master on tty1 animating a bar (stands in for RetroArch)
#   fakepad   uinput device with any name ("R36S Gamepad", "adc-keys"),
#             keys taken from a FIFO: "<code>" tap, "d <code>" / "u <code>"
#   fbgrab    dump of the scanout framebuffer, as PPM
#   r36s-settings-stub  logs the calls to /tmp/steps
# The scenario script (the guest's /init) prints "BEGIN <name>" + base64 PPM
# + "END <name>" on the serial console: those frames are saved as
# tests/qemu/out/<name>.png; the rest of the serial log is printed.
#
# Note: bochs copies frames to the display only on a page flip, so the QEMU
# window never shows the system menu; fbgrab reads the buffer itself, which
# is what the R36S display controller scans out.
#
# Needs a previous build.sh (kernel, busybox and modules of its rootfs in
# /root/r36s-build), qemu-system-aarch64, gcc-aarch64-linux-gnu, Rust with
# the aarch64-unknown-linux-musl target, python3-pil, fonts-dejavu-core.
set -euo pipefail
T="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$T/../.." && pwd)"
SCENARIO="${1:-init-sysmenu}"
W="${QEMU_WORK:-/root/aarkos-qemu}"
R="${WORKDIR:-/root/r36s-build}/rootfs"
K="$(cat "${WORKDIR:-/root/r36s-build}/kver")"
OUT="$T/out"
CROSS=aarch64-linux-gnu-

rm -rf "$W"
mkdir -p "$W"/ir/{bin,sbin,usr/sbin,lib,usr/bin,usr/libexec/r36s,usr/share/aarkos/fonts,dev,proc,sys} "$OUT"
cp "$R/boot/SYSTEM" "$W/Image"
cp "$R/bin/busybox" "$W/ir/bin/"
ln -s busybox "$W/ir/bin/sh"
cp "$R/lib/ld-musl-aarch64.so.1" "$W/ir/lib/"
mkdir -p "$W/ir/lib/modules/$K"
cp "$R/lib/modules/$K"/modules.* "$W/ir/lib/modules/$K/"
(cd "$R/lib/modules/$K" && cp --parents \
	kernel/drivers/gpu/drm/tiny/bochs.ko.gz kernel/drivers/gpu/drm/drm_shmem_helper.ko.gz \
	kernel/drivers/gpu/drm/clients/drm_client_lib.ko.gz kernel/drivers/gpu/drm/drm_kms_helper.ko.gz \
	kernel/drivers/gpu/drm/drm.ko.gz kernel/drivers/i2c/i2c-core.ko.gz \
	kernel/drivers/input/misc/uinput.ko.gz kernel/drivers/input/evdev.ko.gz "$W/ir/lib/modules/$K/")

for p in drmapp fakepad fbgrab; do
	${CROSS}gcc -static -O2 -Wall -o "$W/ir/$p" "$T/$p.c"
done
# shellcheck disable=SC1091
[ -f /root/.cargo/env ] && . /root/.cargo/env
# from src/: cargo reads src/.cargo/config.toml (cross linker) by directory
(cd "$REPO/src" && CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-/root/aarkos-target}" \
	cargo build --quiet --release --target aarch64-unknown-linux-musl)
cp "${CARGO_TARGET_DIR:-/root/aarkos-target}/aarch64-unknown-linux-musl/release/r36s-sysmenu" "$W/ir/"
cp /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf /usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf \
	"$W/ir/usr/share/aarkos/fonts/"
install -m 755 "$T/r36s-settings-stub" "$W/ir/usr/bin/r36s-settings"
install -m 755 "$T/$SCENARIO" "$W/ir/init"
(cd "$W/ir" && find . | cpio -o -H newc 2>/dev/null | gzip -1) > "$W/initrd.gz"

timeout 180 qemu-system-aarch64 -M virt -cpu cortex-a53 -m 1024 -smp 2 \
	-kernel "$W/Image" -initrd "$W/initrd.gz" -append "console=ttyAMA0 rdinit=/init quiet" \
	-device bochs-display,romfile= -display none -serial "file:$W/serial.log" -no-reboot || true

python3 - "$W/serial.log" "$OUT" <<'PY'
import base64, io, re, sys
from PIL import Image
log = open(sys.argv[1], errors="replace").read()
for name, body in re.findall(r"BEGIN (\w+)\r?\n(.*?)END \1", log, re.S):
    Image.open(io.BytesIO(base64.b64decode("".join(body.split())))).save(f"{sys.argv[2]}/{name}.png")
    print("frame:", f"{sys.argv[2]}/{name}.png")
text = re.sub(r"BEGIN (\w+)\r?\n.*?END \1", r"[frame \1]", log, flags=re.S)
print("\n".join(l for l in text.splitlines() if not l.startswith("busybox:"))[-4000:])
PY
