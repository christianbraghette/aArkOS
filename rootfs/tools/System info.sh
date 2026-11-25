#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Tools: versions, display panel, battery, storage, temperature, boot time.
# Shown on tty1 (RetroArch is closed meanwhile); any button returns.
. /usr/libexec/r36s/tools-lib

val() { [ -r "$1" ] && tr -d '\0\n' < "$1"; }
bat=$(ls -d /sys/class/power_supply/*battery* 2>/dev/null | head -1)
panel=$(find /proc/device-tree -name 'r36s,panel' 2>/dev/null | head -1)
panel_id=$(cat /sys/bus/mipi-dsi/devices/*/panel_id 2>/dev/null | head -1)
temp=$(val /sys/class/thermal/thermal_zone0/temp)
boot=$(awk '$2 == "system" && / ready:/ { t = $1 } END { print t }' /boot/logs/boot.log 2>/dev/null)
. /etc/os-release
build_id=$(sed -n 's/^id=//p' /boot/build.txt 2>/dev/null)
build_date=$(sed -n 's/^date=//p' /boot/build.txt 2>/dev/null)

screen_begin "SYSTEM INFO"
{
	printf '   System     Alpine Linux %s, kernel %s\n' "$VERSION_ID" "$(uname -r)"
	printf '   Build      %s (%s)\n' "${build_id:-unknown}" "${build_date:-?}"
	printf '   Panel      %s (id %s)\n' "$(val "$panel")" "${panel_id:-?}"
	if [ -n "$bat" ]; then
		printf '   Battery    %s %%, %s\n' "$(val $bat/capacity)" "$(val $bat/status)"
	fi
	[ -n "$temp" ] && printf '   CPU        %d C\n' $((temp / 1000))
	[ -n "$boot" ] && printf '   Boot time  %s s (power on -> system ready)\n' "$boot"
	echo
	echo '   Storage    used   free   size'
	for m in /roms:EASYROMS /data:ROOT /boot:BOOT; do
		df -h "${m%%:*}" 2>/dev/null | awk -v n="${m##*:}" 'NR == 2 {
			printf "   %-9s  %5s  %5s  %5s\n", n, $3, $4, $2 }'
	done
} > /dev/tty1
screen_end
