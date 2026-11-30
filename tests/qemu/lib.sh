# SPDX-License-Identifier: GPL-3.0-or-later
# Shared helpers of the QEMU scenarios (busybox sh, in the guest as
# /test/lib.sh; see run.sh). A scenario (the guest's /init) does:
#   . /test/lib.sh
#   setup                 mounts, modules, syslog, /boot and /roms (tmpfs,
#                         so the log helpers see mount points), the fake
#                         ROM tree, the fake gamepad
#   ...                   keys / check / grab ...
#   finish                print TEST-DONE and power off
# Output conventions (read by run.sh):
#   PASS <check> / FAIL <check>   one per check
#   SKIP <reason>                 a part (or all) of the scenario cannot run
#   INFO <text>                   anything worth reading in the summary
#   BEGIN <name> ... END <name>   a frame (base64 PPM), saved as PNG

PATH=/usr/sbin:/usr/bin:/sbin:/bin
export HOME=/root PATH
RACMD=/run/r36s/retroarch.cmd
SYSCMD=/run/r36s/sysmenu.cmd
SETTINGS=/var/lib/r36s/settings
PAD_NAMES="R36S Gamepad|adc-keys|rk805 pwrkey"
# bochs or vkms (QEMU_DISPLAY of run.sh)
# (shell builtins only: busybox has not installed its applets yet when this is sourced)
QEMU_DISPLAY=bochs
[ -f /test/display ] && read -r QEMU_DISPLAY < /test/display
DRI=/sys/kernel/debug/dri/0

# the event node of the input device called $1 (from /proc/bus/input/devices)
input_node() {
	awk -v n="N: Name=\"$1\"" '$0 == n { f = 1 } f && /^H: / { if (match($0, /event[0-9]+/)) print substr($0, RSTART, RLENGTH); exit }' \
		/proc/bus/input/devices
}
# the three fakepad devices exist and have their /dev/input nodes
pad_ready() {
	_old=$IFS; IFS='|'
	for _pn in $PAD_NAMES; do
		_pe=$(input_node "$_pn")
		[ -n "$_pe" ] && [ -e "/dev/input/$_pe" ] || { IFS=$_old; return 1; }
	done
	IFS=$_old
}

setup() {
	/bin/busybox --install -s 2>/dev/null
	mount -t proc proc /proc
	mount -t sysfs sys /sys
	mount -t devtmpfs dev /dev
	mkdir -p /run/r36s /tmp /var/log /root /boot /roms
	mount -t tmpfs boot /boot
	mount -t tmpfs roms /roms
	mkdir -p /boot/logs
	cp -a /test/roms/. /roms/
	if [ "$QEMU_DISPLAY" = vkms ]; then
		# primary + overlay + cursor planes per CRTC, like the R36S VOP
		modprobe vkms enable_overlay=1 enable_cursor=1
		mount -t debugfs debugfs /sys/kernel/debug
	else
		modprobe bochs
	fi
	for m in uinput evdev; do modprobe $m; done
	syslogd -O /tmp/syslog
	wait_for '[ -e /dev/dri/card0 ]' 10 || echo "INFO no /dev/dri/card0"
	if [ "$QEMU_DISPLAY" = vkms ]; then
		grep -q '^vkms' $DRI/name 2>/dev/null ||
			echo "FAIL setup: /dev/dri/card0 is not vkms ($(cat $DRI/name 2>/dev/null || echo "no $DRI/name"))"
		echo "INFO planes: $(/fbgrab -p | awk '{ print $2 }' | sort | uniq -c | tr -s ' \n' ' ')"
	fi
	/fakepad /tmp/pad > /dev/console 2>&1 &
	wait_for '[ -p /tmp/pad ] && pad_ready' 10 ||
		echo "INFO fakepad not ready"
	sleep 1 # let the console settle (bochs takes over the display)
}

# wait_for <shell condition> <seconds>: 0 when it became true in time
wait_for() {
	_n=$(($2 * 10))
	while [ $_n -gt 0 ]; do
		eval "$1" && return 0
		sleep 0.1
		_n=$((_n - 1))
	done
	eval "$1"
}

