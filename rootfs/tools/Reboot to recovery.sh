#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Tools: restart into the firmware's recovery menu (boot menu, display
# panel, wipe data, ...) without holding VOLUME DOWN. The firmware reads
# the flag file once and deletes it.
. /usr/libexec/r36s/tools-lib
: > /boot/recovery
sync
system_off reboot
