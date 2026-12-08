#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Christian Braghette
# aArkOS: build a bootable Alpine Linux (edge, linux-stable) SD image for the R36S.
#
# Run as root on Debian/Ubuntu (WSL works):  bash build.sh [stage...]
# Stages: uboot rootfs modules firmware image   (default: all, in that order)
# Optional parts of the rootfs stage, off by default:
#   VULKAN=1  PanVK, Vulkan on the Mali-G31 (Alpine's mesa-vulkan-panfrost
#             with src/mesa/panvk-display.patch), and vulkan-tools
#   MUPEN=1   the Mupen64Plus-Next N64 core (src/mupen64plus-next/README)
#
# Host tools (Debian/Ubuntu package names) besides the usual ones:
# python3-fonttools (tools/make-pixel-font.py, the Pegasus theme's font).
#
# Output: out/alpine-r36s.img (whole card) and out/alpine-r36s-update.zip
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"         # the aArkOS repository
PROJ="$HERE"
# Board families: kernel/dts/rk3326-r36s-<family>.dts (+ the common .dtsi).
# Each is in the firmware slots (FWA/FWB) as rk3326-r36s-<family>.dtb; U-Boot
# starts clone when config.txt says board=auto (bootloader/rk3326-handheld_defconfig).
BOARDS="clone original soysauce"
PANEL="${PANEL:-r36s-panel8}"                # default panel overlay (kernel/dts/overlays)
UBOOT_LED="${UBOOT_LED-r36s-clone}"           # bootloader/led-<name>.dtsi, empty = no boot LED
OUT="$PROJ/out"
W="${WORKDIR:-/root/r36s-build}"
R="$W/rootfs"

ALPINE_BRANCH="${ALPINE_BRANCH:-edge}"
ALPINE_MIRROR="${ALPINE_MIRROR:-https://dl-cdn.alpinelinux.org/alpine}"
BOOTSTRAP_VER="3.24.4"                  # minirootfs only used to bootstrap apk
UBOOT_VER="v2025.10"                    # same as ArchR
FW_COMP="${FW_COMP:-gzip}"        # uImage compression: gzip, none or lz4
RKBIN_REV="74213af1e952c4683d2e35952507133b61394862"
# Layout (GPT, docs/plan-ab-slots.md):
#   loader @ sector 64 (to 16 MiB) | U-Boot environment, 2 copies @ 31 MiB
#   | p1 FWA, p2 FWB: firmware slots (a FIT image written raw: FIRMWARE,
#     dtbs/), no file system
#   | p3 FAT "BOOT": system slots SYSTEMA/SYSTEMB, config.txt, logs
#   | p4 ext4 "ROOT": overlay-A/overlay-B, the changes to each system (2 GB)
#   | p5 exFAT "EASYROMS": games, rest of the card
# p1-p3 are in the image: the initramfs creates p4 and p5 at the first boot
# (the labels are also set in rootfs/init and firmware/init; U-Boot finds
# FWx and BOOT by partition number).
FW_START_MB=32                          # after the loader and the environment
FW_SIZE_MB=32
FW_TYPE=E14F14DA-ADD3-4542-94ED-5BA4A7AFBE47  # GPT type of FWA/FWB (aArkOS firmware)
FAT_SIZE_MB=2048
FAT_LABEL="BOOT"
DATA_LABEL="ROOT"
CROSS=aarch64-linux-gnu-

EXTRA_PKGS="sfdisk e2fsprogs exfatprogs dosfstools evtest
attr alsa-utils wpa_supplicant wireless-regdb linux-firmware-rtlwifi
linux-firmware-mediatek linux-firmware-rtw88 linux-firmware-ath9k_htc
linux-firmware-rtl_nic kernel-hooks memtester-static
eudev udev-init-scripts udev-init-scripts-openrc
stress-ng glmark2@testing umtprd"
VULKAN="${VULKAN:-0}"
MUPEN="${MUPEN:-0}"
if [ "$VULKAN" = 1 ]; then
	EXTRA_PKGS="$EXTRA_PKGS mesa-vulkan-panfrost vulkan-tools"
fi
# The home screen, Pegasus (built from source, build_pegasus), runs on
# these: Qt 5.15 on KMS (eglfs_kms is in qt5-qtbase-x11, which also brings
# X11 libraries) and SDL for the gamepad
EXTRA_PKGS="$EXTRA_PKGS qt5-qtbase-x11 qt5-qtdeclarative qt5-qtmultimedia
qt5-qtsvg qt5-qtgraphicaleffects sdl2-compat"

# Games: RetroArch (KMS/DRM, no X11) and the cores in
# rootfs/cores.list. "@testing" = edge/testing repository.
USERLAND_PKGS="mesa-dri-gallium mesa-egl mesa-gbm mesa-gles retroarch"

log() { printf '\n==> %s\n' "$*"; }

mkdir -p "$W" "$OUT"

# --------------------------------------------------------------------------
binfmt_setup() {
	[ -e /proc/sys/fs/binfmt_misc/register ] ||
		mount -t binfmt_misc binfmt_misc /proc/sys/fs/binfmt_misc
	if [ ! -e /proc/sys/fs/binfmt_misc/qemu-aarch64 ]; then
		update-binfmts --enable qemu-aarch64 2>/dev/null || true
	fi
	if [ ! -e /proc/sys/fs/binfmt_misc/qemu-aarch64 ]; then
		echo ':qemu-aarch64:M::\x7fELF\x02\x01\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x02\x00\xb7\x00:\xff\xff\xff\xff\xff\xff\xff\x00\xff\xff\xff\xff\xff\xff\xff\xff\xfe\xff\xff\xff:/usr/bin/qemu-aarch64-static:F' \
			> /proc/sys/fs/binfmt_misc/register
	fi
}

chroot_mount() {
	mountpoint -q "$R/proc" || mount -t proc proc "$R/proc"
	mountpoint -q "$R/dev" || mount --bind /dev "$R/dev"
	mountpoint -q "$R/sys" || mount --bind /sys "$R/sys"
	cp -L /etc/resolv.conf "$R/etc/resolv.conf"
}

chroot_umount() {
	for m in sys dev proc; do
		mountpoint -q "$R/$m" && umount -l "$R/$m" || true
	done
}

in_chroot() {
	chroot "$R" /usr/bin/env -i PATH=/usr/sbin:/usr/bin:/sbin:/bin \
		HOME=/root TERM=dumb /bin/sh -euc "$1"
}

# RetroArch theme preset (0xAARRGGBB colours) from the aArkOS theme file:
# its "rgui_<key> = NAME" lines with the colours of its "NAME = 0xRRGGBB" lines
rgui_theme() {
	awk -F' *= *' '
		/^[A-Z][A-Z0-9_]* *=/ { col[$1] = substr($2, 3) }
		/^rgui_/ {
			if (!($2 in col)) { print "unknown colour " $2 > "/dev/stderr"; exit 1 }
			out = out sprintf("%s = \"0xFF%s\"\n", $1, toupper(col[$2]))
		}
		END { printf "# Generated by build.sh from rootfs/theme/aarkos.theme\n%s", out }
		' "$1" || return 1
	echo 'rgui_wallpaper = "aarkos-wallpaper.png"'
}

# Rust UI programs (src/: r36s-sysmenu, aarkos-lease-run) as static aarch64 musl binaries.
# The toolchain comes from rustup (installed for root when missing); the
# crates are pinned by src/Cargo.lock.
RUST_TARGET=aarch64-unknown-linux-musl
RUST_OUT="$W/rust/$RUST_TARGET/release"
build_rust() {
	log "Rust programs"
	if [ ! -x "$HOME/.cargo/bin/rustup" ]; then
		curl -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable
	fi
	# shellcheck disable=SC1091
	. "$HOME/.cargo/env"
	rustup toolchain install stable --profile minimal --target "$RUST_TARGET" >/dev/null
	# from src/: cargo reads src/.cargo/config.toml (cross linker) by directory
	(cd "$HERE/src" && CARGO_TARGET_DIR="$W/rust" cargo build --release --locked --target "$RUST_TARGET")
	ls -l "$RUST_OUT/r36s-sysmenu" "$RUST_OUT/aarkos-lease-run"
}

# --------------------------------------------------------------------------
stage_uboot() {
	log "U-Boot $UBOOT_VER (ArchR recipe: rkbin DDR TPL + miniloader + BL31)"
	cd "$W"
	if [ ! -d rkbin/.git ]; then
		git init -q rkbin
		git -C rkbin remote add origin https://github.com/rockchip-linux/rkbin.git
		git -C rkbin sparse-checkout set --no-cone /bin/rk33/rk3326_* /tools/
		git -C rkbin fetch -q --depth 1 --filter=blob:none origin "$RKBIN_REV"
		git -C rkbin checkout -q FETCH_HEAD
	fi
	local RK="$W/rkbin"
	local DDR="$RK/bin/rk33/rk3326_ddr_333MHz_v2.11.bin"
	local MINI="$RK/bin/rk33/rk3326_miniloader_v1.40.bin"
	local BL31="$RK/bin/rk33/rk3326_bl31_v1.34.elf"
	ls "$DDR" "$MINI" "$BL31" >/dev/null

	local U="$W/u-boot-${UBOOT_VER#v}"
	if [ ! -d "$U" ]; then
		curl -fsSL "https://github.com/u-boot/u-boot/archive/refs/tags/$UBOOT_VER.tar.gz" | tar -xz -C "$W"
		patch -d "$U" -p1 < "$HERE/bootloader/0001-add-support-for-k36-clone-with-emmc-rk3326.patch"
	fi
	# Our own patches (also on an already extracted tree, once)
	local p
	for p in "$HERE"/bootloader/000[2-9]-*.patch; do
		patch -d "$U" -p1 -R -s -f --dry-run < "$p" >/dev/null 2>&1 ||
			patch -d "$U" -p1 -s < "$p"
	done
	cp "$HERE"/bootloader/rk3326-odroid-go2-*.dtsi "$U/arch/arm/dts/"
	cp "$HERE/bootloader/rk3326-handheld_defconfig" "$U/configs/"
	cp "$HERE/bootloader/rk3326-common-handheld.dts" "$U/dts/upstream/src/arm64/rockchip/"
	# Boot LED of this R36S variant (wiring differs between variants)
	if [ -n "$UBOOT_LED" ]; then
		cp "$HERE/bootloader/led-$UBOOT_LED.dtsi" "$U/dts/upstream/src/arm64/rockchip/"
		echo "#include \"led-$UBOOT_LED.dtsi\"" >> "$U/dts/upstream/src/arm64/rockchip/rk3326-common-handheld.dts"
	fi

	cd "$U"
	make ARCH=arm CROSS_COMPILE=$CROSS mrproper >/dev/null
	make ARCH=arm CROSS_COMPILE=$CROSS rk3326-handheld_defconfig >/dev/null
	make ARCH=arm CROSS_COMPILE=$CROSS -j"$(nproc)" u-boot-dtb.bin >/dev/null
	# fw_printenv / fw_setenv for the system (A/B slot state in the
	# environment on the SD card, rootfs/slot): from this tree, so they
	# know its default environment and the two copies. Static (glibc, runs
	# on musl Alpine).
	make ARCH=arm CROSS_COMPILE=$CROSS HOSTLDFLAGS=-static envtools >/dev/null
	cp tools/env/fw_printenv "$W/fw_printenv"
	# where the two copies are, as the defconfig says (mmcblk0 = TF1, as
	# U-Boot's mmc 1)
	local off off2 size
	off=$(sed -n 's/^CONFIG_ENV_OFFSET=//p' .config)
	off2=$(sed -n 's/^CONFIG_ENV_OFFSET_REDUND=//p' .config)
	size=$(sed -n 's/^CONFIG_ENV_SIZE=//p' .config)
	printf '# U-Boot environment, two copies (bootloader/rk3326-handheld_defconfig)\n/dev/mmcblk0 %s %s\n/dev/mmcblk0 %s %s\n' \
		"$off" "$size" "$off2" "$size" > "$W/fw_env.config"

	# == ArchR bootloader/rkhelper, RK3326 branch ==
	rm -f idbloader.img uboot.img trust.img uboot.bin
	./tools/mkimage -n px30 -T rksd -d "$DDR" -C bzip2 idbloader.img >/dev/null
	cat "$MINI" >> idbloader.img
	"$RK/tools/loaderimage" --pack --uboot u-boot-dtb.bin uboot.img 0x00200000 >/dev/null
	cat > trust.ini <<-EOF
	[BL30_OPTION]
	SEC=0
	[BL31_OPTION]
	SEC=1
	PATH=$BL31
	ADDR=0x00010000
	[BL32_OPTION]
	SEC=0
	[BL33_OPTION]
	SEC=0
	[OUTPUT]
	PATH=trust.img
	EOF
	"$RK/tools/trust_merger" trust.ini >/dev/null
	dd if=idbloader.img of=uboot.bin bs=512 seek=0 conv=notrunc status=none
	dd if=uboot.img of=uboot.bin bs=512 seek=16320 conv=notrunc status=none
	dd if=trust.img of=uboot.bin bs=512 seek=24512 conv=notrunc status=none
	# the loader (from sector 64) must end before the environment
	local env_start
	env_start=$(( $(sed -n 's/^CONFIG_ENV_OFFSET=//p' .config) ))
	[ $(( 64 * 512 + $(stat -c %s uboot.bin) )) -le "$env_start" ] ||
		{ echo "loader overlaps the U-Boot environment"; exit 1; }
	cp uboot.bin "$W/uboot.bin"
	ls -l "$W/uboot.bin"
}