# keys <line>...: buttons for fakepad ("<code>" tap, "d <code>", "u <code>"),
# returns once they have all been sent
keys() {
	rm -f /tmp/pad.sync
	for _k in "$@"; do echo "$_k" > /tmp/pad; done
	echo "sync /tmp/pad.sync" > /tmp/pad
	wait_for '[ -e /tmp/pad.sync ]' 60 || echo "INFO fakepad stuck"
}

# button codes (src/ui/src/input.rs)
B=304 A=305 X=307 Y=308 L1=310 R1=311 SELECT=314 START=315 FN=316
UP=544 DOWN=545 LEFT=546 RIGHT=547 VOLDOWN=114 VOLUP=115 POWER=116

# repeat <n> <code>: the code n times (for keys)
repeat() {
	_i=0
	while [ $_i -lt $1 ]; do printf '%s ' "$2"; _i=$((_i + 1)); done
}

check() { if eval "$2"; then echo "PASS $1"; else echo "FAIL $1"; fi; }
grab() { echo "BEGIN $1"; /fbgrab | base64; echo "END $1"; }
finish() {
	echo TEST-DONE
	sync
	poweroff -f
}
skip() {
	echo "SKIP $*"
	finish
}

# milliseconds since boot (the clock of fakera's logs)
ms() { awk '{ printf "%d\n", $1 * 1000 }' /proc/uptime; }
# process state letter (T = stopped) and tty_nr (1025 = tty1)
pstate() { awk '{ sub(/.*\) /, ""); print $1 }' /proc/$1/stat 2>/dev/null; }
# alive <pid>: running or stopped (not gone, not a zombie waiting for wait)
alive() { _s=$(pstate $1); [ -n "$_s" ] && [ "$_s" != Z ]; }
ptty() { awk '{ sub(/.*\) /, ""); print $5 }' /proc/$1/stat 2>/dev/null; }

start_sysmenu() {
	/usr/bin/r36s-sysmenu > /tmp/sysmenu.log 2>&1 &
	SYSMENU=$!
	wait_for 'grep -q listening /tmp/syslog' 20 || echo "INFO r36s-sysmenu did not log 'listening'"
}

# the last "menu open" line of boot.log
menu_line() { grep "menu open" /boot/logs/boot.log | tail -n 1; }

# fakera's command log: lines after line $1 of /tmp/ra-cmds ("<ms> <poll> <cmd>")
cmds_since() { tail -n +$(($1 + 1)) /tmp/ra-cmds 2>/dev/null; }
nlines() { if [ -f "$1" ]; then wc -l < "$1"; else echo 0; fi; }

# a pid by process name, with a given executable path (when $2 is set)
pid_of() {
	for _p in $(pidof "$1"); do
		[ -z "$2" ] || [ "$(readlink /proc/$_p/exe)" = "$2" ] && { echo $_p; return 0; }
	done
	return 1
}

dump() {
	for _f in "$@"; do
		echo "--- $_f"
		cat "$_f" 2>/dev/null
	done
}

# recover <pid>: if the system menu is still open (pid stopped), close it
# with B, so a missing menu feature does not block the next steps
recover() {
	if [ "$(pstate $1)" = T ]; then
		echo "INFO the menu was still open: closed with B"
		keys $B
		sleep 1
	fi
}

# drm_users <when>: the processes that have a DRM device open (INFO lines),
# to find who holds the display (DRM master) when a program cannot get it
drm_users() {
	for p in /proc/[0-9]*; do
		ls -l "$p/fd" 2>/dev/null | grep -q /dev/dri &&
			echo "INFO drm user ($1): ${p#/proc/} $(cat "$p/comm" 2>/dev/null) state $(awk '{print $3}' "$p/stat" 2>/dev/null)"
	done
	return 0
}

# --- Phase 2 helpers: the system menu (C5, C7-C9 in docs/contracts.md)

