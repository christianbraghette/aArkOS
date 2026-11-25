#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# aArkOS: build a bootable Alpine Linux (edge, linux-stable) SD image for the R36S.
#
# Run as root on Debian/Ubuntu (WSL works):  bash build.sh [stage...]
# Stages: uboot rootfs modules firmware image   (default: all, in that order)
#
# Output: out/alpine-r36s.img (whole card) and out/alpine-r36s-update.zip
set -euo pipefail

HERE="$(cd "$(dirname "$0")" && pwd)"         # the aArkOS repository
PROJ="$HERE"
DTS="$PROJ/kernel/dts/rk3326-r36s.dts"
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
# Layout:  loader @ sector 64 | p1 FAT "BOOT" (firmware, kernel, rootfs.squashfs)
#          | p2 F2FS "ROOT" (overlay upper layer, 2 GB)
#          | p3 exFAT "EASYROMS" (games, rest of the card)
# Only p1 is in the image: the initramfs creates p2 and p3 at the first boot
# (the labels are also set in rootfs/init and firmware/init).
FAT_START_MB=32                         # loader lives in sectors 64..~32k
FAT_SIZE_MB=1024
FAT_LABEL="BOOT"
DATA_LABEL="ROOT"
CROSS=aarch64-linux-gnu-

EXTRA_PKGS="sfdisk f2fs-tools exfatprogs evtest
alsa-utils wpa_supplicant wireless-regdb linux-firmware-rtlwifi
linux-firmware-mediatek kernel-hooks
eudev udev-init-scripts udev-init-scripts-openrc"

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

# Rust UI programs (src/: aarkos-home, r36s-sysmenu) as static aarch64 musl binaries.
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
	ls -l "$RUST_OUT/aarkos-home" "$RUST_OUT/r36s-sysmenu"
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
	for p in "$HERE"/bootloader/0002-*.patch; do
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
	cp uboot.bin "$W/uboot.bin"
	ls -l "$W/uboot.bin"
}

