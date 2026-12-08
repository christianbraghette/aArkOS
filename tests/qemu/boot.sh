#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# The whole boot in QEMU (virt, the card image as a virtio disk): firmware
# init, first boot partitions, the system up to the end of OpenRC. No R36S
# hardware: no panel, no DDR switch, no keys.
#
#   tests/qemu/boot.sh <card.img> <kernel Image> [kernel options]
#
# The card is a file that is kept: run it again for a second boot. A copy of
# out/alpine-r36s.img, made larger: truncate -s 6G card.img
set -eu
IMG=$1 K=$2
shift 2
timeout "${TIMEOUT:-300}" qemu-system-aarch64 -M virt -cpu cortex-a35 -smp 4 -m 1024 -nographic -no-reboot \
	-global virtio-mmio.force-legacy=false \
	-drive "file=$IMG,format=raw,if=none,id=card" -device virtio-blk-device,drive=card \
	-kernel "$K" -append "console=ttyAMA0 loglevel=5 $*"
