# SPDX-License-Identifier: GPL-3.0-or-later
# aArkOS: Vulkan on the Mali-G31 (PanVK, mesa-vulkan-panfrost). Mesa refuses
# Bifrost (v7) unless this is set ("panvk is not well-tested on v7"); ArchR
# sets it the same way. Only for login shells (vulkaninfo, tests by hand):
# games stay on OpenGL for now (rootfs/run-core, retroarch-aarkos.cfg).
[ -d /sys/module/panfrost ] && export PAN_I_WANT_A_BROKEN_VULKAN_DRIVER=1
