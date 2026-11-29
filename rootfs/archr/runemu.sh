#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# aArkOS: ArchR's game start contract for archr-launcher, on aArkOS.
# archr-launcher writes "game /usr/bin/runemu.sh ROM -PSYSTEM --core=CORE
# --emulator=EMULATOR --controllers=..." to /run/archr-launcher/next and
# exits; archr-frontend runs that line with sh -c (stdin = RetroArch's
# command FIFO). Here it becomes run-core CORE ROM, as Home's games do.
# Only RetroArch cores (emulator "retroarch") exist on aArkOS.
LOG=/usr/libexec/r36s/log
rom=
core=
emulator=retroarch
for a in "$@"; do
	case "$a" in
	--core=*) core=${a#--core=} ;;
	--emulator=*) emulator=${a#--emulator=} ;;
	-P*|--controllers=*) ;;
	--connect|--port|--nick|--spectate|--mitm-session|--*)
		# netplay and other options: not supported yet
		$LOG archr "runemu: option $a ignored" ;;
	*) [ -z "$rom" ] && rom=$a ;;
	esac
done
if [ "$emulator" != retroarch ] || [ -z "$core" ] || [ ! -f "$rom" ]; then
	$LOG archr "runemu: cannot start \"${rom##*/}\" (emulator $emulator, core \"$core\")"
	exit 1
fi
# runemu.sh's record of the running game, read by archr-launcher at start
mkdir -p /run/archr
printf '%s\n%s\n' "$rom" "$$" > /run/archr/current-game
$LOG frontend "game ${rom##*/} ($core)"
/usr/libexec/r36s/run-core "$core" "$rom"
rc=$?
rm -f /run/archr/current-game
exit $rc
