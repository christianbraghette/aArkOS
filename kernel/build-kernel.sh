#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Christian Braghette
# One kernel for the firmware and the system: a small Image with the drivers
# the boot needs, and every other driver of Alpine's linux-stable that this
# hardware can use as a module, from Alpine's own config.
#
#   kernel/build-kernel.sh <alpine rootfs> <work dir> <splash.ppm> [<initramfs sources>]
#
# <splash.ppm>: the boot logo, at most 224 colours.
# <initramfs sources>: CONFIG_INITRAMFS_SOURCE, the initramfs in the Image.
# The config, in this order (the last one wins):
#   Alpine's /boot/config-*, the other SoC families off, config/trim.config,
#   config/boot.config
# Output: <work dir>/out/Image, <work dir>/out/lib/modules/<version>,
# <work dir>/linux (the tree, also for the device trees)
set -euo pipefail
HERE="$(cd "$(dirname "$0")/.." && pwd)"
R="$1" W="$2" LOGO="$3"
CROSS=aarch64-linux-gnu-
KVER="$(ls "$R/lib/modules" | head -1)"
V="${KVER%%-*}"
KS="$W/linux-$V" MOD="$HERE/kernel/modules"
# No Rust in this kernel: a rustc in the PATH or not would change the config
# (its version is in it) and rebuild everything
MAKE=(make -C "$KS" ARCH=arm64 CROSS_COMPILE=$CROSS RUSTC=/bin/false -j"$(nproc)")
mkdir -p "$W"
ln -sfn "linux-$V" "$W/linux"

# Sources, with ours and our patches in their place. A changed patch or
# source: a new tree.
SUM="$(cat "$MOD"/*.patch "$MOD"/*.c "$MOD"/rk817-bsp/* "$0" | sha256sum)"
if [ "$(cat "$KS/.aarkos" 2>/dev/null)" != "$SUM" ]; then
	rm -rf "$KS"
	[ -f "$W/linux-$V.tar.xz" ] ||
		curl -fsSL "https://cdn.kernel.org/pub/linux/kernel/v${V%%.*}.x/linux-$V.tar.xz" -o "$W/linux-$V.tar.xz"
	tar -xJf "$W/linux-$V.tar.xz" -C "$W"
	D="$KS/drivers"
	while read -r p dir; do
		patch -d "$D/$dir" -p1 --no-backup-if-mismatch -s < "$MOD/$p.patch"
	done <<-EOF
		dwc2 usb/dwc2
		mmc_core mmc/core
		phy-rockchip-inno-usb2 phy/rockchip
		rk8xx-core mfd
		rockchip-dfi devfreq/event
		rockchip-vop-vfp gpu/drm/rockchip
		rtc-rk808 rtc
		rtl8xxxu net/wireless/realtek/rtl8xxxu
	EOF
	cp "$MOD/panel-generic-dsi.c" "$D/gpu/drm/panel/"
	echo "obj-y += panel-generic-dsi.o" >> "$D/gpu/drm/panel/Makefile"
	cp "$MOD/r36s-joypad.c" "$D/input/misc/"
	echo "obj-y += r36s-joypad.o" >> "$D/input/misc/Makefile"
	# px30-bus before cpufreq, which is built in; px30-ddr switches the DDR
	# when it is loaded: a module
	cp "$MOD/px30-bus.c" "$MOD/px30-ddr.c" "$D/devfreq/"
	printf 'obj-y += px30-bus.o\nobj-m += px30-ddr.o\n' >> "$D/devfreq/Makefile"
	cp -r "$MOD/rk817-bsp" "$D/power/supply/"
	sed -i 's|^obj-$(CONFIG_CHARGER_RK817)[[:space:]]*+= rk817_charger.o$|obj-$(CONFIG_CHARGER_RK817)	+= rk817-bsp/|' \
		"$D/power/supply/Makefile"
	grep -q "rk817-bsp/" "$D/power/supply/Makefile"
	echo "$SUM" > "$KS/.aarkos"
fi
# The logo, as text (P3), which is what the kernel's converter reads; only
# when it changed, not to build it again
python3 - "$LOGO" > "$W/logo.ppm" <<-'EOF'
	import sys
	from PIL import Image
	i = Image.open(sys.argv[1]).convert("RGB")
	print("P3\n%d %d\n255" % i.size)
	print("\n".join("%d %d %d" % p for p in i.getdata()))
EOF
cmp -s "$W/logo.ppm" "$KS/drivers/video/logo/logo_aarkos.ppm" ||
	cp "$W/logo.ppm" "$KS/drivers/video/logo/logo_aarkos.ppm"

{
	cat "$R/boot/config-$KVER"
	sed -n 's/^config \(ARCH_[A-Z0-9_]*\)$/\1/p' "$KS/arch/arm64/Kconfig.platforms" |
		grep -vx ARCH_ROCKCHIP | sed 's/.*/# CONFIG_& is not set/'
	sed -n 's/^config \(CLK_R[KV][0-9A-Z]*\)$/# CONFIG_\1 is not set/p' "$KS/drivers/clk/rockchip/Kconfig"
	cat "$HERE/kernel/config/trim.config"
	cat "$HERE/kernel/config/boot.config"
	echo "CONFIG_INITRAMFS_SOURCE=\"${4:-}\""
} > "$W/wanted.config"
cp "$W/wanted.config" "$KS/.config"
"${MAKE[@]}" olddefconfig > "$W/config.log" 2>&1

# What was asked for and did not take (the last word on each symbol)
awk '
	FNR == NR { if (match($0, /^(# )?CONFIG_[A-Za-z0-9_]+/)) { s = $0; sub(/^# /, "", s); sub(/[= ].*/, "", s); have[s] = $0 } next }
	match($0, /^(# )?CONFIG_[A-Za-z0-9_]+/) { s = $0; sub(/^# /, "", s); sub(/[= ].*/, "", s); want[s] = $0 }
	END { for (s in want) { h = (s in have) ? have[s] : "# " s " is not set"; if (h != want[s]) print want[s] "  ->  " h } }
' "$KS/.config" <(sed -n '/^# Taken off Alpine/,$p' "$W/wanted.config") > "$W/not-applied.txt"
echo "config: $(grep -c =y "$KS/.config") built in, $(grep -c =m "$KS/.config") modules, $(wc -l < "$W/not-applied.txt") not applied (not-applied.txt)"
[ "${CONFIG_ONLY:-}" = "" ] || exit 0

"${MAKE[@]}" Image modules > "$W/build.log" 2>&1 || { grep -E 'error|Error|undefined' "$W/build.log" | head -30; exit 1; }
rm -rf "$W/out"; mkdir -p "$W/out"
cp "$KS/arch/arm64/boot/Image" "$W/out/"
"${MAKE[@]}" INSTALL_MOD_PATH="$W/out" INSTALL_MOD_STRIP=1 modules_install > "$W/install.log" 2>&1
rm -f "$W"/out/lib/modules/*/build