# --------------------------------------------------------------------------
# PanVK (Alpine's mesa-vulkan-panfrost) with src/mesa/panvk-display.patch:
# VK_KHR_display on rockchip-drm (see the patch). Built inside the chroot
# from the sources of the installed Mesa version, only that driver, and
# kept in $W/panvk/<version>-<patch hash>/: a new Mesa or patch rebuilds it
# (about 20 minutes under qemu on 16 cores: Mesa's OpenCL kernel compiler
# needs LLVM).
build_panvk() {
	local VER HASH C S
	VER="$(in_chroot "apk info -e -v mesa-vulkan-panfrost" | sed 's/^mesa-vulkan-panfrost-//; s/-r[0-9]*$//')"
	HASH="$(sha256sum "$HERE/src/mesa/panvk-display.patch" | cut -c1-12)"
	C="$W/panvk/$VER-$HASH"
	if [ ! -s "$C/libvulkan_panfrost.so" ]; then
		log "PanVK $VER with the display patch (not in $C: building it)"
		S="$R/tmp/mesa"
		rm -rf "$S" && mkdir -p "$S"
		curl -fsSL "https://archive.mesa3d.org/mesa-$VER.tar.xz" | tar -xJ -C "$S" --strip-components=1
		patch -d "$S" -p1 --no-backup-if-mismatch -s < "$HERE/src/mesa/panvk-display.patch"
		in_chroot "
			apk add --no-cache --virtual .panvk-build build-base meson python3 \
				py3-mako py3-packaging py3-yaml py3-ply bison flex glslang \
				libdrm-dev expat-dev zstd-dev zlib-dev elfutils-dev eudev-dev \
				linux-headers llvm-dev clang-dev libclc-dev \
				spirv-llvm-translator-dev spirv-tools-dev >/dev/null
			cd /tmp/mesa
			meson setup output --prefix=/usr --buildtype=release -Db_ndebug=true \
				-Dgallium-drivers= -Dvulkan-drivers=panfrost -Dvulkan-layers= \
				-Dplatforms= -Dglx=disabled -Degl=disabled -Dgbm=disabled \
				-Dopengl=false -Dgles1=disabled -Dgles2=disabled \
				-Dllvm=enabled -Dshared-llvm=enabled -Dvideo-codecs= \
				-Dexpat=enabled -Dzstd=enabled -Dshader-cache=enabled \
				-Dxmlconfig=enabled -Dvalgrind=disabled -Dlibunwind=disabled \
				-Dbuild-tests=false >/dev/null
			ninja -C output src/panfrost/vulkan/libvulkan_panfrost.so
			strip output/src/panfrost/vulkan/libvulkan_panfrost.so
		"
		mkdir -p "$C"
		cp "$S/output/src/panfrost/vulkan/libvulkan_panfrost.so" "$C/"
		in_chroot "apk del --no-cache .panvk-build >/dev/null"
		rm -rf "$S"
	fi
	install -m 0755 "$C/libvulkan_panfrost.so" "$R/usr/lib/libvulkan_panfrost.so"
}