# the power key: a short press (tap) and a long one (held 1.5 s: the power
# menu opens after 1 s)
power_short() { keys $POWER; }
power_long() { keys "h $POWER 1500"; }

# number of menu openings so far (each one logs a "menu timing" line)
timings() { _c=$(grep -c "menu timing (ms):" /boot/logs/boot.log 2>/dev/null); echo "${_c:-0}"; }
# opened_since <count>: a menu opened after timings() returned <count>
opened_since() { [ "$(timings)" -gt "$1" ]; }
# check_timing <label>: the last opening was on screen in < 300 ms (the
# "shown" stage, from the FN release to the first frame; QEMU guard, the
# device target is 150 ms)
check_timing() {
	_l=$(grep "menu timing (ms):" /boot/logs/boot.log 2>/dev/null | tail -n 1)
	_s=$(echo "$_l" | sed -n 's/.*shown \([0-9]*\).*/\1/p')
	echo "INFO $1: ${_l#*menu timing }"
	check "$1: shown in < 300 ms (${_s:-no timing line})" '[ -n "$_s" ] && [ "$_s" -lt 300 ]'
}

# setting <key>: its value in the settings file (empty: not written yet)
setting() { sed -n "s/^$1=//p" $SETTINGS 2>/dev/null | tail -n 1; }
# check_setting <label> <key> <value>
check_setting() {
	_v=$(setting "$2") _w=$3
	check "$1: $2=$3 (file: ${_v:-none})" '[ "$_v" = "$_w" ]'
}

# paused <pid>: stopped by the system menu (a menu is open)
paused() { [ "$(pstate $1)" = T ]; }
# expect_menu <label> <pid>: PASS when a menu paused <pid>; otherwise FAIL
# and return 1, so the caller can skip keys that would reach the app
expect_menu() {
	if paused $2; then echo "PASS $1"; else echo "FAIL $1 (no menu: the steps that need it are skipped)"; return 1; fi
}
# close_menus <pid>: B until <pid> runs again (at most 5 presses); 0 when it does
close_menus() {
	_ci=0
	while paused $1 && [ $_ci -lt 5 ]; do
		keys $B
		sleep 0.8
		_ci=$((_ci + 1))
	done
	! paused $1
}

# sysmenu_cmd <line>: one line to the daemon's FIFO (C7); fails (never
# blocks) when the FIFO is missing or nobody reads it
sysmenu_cmd() {
	[ -p $SYSCMD ] || { echo "INFO no FIFO $SYSCMD"; return 1; }
	timeout 3 sh -c "echo '$1' > $SYSCMD" || { echo "INFO nobody reads $SYSCMD"; return 1; }
}

# start_home: the real aarkos-home on tty1 as the frontend starts it
# (session leader, tty1 its controlling terminal); sets HOME_PID
start_home() {
	export AARKOS_ROMS=/roms AARKOS_SYSTEMS=/usr/share/r36s/systems.list AARKOS_TOOLS=/usr/share/r36s/tools
	export AARKOS_HOME_DIR=/root/.config/aarkos AARKOS_RUN=/run/r36s
	setsid -c /usr/bin/aarkos-home < /dev/tty1 > /tmp/home.log 2>&1 &
	HOME_PID=$!
	sleep 3
}

# --- Phase 3 helpers: lease mode (C10-C12 in docs/contracts.md, QEMU_DISPLAY=vkms)
SOCK=/run/r36s/display.sock
# night: the NIGHT colour (RRGGBB) of rootfs/theme/aarkos.theme
night() { sed -n "s/^NIGHT *= *0x//p" /test/aarkos.theme; }

