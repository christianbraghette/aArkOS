# SPDX-License-Identifier: GPL-3.0-or-later
# aArkOS: archr-launcher (ArchR's game launcher, GPL-2.0-or-later,
# https://github.com/archr-linux/archr-launcher) as an optional UI.
# Sourced by build.sh (stage_rootfs, after the packages): needs $HERE, $R,
# $W, in_chroot and log from it.
#
# The source: our fork (branch "aarkos", remote "upstream" = ArchR), a
# checkout at $ARCHR_LAUNCHER_SRC (default: next to the aArkOS repository).
# Built inside the rootfs chroot (Alpine's cargo, SDL2 and musl; SDL2 is
# dynamic, from Alpine's packages) and kept in $W/archr-launcher/<commit>/:
# a new commit (or uncommitted changes) builds it again.
ARCHR_LAUNCHER_SRC="${ARCHR_LAUNCHER_SRC:-$HERE/../archr-launcher}"
# eudev-libs: SDL 3 (under sdl2-compat) crashes in its KMS/DRM init without libudev
ARCHR_RUNTIME_PKGS="sdl2 sdl2_ttf sdl2_image sdl2_mixer eudev-libs bash"

build_archr_launcher() {
	local S="$ARCHR_LAUNCHER_SRC" ID C
	[ -f "$S/Cargo.toml" ] || { log "archr-launcher: no source at $S, skipped"; return 0; }
	ID="$(git -C "$S" rev-parse --short=12 HEAD)"
	git -C "$S" diff --quiet HEAD || ID="$ID-$(git -C "$S" diff HEAD | sha256sum | cut -c1-8)"
	C="$W/archr-launcher/$ID"
	if [ ! -x "$C/archr-launcher" ]; then
		log "archr-launcher $ID (not in $C: building it)"
		rm -rf "$R/tmp/archr-launcher" && mkdir -p "$R/tmp/archr-launcher"
		git -C "$S" ls-files -z --cached --others --exclude-standard |
			(cd "$S" && tar --null -T - -cf -) | tar -xf - -C "$R/tmp/archr-launcher"
		mkdir -p "$W/archr-launcher/cargo" "$R/tmp/archr-cargo"
		mount --bind "$W/archr-launcher/cargo" "$R/tmp/archr-cargo"
		in_chroot "
			apk add --no-cache --virtual .archr-build build-base cargo rust pkgconf \
				sdl2-dev sdl2_ttf-dev sdl2_image-dev sdl2_mixer-dev >/dev/null
			cd /tmp/archr-launcher
			CARGO_HOME=/tmp/archr-cargo CARGO_TARGET_DIR=/tmp/archr-cargo/target \
				cargo build --locked --release --package archr-launcher
		" || { umount "$R/tmp/archr-cargo"; return 1; }
		mkdir -p "$C"
		cp "$W/archr-launcher/cargo/target/release/archr-launcher" "$C/"
		umount "$R/tmp/archr-cargo"
		in_chroot "apk del --no-cache .archr-build >/dev/null"
		rm -rf "$R/tmp/archr-launcher"
	fi
	in_chroot "apk add --no-cache $ARCHR_RUNTIME_PKGS >/dev/null"
	install -m 0755 "$C/archr-launcher" "$R/usr/bin/archr-launcher"
	# the themes of the source (default and its examples); the translations
	mkdir -p "$R/usr/share/archr-launcher/themes" "$R/usr/share/archr-launcher/locales"
	rm -rf "$R/usr/share/archr-launcher/themes/"*
	cp -a "$S"/themes/* "$R/usr/share/archr-launcher/themes/"
	install -m 0644 "$S"/locales/*.toml "$R/usr/share/archr-launcher/locales/"
	install -Dm 0644 "$S/LICENSE" "$R/usr/share/licenses/archr-launcher/LICENSE"
	# the ArchR compatibility layer (rootfs/archr/)
	mkdir -p "$R/usr/share/archr"
	sh "$HERE/tools/make-archr-systems" "$HERE/rootfs/systems.list" > "$R/usr/share/archr/systems.cfg.new"
	mv -f "$R/usr/share/archr/systems.cfg.new" "$R/usr/share/archr/systems.cfg"
	install -m 0755 "$HERE/rootfs/archr/runemu.sh" "$R/usr/bin/runemu.sh"
	install -m 0755 "$HERE/rootfs/archr/systemctl" "$R/usr/bin/systemctl"
	install -m 0644 "$HERE/rootfs/archr/functions" "$R/etc/profile.d/001-functions"
	install -m 0755 "$HERE/rootfs/archr/archr-frontend" "$R/usr/libexec/r36s/archr-frontend"
	install -Dm 0644 "$HERE/rootfs/archr/gamecontrollerdb.txt" "$R/usr/share/aarkos/archr/gamecontrollerdb.txt"
}
