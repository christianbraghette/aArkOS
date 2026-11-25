#!/bin/bash
# SPDX-License-Identifier: GPL-3.0-or-later
# aArkOS UI scenarios in QEMU (aarch64 "virt" + bochs-display), as root in
# WSL/Linux:
#   bash tests/qemu/run.sh [init-<scenario>|<scenario>]...   (default: init-sysmenu)
#   bash tests/qemu/run.sh all      every tests/qemu/init-* (one boot each),
#                                   then a PASS/FAIL/SKIP summary
# Exit code 1 when a scenario fails (a FAIL line, or no TEST-DONE: timeout
# or crash).
#
# Scenarios (each one is the guest's /init; see its header for the checks):
#   init-sysmenu     quick menu over a DRM app that is not a game: FN+VOL,
#                    pause/resume, settings file, boot.log lines, timing
#   init-game-menu   game menu over fakera with a game: sliders, save/load
#                    slots, preview, Quit game (QUIT), Options and
#                    Emulation > RetroArch settings (MENU_TOGGLE)
#   init-quick-menu  quick menu over Home: sliders, wrap, Settings, C7
#                    (sysmenu.cmd, Home's Settings row), volume pop-up
#   init-power       power key: short press suspends (stub), long press /
#                    "Power" / C7 "power" open the power menu, Cancel,
#                    Sleep, power_key=menu
#   init-settings    every Settings page, each value saved, C8 (SIGUSR1 on
#                    font change), Reset RetroArch settings, C9
#   init-idle        dim, screen off, swallowed waking press, sleep (short
#                    timeouts with AARKOS_IDLE_SCALE=1)
#   init-home        aarkos-home alone: lists, navigation, /run/r36s/launch
#   init-frontend    rootfs/frontend under busybox init on tty1: Home ->
#                    game -> system menu -> Home, recents, Advanced, Tools
#
# The guest is a small initramfs:
#   busybox, ld-musl, the DRM/input modules     from the last build.sh
#                                               (/root/r36s-build, read only)
#   /usr/bin/r36s-sysmenu, /usr/bin/aarkos-home  the Rust workspace (src/),
#                                               cargo run from src/
#       (aarkos-home is left out while it is the skeleton: the Home parts
#       print "SKIP"; /usr/libexec/r36s/aarkos-home links to it)
#   /usr/libexec/r36s/{frontend,run-core,log,make-playlists}, systems.list,
#   retroarch.cfg, tools/*.sh                   from rootfs/, at the paths
#                                               build.sh installs them to
#   /usr/libexec/r36s/suspend                   stub: "<ms> suspend" lines in
#                                               /tmp/suspend, writes
#                                               /run/r36s-resumed as the real one
#   /usr/share/aarkos/fonts                     DejaVu Sans (fonts-dejavu-core)
#   /usr/lib/libretro/<core>_libretro.so        a small fake file for every
#                                               core of systems.list
#   /roms (tmpfs, copied from /test/roms)       gba: Alpha Quest, Beta Racer,
#                                               notes.txt; nes: Delta Force,
#                                               Gamma Land; snes: empty
#   test helpers:
#     /usr/bin/retroarch  fakera.c: fake RetroArch (maps the core, DRM
#                         master, stdin commands, state files; logs to
#                         /tmp/ra-cmds and /tmp/ra-events)
#     /drmapp             DRM master on tty1 animating a bar; copied to
#                         /usr/bin/aarkos-home it records SIGUSR1/2 (C8/C9)
#     /fakepad            "R36S Gamepad" + "adc-keys" + "rk805 pwrkey"
#                         uinput devices, keys from the FIFO /tmp/pad
#     /fbgrab             the scanout buffer as PPM, or a pixel count
#     /evlog              logs the key events a plain reader of a device
#                         gets (presses swallowed by a grab are missing)
#     /usr/bin/r36s-settings  stub, logs the calls to /tmp/steps
#     /test/lib.sh        shared scenario helpers; /test/home-stub (C2
#                         stand-in for Home, see init-frontend)
# A scenario prints "BEGIN <name>" + base64 PPM + "END <name>" on the serial
# console: saved as tests/qemu/out/<scenario>-<name>.png (scenario without
# "init-"). The whole serial log is tests/qemu/out/<scenario>.log.
#
# Note: bochs copies frames to the display only on a page flip, so a QEMU
# window would never show the system menu; fbgrab reads the buffer itself,
# which is what the R36S display controller scans out.
#
# Environment:
#   QEMU_WORK        work folder (default /root/aarkos-qemu), wiped
#   CARGO_TARGET_DIR (default /root/aarkos-target)
#   WORKDIR          build.sh's folder (default /root/r36s-build), read only
#   QEMU_TIMEOUT     seconds per boot (default 300)
#   AARKOS_SRC       cargo workspace to build (default src/ of this repo)
#   AARKOS_ROOTFS    rootfs/ folder to take the scripts from (default: this repo's)
#   AARKOS_HOME_BIN  a prebuilt aarch64 aarkos-home to use instead of src/'s
#
# Needs: a previous build.sh, qemu-system-aarch64, gcc-aarch64-linux-gnu,
# Rust with the aarch64-unknown-linux-musl target, python3-pil,
# fonts-dejavu-core.
set -euo pipefail
T="$(cd "$(dirname "$0")" && pwd)"
REPO="$(cd "$T/../.." && pwd)"
SRC="${AARKOS_SRC:-$REPO/src}"
ROOTFS="${AARKOS_ROOTFS:-$REPO/rootfs}"
W="${QEMU_WORK:-/root/aarkos-qemu}"
B="${WORKDIR:-/root/r36s-build}"
R="$B/rootfs"
TARGET="${CARGO_TARGET_DIR:-/root/aarkos-target}"
TIMEOUT="${QEMU_TIMEOUT:-300}"
OUT="$T/out"
CROSS=aarch64-linux-gnu-
RUST_OUT="$TARGET/aarch64-unknown-linux-musl/release"

