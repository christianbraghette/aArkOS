#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# aArkOS: does the RK817's RTC count a 31st of November? A test aid, run once
# as root on the device (copy it to the BOOT partition: sh /boot/rtc-november-test.sh).
#
# Mainline's rtc-rk808 treats every Rockchip PMIC as if its calendar had a
# 31st of November (one day per year since 2016 added on reading, taken
# away on writing); the Rockchip kernel does that for the RK808 and RK818
# only, and reads the RK817 as it is. Which one is right for our chip:
#
#   Through the driver we write 2026-12-10 23:59:50 UTC. Mainline's
#   conversion (11 days in December 2026) puts 30 November 23:59:50 in the
#   chip's registers. 15 s later the chip has gone either to
#     31 November 00:00:05 -> the driver reads 2026-12-11 00:00:05
#                             (the expected time: mainline is right), or to
#      1 December 00:00:05 -> the driver reads 2026-12-12 00:00:05
#                             (one day ahead: the chip counts as the rest of
#                             the world, the Rockchip kernel is right).
#
# The system clock is put back afterwards (the time it would be now) and
# written to the RTC again. The result goes to the screen and to
# BOOT:/logs/boot.log.

set -u
RTC=/sys/class/rtc/rtc0
LOG=/usr/libexec/r36s/log

[ "$(id -u)" = 0 ] || { echo "run as root"; exit 1; }
[ "$(cat $RTC/name 2>/dev/null | cut -d' ' -f1)" = rk808-rtc ] ||
	{ echo "rtc0 is not the RK817 (rk808-rtc): $(cat $RTC/name 2>/dev/null)"; exit 1; }

up() { cut -d' ' -f1 /proc/uptime; }

start=$(date -u +%s) u0=$(up)
echo "now: $(date -u '+%F %T') UTC, rtc0: $(cat $RTC/date) $(cat $RTC/time)"

date -u -s "2026-12-10 23:59:50" >/dev/null || { echo "date -s failed"; exit 1; }
hwclock -u -w || { echo "hwclock -w failed"; exit 1; }
echo "written: $(cat $RTC/date) $(cat $RTC/time) (chip: 30 Nov 23:59:50 if mainline's conversion is on)"
echo "waiting 15 s..."
sleep 15
got="$(cat $RTC/date) $(cat $RTC/time)"

case "$got" in
2026-12-11\ 00:00:0*)
	verdict="the chip has a 31st of November: mainline's conversion is right" ;;
2026-12-12\ 00:00:0*)
	verdict="the chip goes from 30 November to 1 December: the conversion is wrong for the RK817, the Rockchip kernel is right" ;;
*)
	verdict="unexpected reading" ;;
esac
echo "read back: $got"
echo "=> $verdict"

# The clock back: the time it would be without the test
now=$(awk -v s="$start" -v a="$u0" -v b="$(up)" 'BEGIN { printf "%d", s + b - a + 0.5 }')
date -u -s "@$now" >/dev/null
hwclock -u -w
echo "clock restored: $(date -u '+%F %T') UTC, rtc0: $(cat $RTC/date) $(cat $RTC/time)"

[ -x $LOG ] && $LOG rtc-test "31 November: read $got after writing 2026-12-10 23:59:50 + 15 s: $verdict"
