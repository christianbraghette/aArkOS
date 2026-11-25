#!/bin/sh
# SPDX-License-Identifier: GPL-3.0-or-later
# Tools: back to the default RetroArch settings (e.g. after a change that
# broke the controls or the display). Games, saves, save states, playlists
# and screenshots are kept. RetroArch is closed while a tool runs, so it
# cannot write its settings back; the frontend copies the defaults when
# it starts it again.
. /usr/libexec/r36s/tools-lib

screen_begin "RESET RETROARCH SETTINGS"
confirm '   RetroArch settings go back to the defaults of aArkOS\n   (core options and remaps too).\n   Games, saves and save states are kept.' || exit 0
rm -rf /root/.config/retroarch/retroarch.cfg /root/.config/retroarch/retroarch-core-options.cfg \
	/root/.config/retroarch/config
sync
clear_screen