# the daemon's display line: "display: lease mode (...)" or "display: borrow mode (...)"
display_line() { grep -h "display: \(lease\|borrow\) mode" /boot/logs/boot.log 2>/dev/null | tail -n 1; }
# require_lease_mode: after start_sysmenu. PASS when the daemon logged lease
# mode; otherwise one FAIL line and finish at once (fail fast: every other
# check of a lease scenario depends on it)
require_lease_mode() {
	wait_for '[ -n "$(display_line)" ]' 10
	_l=$(display_line)
	case "$_l" in
	*"display: lease mode"*) echo "PASS daemon: ${_l#*display: }" ;;
	*)
		echo "FAIL daemon in lease mode on vkms (${_l:-no \"display: lease|borrow mode\" line in boot.log}): the other checks are skipped"
		dump /tmp/sysmenu.log /boot/logs/boot.log
		finish ;;
	esac
}
# daemon_master: r36s-sysmenu holds DRM master (debugfs clients: master y)
daemon_master() { awk '$1 == "r36s-sysmenu" && $4 == "y" { f = 1 } END { exit !f }' $DRI/clients 2>/dev/null; }

# plane_fb <primary|overlay|cursor>: the fb on the first visible plane of
# that type (empty: all of them are off)
plane_fb() { /fbgrab -p | awk -v t=$1 '$2 == t && $4 != 0 { print $4; exit }'; }
# fb_owner <fb id>: the process name that made it (debugfs "allocated by")
fb_owner() {
	awk -v id="framebuffer[$1]:" '$1 == id { f = 1; next } f && /allocated by/ { sub(/.*= */, ""); print; exit } f && /^framebuffer/ { exit }' \
		$DRI/framebuffer 2>/dev/null
}
# plane_owner <type>: who made the fb shown on that plane ("": plane off)
plane_owner() { _pf=$(plane_fb $1); [ -n "$_pf" ] && fb_owner $_pf; }
# on_plane <type> <process name>
on_plane() { [ "$(plane_owner $1)" = "$2" ]; }
# planes <label>: INFO lines, one per visible plane (type, id, fb, geometry, owner)
planes() {
	/fbgrab -p | while read -r _id _t _x _fb _geo; do
		[ "$_fb" = 0 ] || echo "INFO planes ($1): $_t plane $_id fb $_fb $_geo by $(fb_owner $_fb)"
	done
}
# night_share: % of the screen (all planes blended) that is NIGHT
night_share() {
	_n=$(/fbgrab -c $(night))
	_t=$(/fbgrab | sed -n 2p | awk '{ print $1 * $2 }')
	[ "${_t:-0}" -gt 0 ] && echo $((_n * 100 / _t)) || echo 0
}

# frames <file> / fails <file>: drmapp's DRMAPP_FRAMES counters (0 when missing)
frames() { _v=$(awk '{ print $1 + 0 }' "$1" 2>/dev/null); echo "${_v:-0}"; }
fails() { _v=$(awk '{ print $2 + 0 }' "$1" 2>/dev/null); echo "${_v:-0}"; }
# lease_app <name>: drmapp as /usr/bin/<name> (its own process name, so
# debugfs tells the clients apart) on a lease from /leaseget, on tty1;
# frames in /tmp/<name>.frames; sets APP. 0 once it has drawn 5 frames.
lease_app() {
	cp /drmapp /usr/bin/$1
	DRMAPP_FRAMES=/tmp/$1.frames /leaseget /usr/bin/$1 > /tmp/$1.log 2>&1 &
	APP=$!
	wait_for "[ \$(frames /tmp/$1.frames) -ge 5 ]" 10
}
# grants / revokes: the daemon's lease log lines so far (boot.log lines
# with "lease" and "grant" / "revok")
grants() { _c=$(grep -i lease /boot/logs/boot.log 2>/dev/null | grep -ci grant); echo "${_c:-0}"; }
revokes() { _c=$(grep -i lease /boot/logs/boot.log 2>/dev/null | grep -ci revok); echo "${_c:-0}"; }
# fb_format <fb id>: its fourcc as debugfs prints it (AR24 = ARGB8888)
fb_format() {
	awk -v id="framebuffer[$1]:" '$1 == id { f = 1; next } f && /format=/ { sub(/.*format=/, ""); print $1; exit } f && /^framebuffer/ { exit }' \
		$DRI/framebuffer 2>/dev/null
}