die() { echo "run.sh: $*" >&2; exit 2; }

# --- the scenarios to run
SCENARIOS=()
[ $# -eq 0 ] && set -- init-sysmenu
for a in "$@"; do
	if [ "$a" = all ]; then
		for f in "$T"/init-*; do SCENARIOS+=("$(basename "$f")"); done
	else
		a="$(basename "$a")"
		[ -f "$T/$a" ] || a="init-$a"
		[ -f "$T/$a" ] || die "no scenario $a in $T"
		SCENARIOS+=("$a")
	fi
done

for f in "$R/boot/SYSTEM" "$R/bin/busybox" "$B/kver"; do
	[ -e "$f" ] || die "$f missing: run build.sh once first"
done
for c in qemu-system-aarch64 ${CROSS}gcc python3 cpio; do
	command -v $c >/dev/null || die "$c not installed"
done
K="$(cat "$B/kver")"

# --- the base initramfs (shared by every scenario)
rm -rf "$W"
IR="$W/ir"
mkdir -p "$IR"/{bin,sbin,usr/sbin,lib,usr/bin,usr/lib/libretro,usr/libexec/r36s,usr/share/r36s/tools} \
	"$IR"/{usr/share/aarkos/fonts,dev,proc,sys,test,etc} "$OUT"
cp "$R/boot/SYSTEM" "$W/Image"
cp "$R/bin/busybox" "$IR/bin/"
ln -s busybox "$IR/bin/sh"
cp "$R/lib/ld-musl-aarch64.so.1" "$IR/lib/"
mkdir -p "$IR/lib/modules/$K"
cp "$R/lib/modules/$K"/modules.* "$IR/lib/modules/$K/"
(cd "$R/lib/modules/$K" && cp --parents \
	kernel/drivers/gpu/drm/tiny/bochs.ko.gz kernel/drivers/gpu/drm/drm_shmem_helper.ko.gz \
	kernel/drivers/gpu/drm/clients/drm_client_lib.ko.gz kernel/drivers/gpu/drm/drm_kms_helper.ko.gz \
	kernel/drivers/gpu/drm/drm.ko.gz kernel/drivers/i2c/i2c-core.ko.gz \
	kernel/drivers/input/misc/uinput.ko.gz kernel/drivers/input/evdev.ko.gz "$IR/lib/modules/$K/")

for p in drmapp fakepad fbgrab evlog; do
	${CROSS}gcc -static -O2 -Wall -o "$IR/$p" "$T/$p.c"
done
${CROSS}gcc -static -O2 -Wall -o "$IR/usr/bin/retroarch" "$T/fakera.c"

# Rust: r36s-sysmenu is required, aarkos-home optional (Agent A's work in
# progress must not stop the other scenarios)
# shellcheck disable=SC1091
[ -f /root/.cargo/env ] && . /root/.cargo/env
cargo_build() { # from src/: cargo reads src/.cargo/config.toml (cross linker) by directory
	(cd "$SRC" && CARGO_TARGET_DIR="$TARGET" cargo build --quiet --release \
		--target aarch64-unknown-linux-musl -p "$1")
}
cargo_build sysmenu || die "r36s-sysmenu does not build"
install -m 755 "$RUST_OUT/r36s-sysmenu" "$IR/usr/bin/r36s-sysmenu"
HOME_NOTE=""
if [ -n "${AARKOS_HOME_BIN:-}" ]; then
	install -m 755 "$AARKOS_HOME_BIN" "$IR/usr/bin/aarkos-home"
	HOME_NOTE="aarkos-home: $AARKOS_HOME_BIN"
elif ! cargo_build home; then
	HOME_NOTE="aarkos-home does not build: left out"
elif grep -aq "not written yet" "$RUST_OUT/aarkos-home"; then
	HOME_NOTE="aarkos-home is still the skeleton: left out"
else
	install -m 755 "$RUST_OUT/aarkos-home" "$IR/usr/bin/aarkos-home"
	HOME_NOTE="aarkos-home: built from $SRC"
fi
[ -e "$IR/usr/bin/aarkos-home" ] && ln -s /usr/bin/aarkos-home "$IR/usr/libexec/r36s/aarkos-home"
echo "run.sh: $HOME_NOTE"

cp /usr/share/fonts/truetype/dejavu/DejaVuSans.ttf /usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf \
	"$IR/usr/share/aarkos/fonts/" || die "DejaVu fonts missing (fonts-dejavu-core)"
install -m 755 "$T/r36s-settings-stub" "$IR/usr/bin/r36s-settings"

# the system scripts, where build.sh installs them
for f in frontend run-core log; do
	[ -f "$ROOTFS/$f" ] && install -m 755 "$ROOTFS/$f" "$IR/usr/libexec/r36s/$f"
done
cat > "$IR/usr/libexec/r36s/suspend" <<'EOF'
#!/bin/sh
# test stub of rootfs/suspend: logs instead of suspending
logger -t r36s "suspend (stub)"
echo "$(awk '{ printf "%d", $1 * 1000 }' /proc/uptime) suspend $*" >> /tmp/suspend
awk '{ print $1 + 1.5 }' /proc/uptime > /run/r36s-resumed
logger -t r36s "resumed (stub)"
EOF
chmod 755 "$IR/usr/libexec/r36s/suspend"
install -m 644 "$ROOTFS/systems.list" "$ROOTFS/retroarch.cfg" "$ROOTFS/retroarch-aarkos.cfg" "$IR/usr/share/r36s/"
for f in "$ROOTFS"/tools/*.sh; do [ -f "$f" ] && install -m 755 "$f" "$IR/usr/share/r36s/tools/"; done
# a fake core for every core of systems.list (mapped by fakera)
grep -v '^#' "$ROOTFS/systems.list" | cut -d'|' -f5 | sort -u | while read -r c; do
	[ -n "$c" ] && echo "fake core $c" > "$IR/usr/lib/libretro/${c}_libretro.so"
done

# the fake ROM tree (copied to the /roms tmpfs at boot)
mkdir -p "$IR/test/roms"/{gba,nes,snes,bios,thumbnails}
for g in "gba/Alpha Quest.gba" "gba/Beta Racer.gba" "nes/Delta Force.nes" "nes/Gamma Land.nes"; do
	echo "fake rom $g" > "$IR/test/roms/$g"
done
echo "not a game" > "$IR/test/roms/gba/notes.txt"
install -m 644 "$T/lib.sh" "$IR/test/lib.sh"
install -m 755 "$T/home-stub" "$IR/test/home-stub"
(cd "$IR" && find . | cpio -o -H newc 2>/dev/null | gzip -1) > "$W/base.cpio.gz"

# --- one boot per scenario: the base archive + one with its /init
declare -A RESULT NOTE
run_one() {
	local s=$1 short=${1#init-} d="$W/$1"
	mkdir -p "$d/ir"
	install -m 755 "$T/$s" "$d/ir/init"
	(cd "$d/ir" && echo init | cpio -o -H newc 2>/dev/null | gzip -1) > "$d/init.cpio.gz"
	cat "$W/base.cpio.gz" "$d/init.cpio.gz" > "$d/initrd.gz"
	echo "=== $s"
	timeout "$TIMEOUT" qemu-system-aarch64 -M virt -cpu cortex-a53 -m 1024 -smp 2 \
		-kernel "$W/Image" -initrd "$d/initrd.gz" -append "console=ttyAMA0 rdinit=/init quiet panic=-1" \
		-device bochs-display,romfile= -display none -serial "file:$d/serial.log" -no-reboot || true
	tr -d '\r' < "$d/serial.log" > "$OUT/$s.log"
	python3 - "$OUT/$s.log" "$OUT" "$short" "$VERBOSE" <<'PY' > "$d/result"
import base64, io, re, sys
from PIL import Image
log = open(sys.argv[1], errors="replace").read()
out, short, verbose = sys.argv[2], sys.argv[3], sys.argv[4] == "1"
for name, body in re.findall(r"BEGIN (\S+)\n(.*?)END \1\n", log, re.S):
    try:
        Image.open(io.BytesIO(base64.b64decode("".join(body.split())))).save(f"{out}/{short}-{name}.png")
        print("frame:", f"{out}/{short}-{name}.png", file=sys.stderr)
    except Exception as e:
        print(f"frame {name}: {e}", file=sys.stderr)
text = re.sub(r"BEGIN (\S+)\n.*?END \1\n", r"[frame \1]\n", log, flags=re.S)
lines = [l for l in text.splitlines() if not l.startswith("busybox:")]
if verbose:
    print("\n".join(lines)[-6000:], file=sys.stderr)
else:
    for l in lines:
        if re.match(r"(PASS|FAIL|SKIP|INFO) ", l):
            print("  " + l, file=sys.stderr)
p = sum(l.startswith("PASS ") for l in lines)
f = sum(l.startswith("FAIL ") for l in lines)
k = sum(l.startswith("SKIP ") for l in lines)
done = "TEST-DONE" in lines
if not done:
    print("FAIL", f"{p} pass, {f} fail, no TEST-DONE (timeout or crash)")
elif f:
    print("FAIL", f"{p} pass, {f} fail" + (f", {k} skipped" if k else ""))
elif p:
    print("PASS", f"{p} pass" + (f", {k} skipped" if k else ""))
else:
    print("SKIP", next(l[5:] for l in lines if l.startswith("SKIP ")) if k else "no checks")
PY
	read -r RESULT[$s] NOTE[$s] < "$d/result"
	echo "=== $s: ${RESULT[$s]} (${NOTE[$s]}); log: $OUT/$s.log"
}

VERBOSE=0
[ ${#SCENARIOS[@]} -eq 1 ] && VERBOSE=1
for s in "${SCENARIOS[@]}"; do run_one "$s"; done

echo
echo "Summary ($HOME_NOTE)"
rc=0
for s in "${SCENARIOS[@]}"; do
	printf '  %-4s  %-16s %s\n' "${RESULT[$s]}" "$s" "${NOTE[$s]}"
	[ "${RESULT[$s]}" = FAIL ] && rc=1
done
exit $rc
