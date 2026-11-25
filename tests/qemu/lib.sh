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
	for m in bochs uinput evdev; do modprobe $m; done
	syslogd -O /tmp/syslog
	wait_for '[ -e /dev/dri/card0 ]' 10 || echo "INFO no /dev/dri/card0"
	/fakepad /tmp/pad > /dev/console 2>&1 &
	wait_for '[ -p /tmp/pad ] && [ "$(ls /dev/input/event* 2>/dev/null | wc -l)" -ge 2 ]' 10 ||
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
UP=544 DOWN=545 LEFT=546 RIGHT=547 VOLDOWN=114 VOLUP=115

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