# --------------------------------------------------------------------------
# Mupen64Plus-Next (libretro N64 core), only with MUPEN=1: parked, see
# src/mupen64plus-next/README. Alpine packages it for x86_64 only.
# Built inside the chroot at a fixed commit, for arm64 with the new_dynarec
# CPU core and OpenGL ES 3 (the GLES RetroArch above; panfrost offers GLES
# 3.1), with the patches in src/mupen64plus-next/ (the 50 Hz switch
# crashed it; PAL games did not fill the screen). No ParaLLEl RDP/RSP
# (Vulkan, too heavy for the G31). Kept in
# $W/mupen64plus-next/<commit>-gles3-<patches hash>/: a new commit or patch
# rebuilds it. Its default core options: src/mupen64plus-next/*.opt.
M64N_COMMIT="8623e490a8773fcb6c10f424cebbdb0ac44e88ea"   # develop, 2026-11-24
build_mupen64plus_next() {
	local p C S="$R/tmp/m64n"
	C="$W/mupen64plus-next/${M64N_COMMIT:0:12}-gles3-$(cat "$HERE"/src/mupen64plus-next/*.patch | sha256sum | cut -c1-12)"
	if [ ! -s "$C/mupen64plus_next_libretro.so" ]; then
		log "Mupen64Plus-Next ${M64N_COMMIT:0:12} for OpenGL ES 3 (not in $C: building it)"
		rm -rf "$S" && mkdir -p "$S"
		curl -fsSL "https://github.com/libretro/mupen64plus-libretro-nx/archive/$M64N_COMMIT.tar.gz" |
			tar -xz -C "$S" --strip-components=1
		for p in "$HERE"/src/mupen64plus-next/*.patch; do
			patch -d "$S" -p1 --no-backup-if-mismatch -s < "$p"
		done
		in_chroot "
			apk add --no-cache --virtual .m64n-build build-base mesa-dev \
				binutils linux-headers >/dev/null
			cd /tmp/m64n
			make -j\$(nproc) platform=unix FORCE_GLES3=1 WITH_DYNAREC=aarch64 \
				CPUFLAGS='-mcpu=cortex-a35 -mtune=cortex-a35' \
				HAVE_PARALLEL_RDP=0 HAVE_PARALLEL_RSP=0 >/tmp/m64n/build.log 2>&1 ||
				{ tail -n 40 /tmp/m64n/build.log; exit 1; }
			strip mupen64plus_next_libretro.so
		"
		mkdir -p "$C"
		cp "$S/mupen64plus_next_libretro.so" "$C/"
		in_chroot "apk del --no-cache .m64n-build >/dev/null"
		rm -rf "$S"
	fi
	install -m 0644 "$C/mupen64plus_next_libretro.so" "$R/usr/lib/libretro/"
	install -D -m 0644 "$HERE/src/mupen64plus-next/Mupen64Plus-Next.opt" 		"$R/usr/share/r36s/core-options/Mupen64Plus-Next/Mupen64Plus-Next.opt"
}

# --------------------------------------------------------------------------
# RetroArch for OpenGL ES, the way ROCKNIX builds it for the RK3326. Alpine's
# package is built for desktop OpenGL (panfrost offers GL 3.1, cores that
# want more need an override, and a GLES core gets no context). The same
# version as Alpine's package, so only GL -> GLES changes; the package stays
# installed (assets, autoconfig, core info, the libraries) and this binary
# replaces its /usr/bin/retroarch. KMS/EGL, udev, ALSA; no X11, Wayland, Qt,
# SDL, PulseAudio or FFmpeg (nothing aArkOS uses). Vulkan stays: RetroArch
# loads libvulkan at run time, there in an image built with VULKAN=1.
# src/retroarch/quit-refresh-restore.patch: the 60 Hz restore at quit
# comes after the core is unloaded (it crashed Mupen64Plus-Next).
# Kept in $W/retroarch/<version>-gles-<patch hash>/.
RA_VERSION="1.22.2"
build_retroarch() {
	local P="$HERE/src/retroarch/quit-refresh-restore.patch"
	local C="$W/retroarch/$RA_VERSION-gles-$(sha256sum "$P" | cut -c1-12)" S="$R/tmp/retroarch"
	if [ ! -s "$C/retroarch" ]; then
		log "RetroArch $RA_VERSION for OpenGL ES (not in $C: building it)"
		rm -rf "$S" && mkdir -p "$S"
		curl -fsSL "https://github.com/libretro/RetroArch/archive/v$RA_VERSION.tar.gz" |
			tar -xz -C "$S" --strip-components=1
		patch -d "$S" -p1 --no-backup-if-mismatch -s < "$P"
		in_chroot "
			apk add --no-cache --virtual .ra-build build-base linux-headers \
				mesa-dev libdrm-dev eudev-dev alsa-lib-dev zlib-dev \
				freetype-dev vulkan-loader-dev >/dev/null
			cd /tmp/retroarch
			./configure --prefix=/usr \
				--disable-opengl --disable-opengl1 \
				--enable-opengles --enable-opengles3 --enable-opengles3_1 \
				--enable-egl --enable-kms --enable-vulkan \
				--enable-udev --enable-alsa --enable-dynamic \
				--enable-zlib --disable-builtinzlib --enable-builtinflac \
				--enable-freetype \
				--disable-x11 --disable-wayland --disable-qt \
				--disable-sdl --disable-sdl2 --disable-pulse --disable-jack \
				--disable-oss --disable-ffmpeg --disable-discord \
				--disable-vg --disable-videocore --disable-neon \
				>/tmp/retroarch/build.log 2>&1 &&
			make -j\$(nproc) >>/tmp/retroarch/build.log 2>&1 ||
				{ tail -n 40 /tmp/retroarch/build.log; exit 1; }
			grep -E 'Checking presence of .*(OPENGLES|OPENGL |EGL|KMS|VULKAN)' /tmp/retroarch/build.log
			strip retroarch
		"
		mkdir -p "$C"
		cp "$S/retroarch" "$C/"
		in_chroot "apk del --no-cache .ra-build >/dev/null"
		rm -rf "$S"
	fi
	install -m 0755 "$C/retroarch" "$R/usr/bin/retroarch"
}

# --------------------------------------------------------------------------
# ParaLLEl N64 for OpenGL ES (the GLES RetroArch above), at the commit
# ROCKNIX ships. Alpine's package is from 2022: its new_dynarec kept the
# code compiled before a reset, and the game broke at the reset (fixed
# upstream in cdfe79b0, 2026; the reset is also a soft one since 78e95582).
# ROCKNIX's flags for aarch64 (its 002-platform.patch: ARM_FIX, CLASSIC,
# ARM64; -mno-outline-atomics) and the R36S's Cortex-A35. Glide64, glN64,
# Rice and angrylion; no ParaLLEl RDP/RSP (Vulkan, too heavy for the G31).
# Kept in $W/parallel-n64/<commit>-gles/.
PN64_COMMIT="804135cf2fa14e26e73b889c4362c6cda624c842"   # ROCKNIX, 2026-11-01
build_parallel_n64() {
	local C="$W/parallel-n64/${PN64_COMMIT:0:12}-gles" S="$R/tmp/pn64"
	if [ ! -s "$C/parallel_n64_libretro.so" ]; then
		log "ParaLLEl N64 ${PN64_COMMIT:0:12} for OpenGL ES (not in $C: building it)"
		rm -rf "$S" && mkdir -p "$S"
		curl -fsSL "https://github.com/libretro/parallel-n64/archive/$PN64_COMMIT.tar.gz" |
			tar -xz -C "$S" --strip-components=1
		in_chroot "
			apk add --no-cache --virtual .pn64-build build-base mesa-dev \
				linux-headers >/dev/null
			cd /tmp/pn64
			make -j\$(nproc) platform=unix FORCE_GLES=1 WITH_DYNAREC=aarch64 \
				HAVE_PARALLEL=0 HAVE_PARALLEL_RSP=0 GIT_VERSION=' ${PN64_COMMIT:0:7}' \
				CPUFLAGS='-DARM_FIX -DCLASSIC -DARM64 -mcpu=cortex-a35 -mtune=cortex-a35 -mno-outline-atomics' \
				>/tmp/pn64/build.log 2>&1 ||
				{ tail -n 40 /tmp/pn64/build.log; exit 1; }
			strip parallel_n64_libretro.so
		"
		mkdir -p "$C"
		cp "$S/parallel_n64_libretro.so" "$C/"
		in_chroot "apk del --no-cache .pn64-build >/dev/null"
		rm -rf "$S"
	fi
	install -m 0644 "$C/parallel_n64_libretro.so" "$R/usr/lib/libretro/"
}

# --------------------------------------------------------------------------
# Pegasus Frontend, the home screen (rootfs/pegasus/README.md), from source at a
# fixed commit: Alpine's package (testing) is a 2024 build of alpha16.
# Qt 5.15 (upstream builds with it; its Qt 6 path still needs Qt 5's
# QuickCompiler), SDL2 for the gamepad and the battery; no LTO (the
# build runs under qemu). The submodules at the commits upstream pins.
# Our loading screen (rootfs/pegasus/SplashLayer.qml) replaces upstream's.
# Kept in $W/pegasus/<commit>-<loading screen hash>/.
PEGASUS_COMMIT="3702598cf973c9573645b0ea732abad004427dc3"   # 2026-11-11
PEGASUS_SFPM="2061f8136ba372fd06c1928a610258b7d88cb144"     # SortFilterProxyModel
PEGASUS_GRID="5951db6f2a4fe0db6a4fd6f00da1f280cadfa536"     # pegasus-theme-grid (built-in)
PEGASUS_LANG="bf710f689c52f88ee13fe834acbbc05c38210d8b"     # translations
build_pegasus() {
	# the cache: one binary per commit and per loading screen of ours
	# (rootfs/pegasus/SplashLayer.qml, compiled into the program)
	local C S="$R/tmp/pegasus"
	C="$W/pegasus/${PEGASUS_COMMIT:0:12}-$(sha256sum < "$HERE/rootfs/pegasus/SplashLayer.qml" | cut -c1-8)"
	if [ ! -s "$C/pegasus-fe" ]; then
		log "Pegasus ${PEGASUS_COMMIT:0:12} (not in $C: building it)"
		rm -rf "$S" && mkdir -p "$S"
		local gh=https://github.com/mmatyas
		curl -fsSL "$gh/pegasus-frontend/archive/$PEGASUS_COMMIT.tar.gz" | tar -xz -C "$S" --strip-components=1
		curl -fsSL "$gh/SortFilterProxyModel/archive/$PEGASUS_SFPM.tar.gz" |
			tar -xz -C "$S/thirdparty/SortFilterProxyModel" --strip-components=1
		curl -fsSL "$gh/pegasus-theme-grid/archive/$PEGASUS_GRID.tar.gz" |
			tar -xz -C "$S/src/themes/pegasus-theme-grid" --strip-components=1
		curl -fsSL "$gh/pegasus-frontend-translations/archive/$PEGASUS_LANG.tar.gz" |
			tar -xz -C "$S/lang" --strip-components=1
		cp "$HERE/rootfs/pegasus/SplashLayer.qml" "$S/src/frontend/SplashLayer.qml"
		in_chroot "
			apk add --no-cache --virtual .pegasus-build build-base cmake samurai \
				qt5-qtbase-dev qt5-qtdeclarative-dev qt5-qtmultimedia-dev \
				qt5-qtsvg-dev qt5-qttools-dev sdl2-compat-dev \
				sdl2-compat-static >/dev/null
			cd /tmp/pegasus
			cmake -S . -B build -G Ninja -DCMAKE_BUILD_TYPE=Release \
				-DCMAKE_INSTALL_PREFIX=/usr -DPEGASUS_ENABLE_LTO=OFF \
				-DPEGASUS_USE_SDL2_GAMEPAD=ON -DPEGASUS_USE_SDL2_POWER=ON \
				>/tmp/pegasus/build.log 2>&1 &&
			ninja -C build pegasus-fe >>/tmp/pegasus/build.log 2>&1 ||
				{ tail -n 40 /tmp/pegasus/build.log; exit 1; }
			strip build/src/app/pegasus-fe
		"
		mkdir -p "$C"
		cp "$S/build/src/app/pegasus-fe" "$C/"
		in_chroot "apk del --no-cache .pegasus-build >/dev/null"
		rm -rf "$S"
	fi
	install -m 0755 "$C/pegasus-fe" "$R/usr/bin/pegasus-fe"
}

# The aArkOS theme of Pegasus and its setup (rootfs/pegasus/README.md):
# the pictures, font and sounds come from the UI kit itself
# (aarkos-pegasus-art, built for and run on this machine), the games from
# rootfs/systems.list (make-metadata).
install_pegasus() {
	local A="$W/pegasus-art" T="$R/usr/share/pegasus-frontend/themes/aarkos"
	local P="$R/usr/share/aarkos/pegasus"
	log "Pegasus theme and setup"
	# shellcheck disable=SC1091
	. "$HOME/.cargo/env"
	(cd "$HERE/src" && CARGO_TARGET_DIR="$W/rust-host" cargo build --release --locked -p pegasus-art)
	rm -rf "$A"
	AARKOS_WALLPAPER="$HERE/rootfs/rgui/aarkos-wallpaper.png" "$W/rust-host/release/aarkos-pegasus-art" "$A"
	python3 "$HERE/tools/make-pixel-font.py" "$A" "$A/fonts" >/dev/null
	rm -rf "$T" "$P"
	mkdir -p "$T/assets" "$P/games"
	cp -r "$HERE"/rootfs/pegasus/theme/. "$T/"
	cp -r "$A"/*.png "$A/icons" "$A/fonts" "$A"/*.wav "$T/assets/"
	cp "$A/look.js" "$T/"
	# the colours, from the theme file (C6)
	awk -F' *= *' '
		BEGIN { print "// Generated by build.sh from rootfs/theme/aarkos.theme\n.pragma library" }
		/^[A-Z][A-Z0-9_]* *= *0x/ { printf "var %s = \"#%s\";\n", $1, substr($2, 3, 6) }
		' "$HERE/rootfs/theme/aarkos.theme" > "$T/Colors.js"
	# the games: one collection per system of systems.list
	sh "$HERE/rootfs/pegasus/make-metadata" "$HERE/rootfs/systems.list" > "$P/games/metadata.pegasus.txt"
	install -m 0644 "$HERE/rootfs/pegasus/settings.txt" "$HERE/rootfs/pegasus/sdl_controllers.txt" "$P/"
	install -m 0755 "$HERE/rootfs/pegasus/pegasus" "$HERE/rootfs/pegasus/pegasus-launch" "$R/usr/libexec/r36s/"
}

stage_rootfs() {
	log "Alpine rootfs ($ALPINE_BRANCH, linux-stable)"
	binfmt_setup
	chroot_umount
	rm -rf "$R"
	mkdir -p "$R"
	curl -fsSL "$ALPINE_MIRROR/v${BOOTSTRAP_VER%.*}/releases/aarch64/alpine-minirootfs-$BOOTSTRAP_VER-aarch64.tar.gz" \
		| tar -xz -C "$R"
	cat > "$R/etc/apk/repositories" <<-EOF
	$ALPINE_MIRROR/$ALPINE_BRANCH/main
	$ALPINE_MIRROR/$ALPINE_BRANCH/community
	@testing $ALPINE_MIRROR/edge/testing
	EOF

	# Configuration that must exist before the kernel package triggers run
	mkdir -p "$R/etc/mkinitfs/features.d" "$R/etc/kernel-hooks.d" "$R/usr/share/r36s"
	cat > "$R/etc/mkinitfs/mkinitfs.conf" <<-EOF
	features="base squashfs ext4 mmc r36s r36s-display r36s-splash r36s-firstboot"
	# R36S: own init (FAT boot + squashfs root + ext4 overlay, splash,
	# first boot partitioning)
	init=/usr/share/r36s/init
	EOF
	cp "$HERE/rootfs/r36s.modules" "$HERE/rootfs/r36s-display.modules" \
		"$HERE/rootfs/r36s-splash.files" "$HERE/rootfs/r36s-firstboot.files" \
		"$R/etc/mkinitfs/features.d/"
	install -m 0755 "$HERE/rootfs/init" "$R/usr/share/r36s/init"
	python3 -c 'import sys; from PIL import Image; Image.open(sys.argv[1]).convert("RGB").resize((640, 480)).save(sys.argv[2], "PPM")' \
		"$HERE/rootfs/splash.png" "$R/usr/share/r36s/splash.ppm"
	install -m 0755 "$HERE/rootfs/r36s-image.hook" "$R/etc/kernel-hooks.d/50-r36s-image.hook"

	trap chroot_umount EXIT
	chroot_mount
	in_chroot "apk upgrade --no-cache --available"
	in_chroot "apk add --no-cache alpine-base linux-stable $(echo $EXTRA_PKGS)"
	in_chroot "ls /lib/modules"

	# Frontend. retroarch depends on libretro-database (322 MB, only used by
	# RetroArch's own playlists/scanner) and retroarch-assets (194 MB, icons
	# of the graphical menus; RGUI needs none): empty virtual packages with
	# those names satisfy it, also for later "apk upgrade"s.
	in_chroot "apk add --no-cache --virtual libretro-database musl"
	in_chroot "apk add --no-cache --virtual retroarch-assets musl"
	in_chroot "apk add --no-cache $(echo $USERLAND_PKGS) $(grep -v '^#' "$HERE/rootfs/cores.list" | tr '\n' ' ')"

	local KVER
	KVER="$(ls "$R/lib/modules" | head -1)"
	echo "$KVER" > "$W/kver"
	# Pin the kernel: the extra modules are built for this exact version.
	local KPKG
	KPKG="$(in_chroot "apk info -e -v linux-stable" | sed 's/^linux-stable-//')"
	in_chroot "apk add --no-cache 'linux-stable=$KPKG'"

	# Raw Image (/boot/Image) for kexec: the firmware loads it from the system
	# slot (BOOT:/SYSTEMx, where /boot/Image and /boot/initramfs-stable are
	# the only files of /boot); the hook also runs on a kernel install
	in_chroot "/etc/kernel-hooks.d/50-r36s-image.hook stable $KVER"

	# System configuration. /, /boot (FAT), /data and /media/root-ro are
	# mounted by the initramfs, so fstab only has the extras.
	echo "r36s" > "$R/etc/hostname"
	printf '127.0.0.1\tr36s r36s.localdomain localhost\n::1\t\tlocalhost\n' > "$R/etc/hosts"
	cat > "$R/etc/fstab" <<-EOF
	# / = overlay(BOOT:/SYSTEMx + LABEL=$DATA_LABEL/overlay-x), x = the slot
	# mounted by the initramfs: /boot (FAT), /data, /media/root-ro
	tmpfs	/tmp	tmpfs	nosuid,nodev	0 0
	# Games, BIOS files and saves (exFAT, readable from Windows)
	LABEL=EASYROMS	/roms	exfat	noatime,nofail	0 0
	EOF
	mkdir -p "$R/data" "$R/media/root-ro" "$R/roms"
	# localmount must not unmount what the initramfs mounted at power off:
	# /data unmounts (the overlay keeps its own reference), so ext4 could
	# no longer be made read-only and stayed dirty; r36s-shutdown makes
	# / and /data read-only, writes its log to /boot, then /boot read-only
	cat > "$R/etc/conf.d/localmount" <<-EOF
	no_umounts="/data:/boot:/media/root-ro"
	EOF
	install -m 0755 "$HERE/rootfs/logs.start" "$R/etc/local.d/90-logs.start"
	printf 'auto lo\niface lo inet loopback\n' > "$R/etc/network/interfaces"
	cp "$HERE/rootfs/modules" "$R/etc/modules"
	mkdir -p "$R/etc/rc.conf.d"
	install -m 0644 "$HERE/rootfs/timing.conf" "$R/etc/rc.conf.d/r36s-timing.conf"
	# Services of a runlevel started in parallel (the boot was ~10 s of
	# one-at-a-time service scripts on the RK3326)
	sed -i 's/^#\?rc_parallel=.*/rc_parallel="YES"/' "$R/etc/rc.conf"
	grep -q '^rc_parallel="YES"' "$R/etc/rc.conf" || echo 'rc_parallel="YES"' >> "$R/etc/rc.conf"
	# / and the data partition read-only at power off and reboot (ROOT
	# clean, see the script)
	install -m 0755 "$HERE/rootfs/r36s-shutdown.initd" "$R/etc/init.d/r36s-shutdown"
	# Boot watchdog until the end of the boot (see the script), started
	# before OpenRC
	grep -q r36s/bootwatch "$R/etc/inittab" ||
		sed -i 's|^::sysinit:/sbin/openrc sysinit$|::sysinit:/usr/libexec/r36s/bootwatch\n&|' "$R/etc/inittab"
	grep -q ttyS5 "$R/etc/inittab" ||
		echo 'ttyS5::respawn:/sbin/getty -L 1500000 ttyS5 vt100' >> "$R/etc/inittab"

	# The frontend on tty1 instead of the login prompt (see rootfs/frontend):
	# the home screen (Pegasus, build_pegasus below), then the game in
	# RetroArch (run-core) or RetroArch's menu, then the home screen again.
	# Its games: the systems of rootfs/systems.list (make-metadata).
	sed -i 's|^tty1::respawn:.*|tty1::respawn:/usr/libexec/r36s/frontend|' "$R/etc/inittab"
	mkdir -p "$R/usr/libexec/r36s" "$R/usr/share/r36s" "$R/usr/share/libretro/autoconfig/udev"
	install -m 0755 "$HERE/rootfs/frontend" "$HERE/rootfs/run-core" \
		"$HERE/rootfs/log" "$HERE/rootfs/bootwatch" "$R/usr/libexec/r36s/"
	install -m 0644 "$HERE/rootfs/systems.list" "$R/usr/share/r36s/systems.list"
	# Vulkan on the Mali-G31 (PanVK, VULKAN=1) for login shells only: games
	# stay on GL
	if [ "$VULKAN" = 1 ]; then
		install -D -m 0644 "$HERE/rootfs/r36s-panvk.sh" "$R/etc/profile.d/r36s-panvk.sh"
	fi
	# RetroArch: defaults (copied to ~/.config/retroarch once) and the
	# settings aArkOS relies on (applied at every start, --appendconfig)
	install -m 0644 "$HERE/rootfs/retroarch.cfg" "$HERE/rootfs/retroarch-aarkos.cfg" \
		"$R/usr/share/r36s/"
	# Default core options (rootfs/core-options/README), copied by run-core
	rm -rf "$R/usr/share/r36s/core-options"
	cp -r "$HERE/rootfs/core-options" "$R/usr/share/r36s/core-options"
	rm -f "$R/usr/share/r36s/core-options/README"
	# The sound card's mixer: dmix at 44100 Hz (see rootfs/asound.conf)
	install -m 0644 "$HERE/rootfs/asound.conf" "$R/etc/asound.conf"
	# aArkOS theme of RetroArch's menu (RGUI): colours from the theme file
	# (rootfs/theme/aarkos.theme, also used by the Rust programs) + wallpaper
	install -D -m 0644 -t "$R/usr/share/r36s/rgui" "$HERE"/rootfs/rgui/aarkos-wallpaper.png
	rgui_theme "$HERE/rootfs/theme/aarkos.theme" > "$R/usr/share/r36s/rgui/aarkos.cfg"
	install -m 0644 "$HERE/rootfs/R36S-Gamepad.cfg" "$R/usr/share/libretro/autoconfig/udev/"
	install -m 0755 "$HERE/rootfs/roms.start" "$R/etc/local.d/20-roms.start"
	# Suspend helper, used by the system menu (power key, power menu, sleep
	# after N minutes)
	mkdir -p "$R/usr/libexec/r36s"
	install -m 0755 "$HERE/rootfs/suspend" "$R/usr/libexec/r36s/"
	# The test of new performance tweaks (Settings > Tweaks), run by the
	# frontend after the firmware booted them as a trial
	install -m 0755 "$HERE/rootfs/tweak-test" "$R/usr/libexec/r36s/"
	# The system menu daemon:
	# FN menus over whatever is on screen (game paused), Settings, the power
	# key (short press: sleep or the power menu; held: the power menu), the
	# volume pop-up, dim / screen off / sleep timers. It keeps the settings
	# in memory and saves them; r36s-settings restores them at boot. The UI
	# programs are Rust (src/): the pocket kit (ui::pocket), its pixel font
	# and icons built in; the menu sounds go through aplay (alsa-utils).
	build_rust
	install -m 0755 "$RUST_OUT/r36s-sysmenu" "$R/usr/bin/r36s-sysmenu"
	# The display goes through r36s-sysmenu (DRM master): the frontend starts
	# the home screen and RetroArch with a DRM lease (docs/contracts.md, C10/C11)
	install -m 0755 "$RUST_OUT/aarkos-lease-run" "$R/usr/bin/aarkos-lease-run"
	install -m 0755 "$HERE/rootfs/r36s-settings" "$R/usr/bin/r36s-settings"
	install -m 0755 "$HERE/rootfs/r36s-settings.initd" "$R/etc/init.d/r36s-settings"
	install -m 0755 "$HERE/rootfs/r36s-sysmenu.initd" "$R/etc/init.d/r36s-sysmenu"
	# src/lease: the LD_PRELOAD shim that hands RetroArch its DRM lease
	# (/usr/lib/libaarkos-lease.so), and the lease test tools (run once at
	# boot when BOOT has a file named "lease-test"). C for musl, as
	# RetroArch: built with Alpine's own compiler, removed again afterwards.
	rm -rf "$R/tmp/lease" && mkdir -p "$R/tmp/lease"
	cp "$HERE"/src/lease/*.c "$HERE/src/lease/Makefile" "$R/tmp/lease/"
	in_chroot "
		apk add --no-cache --virtual .lease-build build-base libdrm-dev linux-headers >/dev/null
		make -s -C /tmp/lease
		apk del --no-cache .lease-build >/dev/null
	"
	install -m 0644 "$R/tmp/lease/libaarkos-lease.so" "$R/usr/lib/libaarkos-lease.so"
	install -D -m 0755 -t "$R/usr/libexec/r36s/lease-test" \
		"$R/tmp/lease/lease-demo" "$R/tmp/lease/lease-client" "$HERE/src/lease/lease-test"
	install -m 0644 "$R/tmp/lease/libaarkos-lease.so" "$R/usr/libexec/r36s/lease-test/"
	rm -rf "$R/tmp/lease"
	if [ "$VULKAN" = 1 ]; then build_panvk; fi
	build_retroarch
	build_parallel_n64
	if [ "$MUPEN" = 1 ]; then build_mupen64plus_next; fi
	build_pegasus
	install_pegasus
	# Compressed swap in RAM (only 1 GB of RAM)
	install -m 0755 "$HERE/rootfs/r36s-zram.initd" "$R/etc/init.d/r36s-zram"
	install -m 0644 "$HERE/rootfs/r36s-zram.confd" "$R/etc/conf.d/r36s-zram"
	install -m 0644 "$HERE/rootfs/r36s-zram.sysctl" "$R/etc/sysctl.d/r36s-zram.conf"
	# Blue LED: on since U-Boot, off when the boot is over
	install -m 0755 "$HERE/rootfs/r36s-led.initd" "$R/etc/init.d/r36s-led"
	# SoC watchdog: a hung console resets by itself (see the script)
	install -m 0755 "$HERE/rootfs/r36s-watchdog.initd" "$R/etc/init.d/r36s-watchdog"
	# USB to a computer (the setting usb_pc): the games card over MTP
	# (umtprd) and a console on a USB serial port, see rootfs/usb-gadget
	install -m 0755 "$HERE/rootfs/usb-gadget" "$HERE/rootfs/usb-console" \
		"$HERE/rootfs/usb-files" "$R/usr/libexec/r36s/"
	install -D -m 0644 "$HERE/rootfs/umtprd.conf" "$R/etc/umtprd/umtprd.conf"
	install -m 0755 "$HERE/rootfs/r36s-usb.initd" "$R/etc/init.d/r36s-usb"
	# Updates dropped in EASYROMS:/updates (staged here, installed by the
	# firmware, see rootfs/r36s-update)
	install -m 0755 "$HERE/rootfs/r36s-update" "$R/usr/libexec/r36s/update"
	install -m 0755 "$HERE/rootfs/r36s-update.initd" "$R/etc/init.d/r36s-update"
	# A/B slots: the state in U-Boot's environment (docs/plan-ab-slots.md)
	install -m 0755 "$W/fw_printenv" "$R/usr/sbin/fw_printenv"
	ln -sf fw_printenv "$R/usr/sbin/fw_setenv"
	install -m 0644 "$W/fw_env.config" "$R/etc/fw_env.config"
	install -m 0755 "$HERE/rootfs/slot" "$R/usr/libexec/r36s/"
	# Wi-Fi on USB adapters (the setting wifi, Settings > Network): one
	# wpa_supplicant per adapter, started by udev, see rootfs/wifi
	install -m 0755 "$HERE/rootfs/wifi" "$R/usr/libexec/r36s/"
	install -D -m 0644 "$HERE/rootfs/r36s-wifi.rules" "$R/etc/udev/rules.d/90-r36s-wifi.rules"

	in_chroot "
		# udev, not mdev: RetroArch's udev input/joypad drivers need its
		# device database (with mdev they find nothing and RetroArch exits)
		for s in devfs dmesg udev udev-trigger udev-settle; do rc-update add \$s sysinit; done
		rc-update add udev-postmount default
		# osclock, not hwclock: the kernel sets the time from the RTC
		# itself (rtc-rk808 is rtc0, RTC_HCTOSYS), the system menu writes it
		# back (hwclock -w); osclock only provides "clock" to syslog. No
		# seedrng: the kernel's RNG needs no seed file.
		for s in localmount modules sysctl hostname bootmisc syslog osclock networking; do rc-update add \$s boot; done
		rc-update add local default
		rc-update add r36s-settings default
		rc-update add r36s-sysmenu default
		rc-update add r36s-zram boot
		rc-update add r36s-watchdog boot
		rc-update add r36s-led default
		rc-update add r36s-usb default
		rc-update add r36s-update default
		for s in mount-ro killprocs savecache r36s-shutdown; do rc-update add \$s shutdown; done
		passwd -d root >/dev/null
	"
	chroot_umount
	trap - EXIT
}

build_dtb() {
	local KVER="$1" H="$R/usr/src/linux-headers-$1"
	log "Device tree"
	# rk3326.dtsi/px30.dtsi and dt-bindings from the matching kernel tag
	local TAG="v${KVER%%-*}"
	local D="$W/dt"
	rm -rf "$D"; mkdir -p "$D/rockchip"
	local B="https://git.kernel.org/pub/scm/linux/kernel/git/stable/linux.git/plain"
	for f in px30.dtsi rk3326.dtsi; do
		curl -fsSL "$B/arch/arm64/boot/dts/rockchip/$f?h=$TAG" -o "$D/rockchip/$f"
	done
	cp "$PROJ"/kernel/dts/rk3326-r36s-*.dts "$PROJ"/kernel/dts/rk3326-r36s-*.dtsi "$D/rockchip/"
	rm -rf "$R/boot/dtbs"; mkdir -p "$R/boot/dtbs"
	local b
	for b in $BOARDS; do
		cpp -nostdinc -undef -D__DTS__ -x assembler-with-cpp \
			-I "$H/include" -I "$D/rockchip" \
			"$D/rockchip/rk3326-r36s-$b.dts" -o "$D/r36s-$b.pre"
		dtc -q -I dts -O dtb -@ -o "$R/boot/dtbs/rk3326-r36s-$b.dtb" "$D/r36s-$b.pre"
	done
	ls -l "$R/boot/dtbs"

	# Laid out on the FWx partitions as in kernel/dts (stage_image): dtbs/ holds the board
	# trees, dtbs/overlays/ the panels, dtbs/variants/ the board variants.
	# Panel overlays: kernel/dts/overlays/*.dtso -> dtbs/overlays/; the one
	# for this device is also mipi-panel.dtbo (on BOOT), which U-Boot
	# applies to the board tree at every boot.
	mkdir -p "$R/boot/dtbs/overlays"
	local o
	for o in "$PROJ"/kernel/dts/overlays/*.dtso; do
		dtc -q -I dts -O dtb -@ -o "$R/boot/dtbs/overlays/$(basename "${o%.dtso}").dtbo" "$o"
	done
	cp "$R/boot/dtbs/overlays/$PANEL.dtbo" "$R/boot/dtbs/mipi-panel.dtbo"
	# Board variant overlays (kernel/dts/variants/<family>-<variant>.dtso,
	# with dt-bindings macros) -> dtbs/variants/
	mkdir -p "$R/boot/dtbs/variants"
	for o in "$PROJ"/kernel/dts/variants/*.dtso; do
		cpp -nostdinc -undef -D__DTS__ -x assembler-with-cpp -I "$H/include" "$o" -o "$D/variant.pre"
		dtc -q -I dts -O dtb -@ -Wno-gpios_property \
			-o "$R/boot/dtbs/variants/$(basename "${o%.dtso}").dtbo" "$D/variant.pre"
	done
	cp "$PROJ/kernel/dts/overlays/panel-ids.txt" "$R/boot/dtbs/overlays/panel-ids.txt"
	cp "$PROJ/kernel/dts/board-ids.txt" "$R/boot/dtbs/board-ids.txt"
	ls -lR "$R/boot/dtbs"
}

# --------------------------------------------------------------------------
stage_modules() {
	log "Extra kernel modules (built inside the aarch64 chroot)"
	binfmt_setup
	local KVER TAG M
	KVER="$(cat "$W/kver")"
	TAG="v${KVER%%-*}"
	M="$R/tmp/r36s-mod"
	rm -rf "$M"; mkdir -p "$M"
	cp "$HERE/kernel/modules/Kbuild" "$HERE/kernel/modules/panel-generic-dsi.c" \
		"$HERE/kernel/modules/px30-ddr.c" "$HERE/kernel/modules/px30-bus.c" \
		"$HERE/kernel/modules/r36s-joypad.c" "$M/"
	local B="https://git.kernel.org/pub/scm/linux/kernel/git/stable/linux.git/plain"
	curl -fsSL "$B/drivers/input/keyboard/gpio_keys.c?h=$TAG" -o "$M/gpio_keys.c"
	curl -fsSL "$B/drivers/iio/multiplexer/iio-mux.c?h=$TAG" -o "$M/iio-mux.c"
	curl -fsSL "$B/drivers/mux/gpio.c?h=$TAG" -o "$M/gpio.c"
	# The Rockchip kernel's fuel gauge and charger (rk817_bsp, see
	# kernel/modules/rk817-bsp), replacing Alpine's rk817_charger below
	cp -r "$HERE/kernel/modules/rk817-bsp" "$M/"
	# The rtl8xxxu USB Wi-Fi driver with ArchR's crash fixes (see the
	# patch), replacing Alpine's below; several files, in its own directory
	mkdir -p "$M/rtl8xxxu"
	local f
	for f in Makefile core.c 8188e.c 8188f.c 8192c.c 8192e.c 8192f.c 8710b.c \
		8723a.c 8723b.c regs.h rtl8xxxu.h; do
		curl -fsSL "$B/drivers/net/wireless/realtek/rtl8xxxu/$f?h=$TAG" -o "$M/rtl8xxxu/$f"
	done
	patch -d "$M/rtl8xxxu" -p1 --no-backup-if-mismatch -s < "$HERE/kernel/modules/rtl8xxxu.patch"
	# The DDR monitor with the PX30 added (see the patch), replacing
	# Alpine's below: px30-ddr scales the DDR with its counters
	curl -fsSL "$B/drivers/devfreq/event/rockchip-dfi.c?h=$TAG" -o "$M/rockchip-dfi.c"
	patch -d "$M" -p1 --no-backup-if-mismatch -s < "$HERE/kernel/modules/rockchip-dfi.patch"
	# The RK817 core that keeps the RTC running (see the patch), replacing
	# Alpine's below
	curl -fsSL "$B/drivers/mfd/rk8xx-core.c?h=$TAG" -o "$M/rk8xx-core.c"
	patch -d "$M" -p1 --no-backup-if-mismatch -s < "$HERE/kernel/modules/rk8xx-core.patch"
	# The RK817's RTC without the 31 November conversion (see the patch),
	# replacing Alpine's below
	curl -fsSL "$B/drivers/rtc/rtc-rk808.c?h=$TAG" -o "$M/rtc-rk808.c"
	patch -d "$M" -p1 --no-backup-if-mismatch -s < "$HERE/kernel/modules/rtc-rk808.patch"
	# The RK817's RTC without the 31 November conversion (see the patch),
	# replacing Alpine's below
	curl -fsSL "$B/drivers/rtc/rtc-rk808.c?h=$TAG" -o "$M/rtc-rk808.c"
	patch -d "$M" -p1 --no-backup-if-mismatch -s < "$HERE/kernel/modules/rtc-rk808.patch"
	# The Rockchip display driver with a rate switch that only changes the
	# vertical blank (the panel's 50 Hz mode) without a modeset, so the panel
	# does not blink (see the patch); replaces Alpine's below
	mkdir -p "$M/rockchipdrm"
	for f in Makefile analogix_dp-rockchip.c cdn-dp-core.c cdn-dp-core.h \
		cdn-dp-reg.c cdn-dp-reg.h dw-mipi-dsi-rockchip.c dw-mipi-dsi2-rockchip.c \
		dw_dp-rockchip.c dw_hdmi-rockchip.c dw_hdmi_qp-rockchip.c \
		inno_hdmi-rockchip.c rk3066_hdmi.c rk3066_hdmi.h rockchip_drm_drv.c \
		rockchip_drm_drv.h rockchip_drm_fb.c rockchip_drm_fb.h rockchip_drm_gem.c \
		rockchip_drm_gem.h rockchip_drm_vop.c rockchip_drm_vop.h \
		rockchip_drm_vop2.c rockchip_drm_vop2.h rockchip_lvds.c rockchip_lvds.h \
		rockchip_rgb.c rockchip_rgb.h rockchip_vop2_reg.c rockchip_vop_reg.c \
		rockchip_vop_reg.h; do
		curl -fsSL "$B/drivers/gpu/drm/rockchip/$f?h=$TAG" -o "$M/rockchipdrm/$f"
	done
	patch -d "$M/rockchipdrm" -p1 --no-backup-if-mismatch -s < "$HERE/kernel/modules/rockchip-vop-vfp.patch"
	# The MMC core with the SD card power fixes and the slots that share
	# their I/O regulator (see the patch), replacing Alpine's below. Only
	# mmc_core itself: Alpine's mmc_block, pwrseq_* and sdio_uart stay.
	mkdir -p "$M/mmc_core"
	for f in Makefile bus.c bus.h card.h core.c core.h crypto.c crypto.h \
		debugfs.c host.c host.h mmc.c mmc_ops.c mmc_ops.h pwrseq.c pwrseq.h \
		quirks.h regulator.c sd.c sd.h sd_ops.c sd_ops.h sd_uhs2.c sdio.c \
		sdio_bus.c sdio_bus.h sdio_cis.c sdio_cis.h sdio_io.c sdio_irq.c \
		sdio_ops.c sdio_ops.h slot-gpio.c slot-gpio.h; do
		curl -fsSL "$B/drivers/mmc/core/$f?h=$TAG" -o "$M/mmc_core/$f"
	done
	patch -d "$M/mmc_core" -p1 --no-backup-if-mismatch -s < "$HERE/kernel/modules/mmc_core.patch"
	sed -i -E '/^obj-\$\(CONFIG_(PWRSEQ_|MMC_BLOCK|MMC_TEST|SDIO_UART)/d; /^mmc_block-objs/d' \
		"$M/mmc_core/Makefile"
	# The OTG port's controller with ROCKNIX's RK3326 fixes for the device
	# role (see the patch), replacing Alpine's below. Only dwc2 itself:
	# Alpine's dwc2_pci stays.
	mkdir -p "$M/dwc2"
	for f in Makefile core.c core.h core_intr.c debug.h debugfs.c drd.c gadget.c \
		hcd.c hcd.h hcd_ddma.c hcd_intr.c hcd_queue.c hw.h params.c platform.c; do
		curl -fsSL "$B/drivers/usb/dwc2/$f?h=$TAG" -o "$M/dwc2/$f"
	done
	patch -d "$M/dwc2" -p1 --no-backup-if-mismatch -s < "$HERE/kernel/modules/dwc2.patch"
	sed -i -E '/^(obj-\$\(CONFIG_USB_DWC2_PCI\)|dwc2_pci-y)/d' "$M/dwc2/Makefile"
	# Its PHY, whose OTG port stays on when dwc2 needs it (see the
	# patch), replacing Alpine's below. Not in the firmware: no gadget there.
	curl -fsSL "$B/drivers/phy/rockchip/phy-rockchip-inno-usb2.c?h=$TAG" -o "$M/phy-rockchip-inno-usb2.c"
	patch -d "$M" -p1 --no-backup-if-mismatch -s < "$HERE/kernel/modules/phy-rockchip-inno-usb2.patch"
	# The gadget functions Alpine leaves out: FunctionFS (MTP) and ACM (the
	# console over USB), for rootfs/usb-gadget
	cp -r "$HERE/kernel/modules/usb-gadget" "$M/"
	for f in function/f_fs.c function/u_fs.h function/f_acm.c function/u_serial.h \
		u_os_desc.h configfs.h; do
		curl -fsSL "$B/drivers/usb/gadget/$f?h=$TAG" -o "$M/usb-gadget/${f#function/}"
	done

	trap chroot_umount EXIT
	chroot_mount
	in_chroot "
		apk add --no-cache --virtual .r36s-build build-base linux-stable-dev
		make -C /usr/src/linux-headers-$KVER M=/tmp/r36s-mod -j\$(nproc) modules
		mkdir -p /lib/modules/$KVER/extra
		find /tmp/r36s-mod -name '*.ko' -exec install -m 0644 {} /lib/modules/$KVER/extra/ \;
		# ours (extra/) instead of Alpine's: depmod would prefer kernel/
		rm -f /lib/modules/$KVER/kernel/drivers/power/supply/rk817_charger.ko* \
			/lib/modules/$KVER/kernel/drivers/net/wireless/realtek/rtl8xxxu/rtl8xxxu.ko* \
			/lib/modules/$KVER/kernel/drivers/devfreq/event/rockchip-dfi.ko* \
			/lib/modules/$KVER/kernel/drivers/mfd/rk8xx-core.ko* \
			/lib/modules/$KVER/kernel/drivers/rtc/rtc-rk808.ko* \
			/lib/modules/$KVER/kernel/drivers/gpu/drm/rockchip/rockchipdrm.ko* \
			/lib/modules/$KVER/kernel/drivers/mmc/core/mmc_core.ko* \
			/lib/modules/$KVER/kernel/drivers/usb/dwc2/dwc2.ko* \
			/lib/modules/$KVER/kernel/drivers/phy/rockchip/phy-rockchip-inno-usb2.ko*
		depmod -a $KVER
		mkinitfs $KVER   # now with the panel driver for the splash
	"
	ls -l "$R/lib/modules/$KVER/extra"
	# The device tree needs dt-bindings headers from linux-stable-dev too
	build_dtb "$KVER"
	in_chroot "apk del --no-cache .r36s-build"
	rm -rf "$M"
	chroot_umount
	trap - EXIT
}

# --------------------------------------------------------------------------
stage_image() {
	log "SD card image"
	local IMG="$OUT/alpine-r36s.img" ZIP="$OUT/alpine-r36s-update.zip"
	local SQ="$W/SYSTEM" FW="$W/fw.itb" FAT="$W/fat.img" U="$W/update" S="$W/stage"
	# The card (GPT, see the layout at the top): loader, U-Boot environment
	# (left empty: U-Boot starts from its built-in one, slot A), p1 FWA and
	# p2 FWB (the same firmware in both), p3 BOOT with system A. ROOT and
	# EASYROMS are created by the initramfs at the first boot, filling the
	# card.
	# Output: out/alpine-r36s.img (whole card) and out/alpine-r36s-update.zip
	# (a build for an installed card: written to the slot not in use)
	rm -f "$OUT"/*.xz "$OUT/FIRMWARE" "$OUT/uImage" "$OUT/r36s-loader.bin" "$ZIP"
	rm -f "$SQ" "$FW" "$FAT" "$IMG"
	rm -rf "$U" "$S"; mkdir -p "$U" "$S"

	# The system slot: the rootfs with its kernel and initramfs in /boot,
	# nothing else from /boot (at runtime /boot is the BOOT partition; the
	# device trees are the firmware's, in FWx). run/*: state that rc-update
	# and apk leave in the build chroot (run/openrc...); at boot /run must
	# start empty
	# (each other entry of boot/ excluded by name: mksquashfs applies
	# excludes to pseudo files too, so no "boot/*" plus the three added)
	local e; set --
	for e in "$R"/boot/* "$R"/boot/.[!.]*; do
		[ -e "$e" ] || [ -L "$e" ] || continue
		case "${e##*/}" in Image|initramfs-stable|config-*) ;; *) set -- "$@" -e "boot/${e##*/}" ;; esac
	done
	mksquashfs "$R" "$SQ" -comp zstd -Xcompression-level 19 -noappend -quiet \
		-wildcards -e 'tmp/*' -e 'run/*' -e 'var/cache/apk/*' "$@"
	local list; list=$(unsquashfs -l "$SQ" | grep "^squashfs-root/boot")
	echo "$list"
	grep -qx 'squashfs-root/boot/Image' <<< "$list" &&
		grep -qx 'squashfs-root/boot/initramfs-stable' <<< "$list" ||
		{ log "SYSTEM: no /boot/Image or /boot/initramfs-stable in it"; exit 1; }
	ls -lh "$SQ"

	# FWx: a FIT image written raw, no file system (nothing to open or
	# change on a PC): FIRMWARE and the device trees (dtbs/ as kernel/dts
	# lays them out), each with its SHA-256, which U-Boot checks when it
	# takes it (imxtract). Image names: the path under dtbs/ with ',' for
	# '/' (overlays,r36s-panel4.dtbo); firmware/fw-extract unpacks them in
	# the firmware. This device's panel (mipi-panel.dtbo) and the panel ids
	# learnt on it are on BOOT
	mkdir -p "$S/fw"
	cp -r "$R/boot/dtbs" "$S/fw/dtbs"
	rm -f "$S/fw/dtbs/mipi-panel.dtbo" "$S/fw/dtbs/overlays/panel-ids.txt"
	cp "$W/firmware/FIRMWARE" "$S/fw/FIRMWARE"
	{
		printf '/dts-v1/;\n/ {\n\tdescription = "aArkOS firmware %s";\n\t#address-cells = <1>;\n\timages {\n' \
			"$(sed -n 's/^id=//p' "$W/firmware/firmware.txt")"
		{ echo FIRMWARE; ( cd "$S/fw/dtbs" && find . -type f | sed 's|^\./||' | sort ); } | while read -r f; do
			local src="$S/fw/dtbs/$f"
			[ "$f" = FIRMWARE ] && src="$S/fw/FIRMWARE"
			printf '\t\t%s {\n\t\t\tdescription = "%s";\n\t\t\ttype = "firmware";\n\t\t\tarch = "arm64";\n\t\t\tcompression = "none";\n\t\t\tdata = /incbin/("%s");\n\t\t\thash-1 { algo = "sha256"; };\n\t\t};\n' \
				"$(echo "$f" | tr / ,)" "$f" "$src"
		done
		printf '\t};\n\tconfigurations {\n\t\tdefault = "conf";\n\t\tconf { firmware = "FIRMWARE"; };\n\t};\n};\n'
	} > "$S/fw.its"
	"$W/u-boot-${UBOOT_VER#v}/tools/mkimage" -f "$S/fw.its" "$FW" >/dev/null
	[ "$(stat -c %s "$FW")" -le $((FW_SIZE_MB * 1048576)) ] || { echo "fw.itb is larger than FWx"; exit 1; }
	ls -lh "$FW"

	cat > "$W/README.txt" <<-'EOF'
	aArkOS - Alpine Linux for the R36S

	This partition (BOOT):
	SYSTEMA, SYSTEMB         the two systems (A/B slots): read-only images
	                         with the kernel and everything of the system.
	                         An update is written to the one not in use; if
	                         it does not reach Home within 2 starts, the
	                         console goes back to the other one by itself.
	SYSTEMA.txt, SYSTEMB.txt build id and date of each system (and the
	                         SHA-256 of every file of its build)
	config.txt               settings (display panel, board, tweaks), editable
	mipi-panel.dtbo          display panel of this device, applied by U-Boot
	                         to the board's device tree at every boot
	panel-ids.txt            panel controller id -> panel (learnt on the device)
	logs/                    logs of this boot (the boot before: logs/previous/):
	                           boot.log      timeline: seconds since power on |
	                                         stage | event (U-Boot, firmware,
	                                         Alpine, services, Home, games, tools,
	                                         system menu)
	                           system.log    kernel messages (firmware, Alpine)
	                                         and the system state 30 s after
	                                         the boot
	                           retroarch.log RetroArch
	                           pstore/       the kernel's dump of a panic
	                                         or oops of the boot before,
	                                         kept in RAM across a reset
	splash.ppm               (optional) custom 640x480 splash, PPM format
	wipe.list                what the recovery menu's Wipe data offers
	wipe-system              create an empty file with this name to wipe all
	                         changes to the systems (ROOT partition) at the
	                         next boot
	wipe-games               same for the games: formats EASYROMS (games,
	                         BIOS files, saves) at the next boot
	no-frontend              create an empty file with this name to get the
	                         console login instead of Home
	recovery                 create an empty file with this name to open the
	                         recovery menu at the next boot (used once)
	tweaks-good              the performance tweaks (config.txt ddr=,
	                         cpu_max=, gpu_max=, cpu_uv=, logic_uv=) that
	                         passed their test
	tweaks-trial             new tweaks being tried: if it is still here at
	                         power on, the test never ended and the good
	                         values go back into config.txt
	tweaks-result            how the last test of new tweaks ended

	Home is the first screen: Recently played (a game resumes where it was
	left), then the systems that have games, then Settings.
	Copy the games in EASYROMS/<system> (the folders are created at
	the first boot); Home lists them at every start. Games run in RetroArch,
	without its menu. Hold SELECT in a game: + START quit the game (back to
	Home), + R1/L1 save/load state, + R2 fast forward.

	FN, anywhere: brightness, volume, Settings and Power. In a game also
	continue, save and load state (slots with a picture), options (RetroArch's
	menu) and quit game; the game pauses while the menu is open.
	Settings: display (brightness, screen off after, dim, font), sound,
	system (performance, sleep after, power key, performance overlay, date
	and time, update), tweaks (memory, CPU and GPU top speeds with
	overclocks, CPU and logic undervolt: tested after a restart, kept only if
	the test passes), emulation (RetroArch's settings, reset them), about.
	POWER: a short press sleeps (or opens the power menu: Settings > System >
	Power key); held 1 s, the power menu (sleep, reboot, power off).
	A game is saved when it is quit and before sleep, reboot or power off,
	and resumes from there. VOLUME UP/DOWN change the volume at any time,
	FN + VOLUME UP/DOWN the brightness.

	The card:
	  loader     in front of the partitions (U-Boot, and its settings: which
	             system starts)
	  FWA, FWB   the firmware of system A and B (splash, charge screen, boot
	             and recovery menus) with the device trees; not shown on a PC
	  BOOT       FAT    this partition
	  ROOT       ext4   2 GB, the changes to each system (settings, packages)
	  EASYROMS   exFAT  rest of the card: games in /roms/<system>, BIOS
	                    files in /roms/bios, saves next to the games
	ROOT and EASYROMS are created at the first boot.

	Update: copy alpine-r36s-update.zip into the updates folder of the games
	card (EASYROMS, or "Games" over USB to a computer), then Settings >
	System > Update > Install. It is checked and written to the system not
	in use while you keep playing; the next restart copies your changes to
	it and starts the new system. If it does not reach Home within 2 starts, the
	console goes back to the system before, as it was. It leaves alone what
	is yours: config.txt, mipi-panel.dtbo, panel-ids.txt, the logs, the
	games. LOADER is the loader (U-Boot, in front of the partitions): at the
	next boot the firmware writes it there if it differs, checks it, and
	deletes the file.

	Boot menu:     hold VOLUME UP while powering on: start system A or B once.
	Recovery menu: hold VOLUME DOWN while powering on
	               (boot menu, continue boot, switch system, display panel,
	               board, wipe data, shell, restart, power off). Wipe data:
	               the changes to the systems (ROOT), the games (EASYROMS)
	               or both (wipe.list). Switch system: the other system
	               starts from now on.
	Display panel: wrong or black screen? Hold VOLUME UP + VOLUME DOWN while
	               powering on: the known panels are tried one after the
	               other (about 10 s each); press A when the picture is right.
	               With a working screen: recovery menu -> Display panel.
	               To choose the panel in advance: config.txt, panel=...
	Board:         the R36S comes on different boards (buttons, sticks and
	               display power wired differently). config.txt board=auto
	               recognises it; to choose: config.txt board=/variant=, or
	               recovery menu -> Board.
	Charge screen: shown when the device is turned on by plugging the charger;
	short press POWER = screen on/off, hold POWER = boot.
	Battery:       the % is kept by the PMIC, across power offs. After
	               another system it can be off at first: one full charge
	               (left plugged in until 100%) sets it right. When the
	               battery runs out, the device powers off by itself.
	EOF
	sed -i 's/$/\r/' "$W/README.txt"

	# Update archive: the system, the firmware slot image, the loader and
	# the shared files of BOOT; build.txt with the SHA-256 of each, the build
	# id is the start of the SHA-256 of that list, so any changed file gives
	# another id. Shown in the logs and in Settings > About; on BOOT as
	# SYSTEMx.txt next to the system it describes.
	ln "$SQ" "$U/SYSTEM" 2>/dev/null || cp "$SQ" "$U/SYSTEM"
	cp "$FW" "$U/fw.itb"
	cp "$W/uboot.bin" "$U/LOADER"
	cp "$W/README.txt" "$U/README.txt"
	sed 's/$/\r/' "$HERE/rootfs/wipe.list" > "$U/wipe.list"
	( cd "$U" && find . -type f | sed 's|^\./||' | LC_ALL=C sort | xargs -d '\n' sha256sum ) > "$W/build.sums"
	{ echo "# aArkOS build: SHA-256 of the build files (id = start of the SHA-256 of this list)"
	  echo "id=$(sha256sum < "$W/build.sums" | cut -c1-12)"
	  echo "date=$(date -u '+%Y-%m-%d %H:%M UTC')"
	  cat "$W/build.sums"; } > "$U/build.txt"
	rm -f "$W/build.sums"
	log "build $(sed -n 's/^id=//p' "$U/build.txt")"

	# p3 BOOT: system A, the shared files, this device's panel
	mkfs.vfat -C -F 32 -n "$FAT_LABEL" "$FAT" $((FAT_SIZE_MB * 1024)) >/dev/null
	mcopy -i "$FAT" "$SQ" ::/SYSTEMA
	mcopy -i "$FAT" "$U/build.txt" ::/SYSTEMA.txt
	mcopy -i "$FAT" "$U/README.txt" "$U/wipe.list" ::/
	# config.txt (panel=...), read by U-Boot and the firmware; CRLF for Windows
	sed 's/$/\r/' "$HERE/rootfs/config.txt" > "$W/config.txt"
	mcopy -i "$FAT" "$W/config.txt" ::/config.txt
	mcopy -i "$FAT" "$R/boot/dtbs/mipi-panel.dtbo" "$R/boot/dtbs/overlays/panel-ids.txt" ::/
	mdir -i "$FAT" ::/

	# GPT; the partitions at fixed places (U-Boot: mmc 1:1 FWA, 1:2 FWB,
	# 1:3 BOOT). FWA/FWB: a type of our own (FW_TYPE) that no system mounts
	# or gives a letter, "required" (Windows does not offer to delete them).
	# 1 MiB at the end for the backup GPT (moved to the end of the card by
	# the first boot).
	local fwa=$FW_START_MB fwb=$((FW_START_MB + FW_SIZE_MB)) boot=$((FW_START_MB + 2 * FW_SIZE_MB))
	local env_end=$(( $(sed -n 's/^CONFIG_ENV_OFFSET_REDUND=//p' "$HERE/bootloader/rk3326-handheld_defconfig") + \
		$(sed -n 's/^CONFIG_ENV_SIZE=//p' "$HERE/bootloader/rk3326-handheld_defconfig") ))
	[ "$env_end" -le $((fwa * 1048576)) ] || { echo "U-Boot environment overlaps FWA"; exit 1; }
	truncate -s "$((boot + FAT_SIZE_MB + 1))M" "$IMG"
	sfdisk -q "$IMG" <<-EOF
	label: gpt
	start=$((fwa * 2048)), size=$((FW_SIZE_MB * 2048)), type=$FW_TYPE, attrs="RequiredPartition", name="FWA"
	start=$((fwb * 2048)), size=$((FW_SIZE_MB * 2048)), type=$FW_TYPE, attrs="RequiredPartition", name="FWB"
	start=$((boot * 2048)), size=$((FAT_SIZE_MB * 2048)), type=EBD0A0A2-B9E5-4433-87C0-68B6B72699C7, name="BOOT"
	EOF
	dd if="$W/uboot.bin" of="$IMG" bs=512 seek=64 conv=notrunc status=none
	dd if="$FW" of="$IMG" bs=1M seek="$fwa" conv=notrunc status=none
	dd if="$FW" of="$IMG" bs=1M seek="$fwb" conv=notrunc status=none
	dd if="$FAT" of="$IMG" bs=1M seek="$boot" conv=notrunc status=none
	sfdisk -l "$IMG"

	# The zip: SYSTEM is zstd already, stored; the rest deflated
	rm -f "$FAT"
	python3 - "$ZIP" "$U" <<-'PY'
	import os, sys, zipfile
	zpath, root = sys.argv[1], sys.argv[2]
	with zipfile.ZipFile(zpath, "w") as z:
	    for d, _, files in sorted(os.walk(root)):
	        for f in sorted(files):
	            p = os.path.join(d, f)
	            comp = zipfile.ZIP_STORED if f == "SYSTEM" else zipfile.ZIP_DEFLATED
	            z.write(p, os.path.relpath(p, root), compress_type=comp, compresslevel=9)
	PY
	rm -rf "$U" "$S"
	python3 -m zipfile -l "$ZIP"
	ls -lh "$IMG" "$ZIP"
}

# --------------------------------------------------------------------------
stage_firmware() {
	log "Firmware (splash + kexec into Alpine)"
	binfmt_setup
	local KVER UPV MW="$W/firmware" KS
	KVER="$(cat "$W/kver")"
	UPV="${KVER%%-*}"
	KS="$MW/linux-$UPV"
	mkdir -p "$MW"

	if [ ! -d "$KS" ]; then
		curl -fsSL "https://cdn.kernel.org/pub/linux/kernel/v${UPV%%.*}.x/linux-$UPV.tar.xz" | tar -xJ -C "$MW"
	fi
	# Panel driver built in (copied every time: it changes with the project)
	cp "$HERE/kernel/modules/panel-generic-dsi.c" "$KS/drivers/gpu/drm/panel/"
	grep -q "panel-generic-dsi.o" "$KS/drivers/gpu/drm/panel/Makefile" ||
		echo "obj-y += panel-generic-dsi.o" >> "$KS/drivers/gpu/drm/panel/Makefile"
	# The gamepad driver too: the buttons of the board trees are its node
	cp "$HERE/kernel/modules/r36s-joypad.c" "$KS/drivers/input/misc/"
	grep -q "r36s-joypad.o" "$KS/drivers/input/misc/Makefile" ||
		echo "obj-y += r36s-joypad.o" >> "$KS/drivers/input/misc/Makefile"
	# The same fuel gauge and charger as Alpine's (rk817_bsp, see
	# stage_modules) instead of the mainline driver: the firmware's runs
	# first on every power on, and both must keep the gauge the same way
	rm -rf "$KS/drivers/power/supply/rk817-bsp"
	cp -r "$HERE/kernel/modules/rk817-bsp" "$KS/drivers/power/supply/"
	sed -i 's|^obj-$(CONFIG_CHARGER_RK817)[[:space:]]*+= rk817_charger.o$|obj-$(CONFIG_CHARGER_RK817)	+= rk817-bsp/|' \
		"$KS/drivers/power/supply/Makefile"
	grep -q "rk817-bsp/" "$KS/drivers/power/supply/Makefile"
	# The same RK817 core as Alpine's (see stage_modules): without it the
	# firmware, which has no RTC driver, would stop the clock at every power
	# on. The tree is kept between builds: patched once.
	patch -d "$KS/drivers/mfd" -p1 -R --dry-run -s -f \
		< "$HERE/kernel/modules/rk8xx-core.patch" >/dev/null 2>&1 ||
		patch -d "$KS/drivers/mfd" -p1 --no-backup-if-mismatch -s \
			< "$HERE/kernel/modules/rk8xx-core.patch"
	# The same dwc2 fixes as Alpine's (see stage_modules), for the dual
	# role of the OTG port (firmware/config.fragment). The tree keeps the
	# patch it has (.aarkos.patch): a changed one replaces it.
	local D="$KS/drivers/usb/dwc2"
	if ! cmp -s "$HERE/kernel/modules/dwc2.patch" "$D/.aarkos.patch"; then
		[ ! -f "$D/.aarkos.patch" ] ||
			patch -d "$D" -p1 -R -s < "$D/.aarkos.patch"
		patch -d "$D" -p1 --no-backup-if-mismatch -s \
			< "$HERE/kernel/modules/dwc2.patch"
		cp "$HERE/kernel/modules/dwc2.patch" "$D/.aarkos.patch"
	fi

	# Initramfs: no shared libraries at all. busybox-static from Alpine;
	# kexec, fdtoverlay / fdtput / fdtget (panel and board device trees) and r36s-input (keys / PMIC) built
	# static against musl inside the chroot (glibc static binaries are
	# ~10x bigger):
	#   kexec-tools without lzma/zstd, zlib only: vmlinuz-stable is a
	#     gzip EFI zboot image, Image and uImage need no decompressor
	#   fdtoverlay, fdtput, fdtget from dtc (the kernel's copy of fdtput and
	#     fdtget is stale: it no longer builds against its own util.h)
	local IR="$MW/initramfs" KXV=2.0.32 DTCV=1.7.2 S="$R/tmp/r36s-firmware"
	rm -rf "$IR" "$S"; mkdir -p "$IR"/{bin,sbin,dev,proc,sys,boot} "$S"
	[ -f "$MW/kexec-tools-$KXV.tar.xz" ] ||
		curl -fsSL "https://mirrors.edge.kernel.org/pub/linux/utils/kernel/kexec/kexec-tools-$KXV.tar.xz" \
			-o "$MW/kexec-tools-$KXV.tar.xz"
	tar -xJf "$MW/kexec-tools-$KXV.tar.xz" -C "$S"
	[ -f "$MW/dtc-$DTCV.tar.gz" ] ||
		curl -fsSL "https://git.kernel.org/pub/scm/utils/dtc/dtc.git/snapshot/dtc-$DTCV.tar.gz" \
			-o "$MW/dtc-$DTCV.tar.gz"
	tar -xzf "$MW/dtc-$DTCV.tar.gz" -C "$S"
	mv "$S/dtc-$DTCV" "$S/dtc"
	echo "#define DTC_VERSION \"DTC $DTCV\"" > "$S/dtc/version_gen.h"
	cp "$HERE/src/input/r36s-input.c" "$S/"
	cp "$HERE/firmware/fw-extract.c" "$S/"	# unpacks FWx (stage_image)
	# fw_printenv / fw_setenv (the A/B slot state in U-Boot's environment:
	# recovery "Switch system"): U-Boot's tools/env sources from our tree and
	# the headers they include (as its envtools build listed them, plus the
	# generated config), built static against musl below
	local UB="$W/u-boot-${UBOOT_VER#v}"
	mkdir -p "$S/uenv"
	( cd "$UB" && { ls tools/env/*.c; cat tools/env/.*.o.cmd | grep -o '^ *[^ /$][^ ]*\.[ch]' | tr -d ' ' |
		sed 's|^tools/env/\.\./\.\./||'; find include/generated include/config -name '*.h'; } |
		sort -u | xargs -d '\n' tar -cf - ) | tar -xf - -C "$S/uenv"
	trap chroot_umount EXIT
	chroot_mount
	in_chroot "
		apk add --no-cache --virtual .r36s-firmware busybox-static build-base linux-headers zlib-dev zlib-static
		cd /tmp/r36s-firmware/kexec-tools-$KXV
		./configure -q --without-lzma --without-zstd --without-xen CFLAGS=-Os LDFLAGS=-static >/dev/null
		make -s -j\$(nproc) >/dev/null
		cd /tmp/r36s-firmware/dtc
		for t in fdtoverlay fdtput fdtget; do
			gcc -static -Os -I libfdt -I . -o \$t \$t.c util.c libfdt/*.c
		done
		cd /tmp/r36s-firmware
		gcc -static -Os -Wall -o r36s-input r36s-input.c
		gcc -static -Os -Wall -I dtc/libfdt -o fw-extract fw-extract.c dtc/libfdt/fdt.c dtc/libfdt/fdt_ro.c
		cd /tmp/r36s-firmware/uenv
		gcc -static -Os -std=gnu11 -I tools -idirafter include -idirafter arch/arm/include \
			-idirafter dts/upstream/include -idirafter tools/env -DUSE_HOSTCC -DTEXT_BASE= \
			-o fw_printenv tools/env/fw_env_main.c tools/env/fw_env.c tools/env/crc32.c \
			tools/env/ctype.c tools/env/linux_string.c tools/env/env_attr.c tools/env/env_flags.c
		cd /tmp/r36s-firmware
		strip kexec-tools-$KXV/build/sbin/kexec dtc/fdtoverlay dtc/fdtput dtc/fdtget r36s-input fw-extract uenv/fw_printenv
	"
	cp "$R/bin/busybox.static" "$IR/bin/busybox"
	cp "$S/kexec-tools-$KXV/build/sbin/kexec" "$IR/sbin/kexec"
	cp "$S/dtc/fdtoverlay" "$S/dtc/fdtput" "$S/dtc/fdtget" "$S/r36s-input" "$S/fw-extract" "$IR/bin/"
	cp "$S/uenv/fw_printenv" "$IR/bin/"
	ln -s fw_printenv "$IR/bin/fw_setenv"
	mkdir -p "$IR/etc" "$IR/run"	# run: fw_printenv's lock
	cp "$W/fw_env.config" "$IR/etc/fw_env.config"
	in_chroot "apk del --no-cache .r36s-firmware"
	rm -rf "$S"
	chroot_umount
	trap - EXIT
	install -m 0755 "$HERE/firmware/init" "$IR/init"
	# splash.ppm ("R36S"), charge.ppm, charge-full.ppm, charge-error.ppm
	python3 "$HERE/firmware/make-images.py" "$MW/images" >/dev/null
	cp "$MW"/images/*.ppm "$IR/"
	# The firmware's own identity (its logs say which firmware ran, without
	# reading anything of the system it boots): the start of the SHA-256 of
	# its initramfs and its kernel inputs
	{ echo "id=$( { ( cd "$IR" && find . -type f | LC_ALL=C sort | xargs sha256sum )
	              sha256sum < "$HERE/firmware/config.fragment"
	              sha256sum < "$HERE/kernel/modules/panel-generic-dsi.c"
	              sha256sum < "$HERE/kernel/modules/r36s-joypad.c"
	              sha256sum < "$HERE/kernel/modules/dwc2.patch"
	              echo "$UPV"; } | sha256sum | cut -c1-12)"
	  echo "date=$(date -u '+%Y-%m-%d %H:%M UTC')"; } > "$MW/firmware.txt"
	cp "$MW/firmware.txt" "$IR/firmware.txt"
	log "firmware $(sed -n 's/^id=//p' "$MW/firmware.txt")"
	printf 'dir /dev 0755 0 0\nnod /dev/console 0600 0 0 c 5 1\n' > "$MW/initramfs.list"
	ls -lR "$IR" | head -30

	cd "$KS"
	# allnoconfig with the fragment (+ the initramfs, which the
	# compression choice depends on) as the symbols to keep
	{ cat "$HERE/firmware/config.fragment"
	  echo "CONFIG_INITRAMFS_SOURCE=\"$IR $MW/initramfs.list\""; } > "$MW/allno.config"
	make ARCH=arm64 CROSS_COMPILE=$CROSS KCONFIG_ALLCONFIG="$MW/allno.config" allnoconfig >/dev/null
	make ARCH=arm64 CROSS_COMPILE=$CROSS olddefconfig >/dev/null
	# Every symbol asked for must have survived olddefconfig
	local missing=0
	while IFS= read -r line; do
		case "$line" in CONFIG_*=*) ;; *) continue ;; esac
		grep -qxF "$line" .config || { echo "config: $line NOT applied"; missing=1; }
	done < "$HERE/firmware/config.fragment"
	[ $missing = 0 ] || { echo "fix firmware/config.fragment"; exit 1; }
	make ARCH=arm64 CROSS_COMPILE=$CROSS -j"$(nproc)" Image >/dev/null
	# uImage: one file with kernel + initramfs (already linked into the
	# Image) in a U-Boot legacy header; U-Boot starts it with bootm.
	# FW_COMP=gzip (default): U-Boot unpacks it to the load address. The
	#   only compression that both U-Boot and kexec-tools' uImage loader
	#   handle (the firmware kexecs /FIRMWARE into itself when it searches
	#   for the display panel).
	# FW_COMP=none: plain Image, nothing to unpack, U-Boot just moves it.
	# FW_COMP=lz4: fastest to unpack, but U-Boot only: the panel search
	#   cannot restart the firmware.
	# Load address 0x00200000 (bottom of RAM after BL31), well below the file
	# itself (kernel_addr_r 0x02080000) and the dtb (fdt_addr_r 0x01e00000).
	local src=arch/arm64/boot/Image
	rm -f "$MW/Image.z"
	case "$FW_COMP" in
	none) ;;
	gzip) gzip -9 -n -c "$src" > "$MW/Image.z"; src="$MW/Image.z" ;;
	lz4)
		command -v lz4 >/dev/null || apt-get install -y -qq lz4 >/dev/null
		lz4 -12 -f -q "$src" "$MW/Image.z"
		src="$MW/Image.z" ;;
	*) echo "FW_COMP must be gzip, none or lz4"; exit 1 ;;
	esac
	"$W/u-boot-${UBOOT_VER#v}/tools/mkimage" -A arm64 -O linux -T kernel -C "$FW_COMP" \
		-a 0x00200000 -e 0x00200000 -n "R36S firmware $UPV" \
		-d "$src" "$MW/FIRMWARE" >/dev/null
	rm -f "$MW/Image.z" "$MW/Image-firmware"
	ls -lh arch/arm64/boot/Image "$MW/FIRMWARE"
}

# --------------------------------------------------------------------------
STAGES=("$@")
[ ${#STAGES[@]} -gt 0 ] || STAGES=(uboot rootfs modules firmware image)
for s in "${STAGES[@]}"; do "stage_$s"; done
log "Done: $OUT/alpine-r36s.img"