# --------------------------------------------------------------------------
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
	features="base squashfs f2fs mmc r36s r36s-display r36s-splash r36s-firstboot"
	# R36S: own init (FAT boot + squashfs root + F2FS overlay, splash,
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

	# Raw Image (/boot/SYSTEM) for kexec (the hook also runs on every future kernel upgrade)
	in_chroot "/etc/kernel-hooks.d/50-r36s-image.hook stable $KVER"

	# Boot entries. U-Boot always starts /FIRMWARE (the R36S firmware); the
	# firmware reads this file and kexecs into the DEFAULT entry, or into
	# the one picked in its boot menu (hold VOLUME UP at power on). It lives
	# on the FAT partition, mounted at /boot at runtime: paths are relative
	# to the FAT root.
	mkdir -p "$R/boot/extlinux"
	cat > "$R/boot/extlinux/extlinux.conf" <<-EOF
	# R36S boot entries (editable from Windows).
	#
	# U-Boot starts /FIRMWARE, the R36S firmware (splash, charge screen,
	# recovery). It boots the DEFAULT entry below with kexec; hold VOLUME UP
	# at power on to choose another one, VOLUME DOWN for the recovery menu.
	# Only if /FIRMWARE is missing does U-Boot read this file itself
	# (vmlinuz-stable entries cannot be started that way).
	#
	# Useful extra options for the alpine APPEND:
	#   console=tty1   show boot messages on screen (put it last; covers the splash)
	#   r36s.splash    show the boot splash (display started in the initramfs)
	#   r36s.shell     shell on the serial console before switching root
	#   r36s.nooverlay changes kept in RAM only
	DEFAULT alpine
	TIMEOUT 0
	# No top-level MENU line: it would make U-Boot show a menu and wait

	LABEL alpine
	  MENU LABEL Alpine Linux $KVER
	  LINUX /SYSTEM
	  INITRD /initramfs-stable
	  FDT /rk3326-r36s.dtb
	  FDTOVERLAYS /overlays/mipi-panel.dtbo
	  APPEND log_buf_len=1M r36s.splash quiet loglevel=3 vt.global_cursor_default=0 console=ttyS5,1500000

	# Same kernel, started from the compressed vmlinuz-stable that apk
	# installs (smaller read, but kexec has to gunzip it).
	# logs/boot.log reports how long "kexec -l" took for each entry.
	LABEL alpine-z
	  MENU LABEL Alpine Linux $KVER (vmlinuz)
	  LINUX /vmlinuz-stable
	  INITRD /initramfs-stable
	  FDT /rk3326-r36s.dtb
	  FDTOVERLAYS /overlays/mipi-panel.dtbo
	  APPEND log_buf_len=1M r36s.splash quiet loglevel=3 vt.global_cursor_default=0 console=ttyS5,1500000
	EOF

	# System configuration. /, /boot (FAT), /data and /media/root-ro are
	# mounted by the initramfs, so fstab only has the extras.
	echo "r36s" > "$R/etc/hostname"
	printf '127.0.0.1\tr36s r36s.localdomain localhost\n::1\t\tlocalhost\n' > "$R/etc/hosts"
	cat > "$R/etc/fstab" <<-EOF
	# / = overlay(rootfs.squashfs on LABEL=$FAT_LABEL + LABEL=$DATA_LABEL/overlay)
	# mounted by the initramfs: /boot (FAT), /data, /media/root-ro
	tmpfs	/tmp	tmpfs	nosuid,nodev	0 0
	# Games, BIOS files and saves (exFAT, readable from Windows)
	LABEL=EASYROMS	/roms	exfat	noatime,nofail	0 0
	EOF
	mkdir -p "$R/data" "$R/media/root-ro" "$R/roms"
	install -m 0755 "$HERE/rootfs/logs.start" "$R/etc/local.d/90-logs.start"
	install -m 0755 "$HERE/rootfs/splash-end.start" "$R/etc/local.d/99-splash-end.start"
	printf 'auto lo\niface lo inet loopback\n' > "$R/etc/network/interfaces"
	cp "$HERE/rootfs/modules" "$R/etc/modules"
	mkdir -p "$R/etc/rc.conf.d"
	install -m 0644 "$HERE/rootfs/timing.conf" "$R/etc/rc.conf.d/r36s-timing.conf"
	grep -q ttyS5 "$R/etc/inittab" ||
		echo 'ttyS5::respawn:/sbin/getty -L 1500000 ttyS5 vt100' >> "$R/etc/inittab"

	# The frontend on tty1 instead of the login prompt (see rootfs/frontend):
	# Home (aarkos-home, installed with the Rust programs below), then the
	# game in RetroArch (run-core), a tool or RetroArch's menu, then Home
	# again. Home lists the systems of rootfs/systems.list that have games.
	sed -i 's|^tty1::respawn:.*|tty1::respawn:/usr/libexec/r36s/frontend|' "$R/etc/inittab"
	mkdir -p "$R/usr/libexec/r36s" "$R/usr/share/r36s" "$R/usr/share/libretro/autoconfig/udev"
	install -m 0755 "$HERE/rootfs/frontend" "$HERE/rootfs/run-core" \
		"$HERE/rootfs/log" "$R/usr/libexec/r36s/"
	install -m 0644 "$HERE/rootfs/systems.list" "$R/usr/share/r36s/systems.list"
	# RetroArch: defaults (copied to ~/.config/retroarch once) and the
	# settings aArkOS relies on (applied at every start, --appendconfig)
	install -m 0644 "$HERE/rootfs/retroarch.cfg" "$HERE/rootfs/retroarch-aarkos.cfg" \
		"$R/usr/share/r36s/"
	# aArkOS theme of RetroArch's menu (RGUI): colours + wallpaper
	install -D -m 0644 -t "$R/usr/share/r36s/rgui" "$HERE"/rootfs/rgui/aarkos.cfg \
		"$HERE"/rootfs/rgui/aarkos-wallpaper.png
	install -m 0644 "$HERE/rootfs/R36S-Gamepad.cfg" "$R/usr/share/libretro/autoconfig/udev/"
	# Buttons + sticks as one gamepad (SDL ignores gpio-keys on its own)
	${CROSS}gcc -static -Os -Wall -o "$R/usr/bin/r36s-gamepad" "$HERE/src/gamepad/r36s-gamepad.c"
	${CROSS}strip "$R/usr/bin/r36s-gamepad"
	install -m 0755 "$HERE/rootfs/r36s-gamepad.initd" "$R/etc/init.d/r36s-gamepad"
	install -m 0755 "$HERE/rootfs/roms.start" "$R/etc/local.d/20-roms.start"
	# Power key (short press = suspend, hold = power off); restart and power
	# off are also in the system menu and in Tools. r36s-input is the same
	# helper as in the firmware.
	${CROSS}gcc -static -Os -Wall -o "$R/usr/bin/r36s-input" "$HERE/src/input/r36s-input.c"
	${CROSS}strip "$R/usr/bin/r36s-input"
	mkdir -p "$R/usr/libexec/r36s"
	install -m 0755 "$HERE/rootfs/powerkey" "$HERE/rootfs/suspend" "$R/usr/libexec/r36s/"
	install -m 0755 "$HERE/rootfs/r36s-powerkey.initd" "$R/etc/init.d/r36s-powerkey"
	# Home (the launcher, run by the frontend) and the system menu: FN opens
	# it over whatever is on screen (game paused); VOLUME keys = volume,
	# FN + VOLUME = brightness. Settings (volume, brightness, performance
	# profile) go through r36s-settings, which saves them and restores them
	# at boot. The UI programs are Rust (src/), with the DejaVu fonts of the
	# build host (fonts-dejavu-core).
	build_rust
	install -m 0755 "$RUST_OUT/aarkos-home" "$R/usr/bin/aarkos-home"
	install -m 0755 "$RUST_OUT/r36s-sysmenu" "$R/usr/bin/r36s-sysmenu"
	install -D -m 0644 -t "$R/usr/share/aarkos/fonts" \
		/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf \
		/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf
	install -m 0755 "$HERE/rootfs/r36s-settings" "$R/usr/bin/r36s-settings"
	install -m 0755 "$HERE/rootfs/r36s-settings.initd" "$R/etc/init.d/r36s-settings"
	install -m 0755 "$HERE/rootfs/r36s-sysmenu.initd" "$R/etc/init.d/r36s-sysmenu"
	# Compressed swap in RAM (only 1 GB of RAM)
	install -m 0755 "$HERE/rootfs/r36s-zram.initd" "$R/etc/init.d/r36s-zram"
	install -m 0644 "$HERE/rootfs/r36s-zram.confd" "$R/etc/conf.d/r36s-zram"
	install -m 0644 "$HERE/rootfs/r36s-zram.sysctl" "$R/etc/sysctl.d/r36s-zram.conf"
	# Blue LED: on since U-Boot, off when the boot is over
	install -m 0755 "$HERE/rootfs/r36s-led.initd" "$R/etc/init.d/r36s-led"
	# Tools: scripts listed by Home, run by the frontend on tty1
	rm -rf "$R/usr/share/r36s/tools"
	mkdir -p "$R/usr/share/r36s/tools"
	install -m 0755 "$HERE"/rootfs/tools/*.sh "$R/usr/share/r36s/tools/"
	install -m 0644 "$HERE/rootfs/tools-lib" "$R/usr/libexec/r36s/tools-lib"

	in_chroot "
		# udev, not mdev: RetroArch's udev input/joypad drivers need its
		# device database (with mdev they find nothing and RetroArch exits)
		for s in devfs dmesg udev udev-trigger udev-settle; do rc-update add \$s sysinit; done
		rc-update add udev-postmount default
		for s in localmount modules sysctl hostname bootmisc syslog hwclock seedrng networking; do rc-update add \$s boot; done
		rc-update add local default
		rc-update add r36s-powerkey default
		rc-update add r36s-gamepad default
		rc-update add r36s-settings default
		rc-update add r36s-sysmenu default
		rc-update add r36s-zram boot
		rc-update add r36s-led default
		for s in mount-ro killprocs savecache; do rc-update add \$s shutdown; done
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
	cp "$DTS" "$D/rockchip/"
	cpp -nostdinc -undef -D__DTS__ -x assembler-with-cpp \
		-I "$H/include" -I "$D/rockchip" \
		"$D/rockchip/$(basename "$DTS")" -o "$D/r36s.pre"
	dtc -q -I dts -O dtb -@ -o "$R/boot/rk3326-r36s.dtb" "$D/r36s.pre"
	ls -l "$R/boot/rk3326-r36s.dtb"

	# Panel overlays: kernel/dts/overlays/*.dtso -> /overlays/panels/ on the
	# FAT partition; the one for this device is also /overlays/mipi-panel.dtbo,
	# which U-Boot applies to the base tree at every boot.
	rm -rf "$R/boot/overlays"
	mkdir -p "$R/boot/overlays/panels"
	local o
	for o in "$PROJ"/kernel/dts/overlays/*.dtso; do
		dtc -q -I dts -O dtb -@ -o "$R/boot/overlays/panels/$(basename "${o%.dtso}").dtbo" "$o"
	done
	cp "$R/boot/overlays/panels/$PANEL.dtbo" "$R/boot/overlays/mipi-panel.dtbo"
	cp "$PROJ/kernel/dts/overlays/panel-ids.txt" "$R/boot/overlays/panel-ids.txt"
	ls -l "$R/boot/overlays" "$R/boot/overlays/panels"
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
	cp "$HERE/kernel/modules/Kbuild" "$HERE/kernel/modules/panel-generic-dsi.c" "$M/"
	local B="https://git.kernel.org/pub/scm/linux/kernel/git/stable/linux.git/plain"
	curl -fsSL "$B/drivers/input/keyboard/gpio_keys.c?h=$TAG" -o "$M/gpio_keys.c"
	curl -fsSL "$B/drivers/input/joystick/adc-joystick.c?h=$TAG" -o "$M/adc-joystick.c"
	curl -fsSL "$B/drivers/iio/multiplexer/iio-mux.c?h=$TAG" -o "$M/iio-mux.c"
	curl -fsSL "$B/drivers/mux/gpio.c?h=$TAG" -o "$M/gpio.c"
	curl -fsSL "$B/drivers/input/misc/pwm-vibra.c?h=$TAG" -o "$M/pwm-vibra.c"

	trap chroot_umount EXIT
	chroot_mount
	in_chroot "
		apk add --no-cache --virtual .r36s-build build-base linux-stable-dev
		make -C /usr/src/linux-headers-$KVER M=/tmp/r36s-mod -j\$(nproc) modules
		mkdir -p /lib/modules/$KVER/extra
		install -m 0644 /tmp/r36s-mod/*.ko /lib/modules/$KVER/extra/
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
	local IMG="$OUT/alpine-r36s.img"
	local SQ="$W/rootfs.squashfs" FAT="$W/fat.img"
	# Only the loader and p1 (FAT, BOOT): ROOT (F2FS) and EASYROMS (exFAT)
	# are created by the initramfs at the first boot, filling the card.
	# Output: out/alpine-r36s.img (whole card) and out/alpine-r36s-update.zip
	# (the BOOT files to update an installed card)
	local ZIP="$OUT/alpine-r36s-update.zip"
	rm -f "$OUT"/*.xz "$OUT/FIRMWARE" "$OUT/uImage" "$OUT/r36s-loader.bin" \
		"$OUT/rk3326-r36s.dtb" "$ZIP"
	local img_mb=$((FAT_START_MB + FAT_SIZE_MB))
	local ub_sectors=$(( $(stat -c %s "$W/uboot.bin") / 512 + 64 ))
	[ "$ub_sectors" -lt $((FAT_START_MB * 2048)) ] || { echo "loader too big"; exit 1; }
	rm -f "$SQ" "$FAT" "$W/data.ext4" "$IMG"

	# Read-only system: everything except /boot, which is the FAT partition
	mksquashfs "$R" "$SQ" -comp zstd -Xcompression-level 19 -noappend -quiet \
		-wildcards -e 'boot/*' -e 'tmp/*' -e 'var/cache/apk/*'
	ls -lh "$SQ"

	# p1 FAT: kernel, initramfs, dtb, extlinux, squashfs, splash, logs
	mkfs.vfat -C -F 32 -n "$FAT_LABEL" "$FAT" $((FAT_SIZE_MB * 1024)) >/dev/null
	mcopy -i "$FAT" "$R/boot/SYSTEM" "$R/boot/initramfs-stable" "$R/boot/rk3326-r36s.dtb" \
		"$R/boot/vmlinuz-stable" "$R"/boot/config-* "$SQ" ::/
	mcopy -i "$FAT" -s "$R/boot/extlinux" "$R/boot/overlays" ::/
	mcopy -i "$FAT" "$W/firmware/FIRMWARE" ::/
	cat > "$W/README.txt" <<-'EOF'
	R36S - Alpine Linux

	rootfs.squashfs          read-only system image
	config.txt               settings (display panel), editable
	extlinux/extlinux.conf   boot entries and kernel command line (editable)
	FIRMWARE                 firmware with its initramfs, started by
	                         U-Boot: splash, charge screen, boot menu and
	                         recovery menu; it boots the DEFAULT entry of
	                         extlinux.conf with kexec
	rk3326-r36s.dtb          base device tree (used by FIRMWARE and Alpine)
	overlays/mipi-panel.dtbo display panel of this device, applied by U-Boot
	                         to the base device tree at every boot
	overlays/panel-ids.txt   panel controller id -> panel (learnt on the device)
	overlays/panels/         the known panels: copy one of them over
	                         mipi-panel.dtbo to switch panel
	build.txt                build id and SHA-256 of every file of the build
	SYSTEM, initramfs-stable Alpine kernel and initramfs (started by FIRMWARE)
	vmlinuz-stable           Alpine kernel as installed by apk; SYSTEM is
	                         extracted from it at every kernel upgrade
	logs/                    logs of this boot (the boot before: logs/previous/):
	                           boot.log      timeline: seconds since power on |
	                                         stage | event (U-Boot, firmware,
	                                         Alpine, services, Home, games, tools,
	                                         system menu)
	                           system.log    kernel messages (firmware, Alpine)
	                                         and the system state 30 s after
	                                         the boot
	                           retroarch.log RetroArch
	splash.ppm               (optional) custom 640x480 splash, PPM format
	wipe-system              create an empty file with this name to wipe all
	                         changes to the system (ROOT partition) at the
	                         next boot
	wipe-games               same for the games: formats EASYROMS (games,
	                         BIOS files, saves) at the next boot
	no-frontend              create an empty file with this name to get the
	                         console login instead of Home
	recovery                 create an empty file with this name to open the
	                         recovery menu at the next boot (used once;
	                         also Home: Tools -> Reboot to recovery)

	Home is the first screen: Recents (the last games played; a game resumes
	where it was left), then the systems that have games, then Tools (System
	info, Reset RetroArch settings, Restart, Power off, Reboot to recovery)
	and Advanced (RetroArch's own menu; Quit RetroArch goes back to Home).
	Copy the games in EASYROMS/<system> (the folders are created at
	the first boot); Home lists them at every start. Games run in RetroArch,
	without its menu. Hold SELECT in a game: + START quit the game (back to
	Home), + R1/L1 save/load state, + R2 fast forward.

	System menu: press FN, anywhere (games too: the game pauses while it is
	open). In a game: continue, save and load state (slots with a picture),
	quit game, advanced (RetroArch's menu). Always: volume, brightness,
	performance profile, screenshot (saved in EASYROMS/screenshots), sleep,
	restart, power off, reboot to recovery. A game is saved when it is quit
	and before sleep, restart or power off, and resumes from there.
	VOLUME UP/DOWN change the volume at any time, FN + VOLUME UP/DOWN the
	brightness.

	Partitions (the 2nd and 3rd are created at the first boot):
	  BOOT       FAT    this partition
	  ROOT       F2FS   2 GB, changes to the system (settings, packages)
	  EASYROMS   exFAT  rest of the card: games in /roms/<system>, BIOS
	                    files in /roms/bios, saves next to the games

	Update: unzip alpine-r36s-update.zip and copy its content onto this
	partition, replacing the files. It leaves alone what is yours: config.txt,
	extlinux/extlinux.conf, overlays/mipi-panel.dtbo, overlays/panel-ids.txt,
	the logs and the ROOT and EASYROMS partitions. The loader (U-Boot, in
	front of this partition) is only updated by writing the whole image.

	Boot menu:     hold VOLUME UP while powering on (entries of extlinux.conf).
	Recovery menu: hold VOLUME DOWN while powering on
	               (boot menu, continue boot, display panel, wipe data, shell,
	               restart, power off). Wipe data: the system (ROOT), the
	               games (EASYROMS) or both.
	If FIRMWARE is missing, U-Boot boots extlinux.conf by itself.
	Display panel: wrong or black screen? Hold VOLUME UP + VOLUME DOWN while
	               powering on: the known panels are tried one after the
	               other (about 10 s each); press A when the picture is right.
	               With a working screen: recovery menu -> Display panel.
	               To choose the panel in advance: config.txt, panel=...
	Charge screen: shown when the device is turned on by plugging the charger;
	short press POWER = screen on/off, hold POWER = boot.
	EOF
	sed -i 's/$/\r/' "$W/README.txt"
	mcopy -i "$FAT" "$W/README.txt" ::/README.txt
	# config.txt (panel=...), read by U-Boot and the firmware; CRLF for Windows
	sed 's/$/\r/' "$HERE/rootfs/config.txt" > "$W/config.txt"
	mcopy -i "$FAT" "$W/config.txt" ::/config.txt

	# Update archive content: the files of the BOOT partition that belong to
	# the build, laid out as on the partition (unzip, then copy onto BOOT).
	# Not in it: what the user or the device changes (config.txt,
	# extlinux.conf, mipi-panel.dtbo, panel-ids.txt, logs).
	local U="$W/update"
	rm -rf "$U"; mkdir -p "$U/overlays"
	mcopy -i "$FAT" ::/FIRMWARE ::/SYSTEM ::/initramfs-stable ::/rk3326-r36s.dtb \
		::/vmlinuz-stable ::/rootfs.squashfs ::/README.txt "$U/"
	mcopy -i "$FAT" "::/config-*" "$U/"
	mcopy -i "$FAT" -s ::/overlays/panels "$U/overlays/"
	# build.txt: SHA-256 of every build file; the build id is the start of
	# the SHA-256 of that list, so any changed file gives another id. Shown
	# in the logs and in Tools -> System info; on BOOT and in the update.
	( cd "$U" && find . -type f | sed 's|^\./||' | LC_ALL=C sort | xargs -d '\n' sha256sum ) > "$W/build.sums"
	{ echo "# aArkOS build: SHA-256 of the build files (id = start of the SHA-256 of this list)"
	  echo "id=$(sha256sum < "$W/build.sums" | cut -c1-12)"
	  echo "date=$(date -u '+%Y-%m-%d %H:%M UTC')"
	  cat "$W/build.sums"; } > "$U/build.txt"
	rm -f "$W/build.sums"
	mcopy -i "$FAT" "$U/build.txt" ::/build.txt
	log "build $(sed -n 's/^id=//p' "$U/build.txt")"
	mdir -i "$FAT" ::/

	truncate -s "${img_mb}M" "$IMG"
	# p1 bootable: U-Boot scans only bootable partitions for extlinux.conf
	printf 'start=%d, size=%d, type=c, bootable\n' \
		$((FAT_START_MB * 2048)) $((FAT_SIZE_MB * 2048)) \
		| sfdisk -q --label dos "$IMG"
	dd if="$W/uboot.bin" of="$IMG" bs=512 seek=64 conv=notrunc status=none
	dd if="$FAT" of="$IMG" bs=1M seek="$FAT_START_MB" conv=notrunc status=none
	sfdisk -l "$IMG"

	# Update archive ($U, prepared above)
	rm -f "$FAT"
	python3 - "$ZIP" "$U" <<-'PY'
	import os, sys, zipfile
	zpath, root = sys.argv[1], sys.argv[2]
	with zipfile.ZipFile(zpath, "w") as z:
	    for d, _, files in sorted(os.walk(root)):
	        for f in sorted(files):
	            p = os.path.join(d, f)
	            # rootfs.squashfs is zstd already: store it, deflate the rest
	            comp = zipfile.ZIP_STORED if f.endswith(".squashfs") else zipfile.ZIP_DEFLATED
	            z.write(p, os.path.relpath(p, root), compress_type=comp, compresslevel=9)
	PY
	rm -rf "$U"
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

	# Initramfs: no shared libraries at all. busybox-static from Alpine;
	# kexec, fdtoverlay (panel overlays) and r36s-input (keys / PMIC) built
	# static against musl inside the chroot (glibc static binaries are
	# ~10x bigger):
	#   kexec-tools without lzma/zstd, zlib only: vmlinuz-stable is a
	#     gzip EFI zboot image, Image and uImage need no decompressor
	#   fdtoverlay from the kernel's own copy of dtc + libfdt
	local IR="$MW/initramfs" KXV=2.0.32 S="$R/tmp/r36s-firmware"
	rm -rf "$IR" "$S"; mkdir -p "$IR"/{bin,sbin,dev,proc,sys,boot} "$S"
	[ -f "$MW/kexec-tools-$KXV.tar.xz" ] ||
		curl -fsSL "https://mirrors.edge.kernel.org/pub/linux/utils/kernel/kexec/kexec-tools-$KXV.tar.xz" \
			-o "$MW/kexec-tools-$KXV.tar.xz"
	tar -xJf "$MW/kexec-tools-$KXV.tar.xz" -C "$S"
	cp -r "$KS/scripts/dtc" "$S/dtc"
	cp "$HERE/src/input/r36s-input.c" "$S/"
	trap chroot_umount EXIT
	chroot_mount
	in_chroot "
		apk add --no-cache --virtual .r36s-firmware busybox-static build-base linux-headers zlib-dev zlib-static
		cd /tmp/r36s-firmware/kexec-tools-$KXV
		./configure -q --without-lzma --without-zstd --without-xen CFLAGS=-Os LDFLAGS=-static >/dev/null
		make -s -j\$(nproc) >/dev/null
		cd /tmp/r36s-firmware/dtc
		gcc -static -Os -I libfdt -o fdtoverlay fdtoverlay.c util.c libfdt/*.c
		cd /tmp/r36s-firmware
		gcc -static -Os -Wall -o r36s-input r36s-input.c
		strip kexec-tools-$KXV/build/sbin/kexec dtc/fdtoverlay r36s-input
	"
	cp "$R/bin/busybox.static" "$IR/bin/busybox"
	cp "$S/kexec-tools-$KXV/build/sbin/kexec" "$IR/sbin/kexec"
	cp "$S/dtc/fdtoverlay" "$S/r36s-input" "$IR/bin/"
	in_chroot "apk del --no-cache .r36s-firmware"
	rm -rf "$S"
	chroot_umount
	trap - EXIT
	install -m 0755 "$HERE/firmware/init" "$IR/init"
	# splash.ppm ("R36S"), charge.ppm, charge-full.ppm
	python3 "$HERE/firmware/make-images.py" "$MW/images" >/dev/null
	cp "$MW"/images/*.ppm "$IR/"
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
