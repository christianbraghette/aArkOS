// SPDX-License-Identifier: GPL-3.0-or-later
/*
 * test: the scanout buffer of CRTC 0 (what the display shows)
 *   fbgrab              dump it as PPM on stdout
 *   fbgrab -c RRGGBB    print how many of its pixels have exactly that colour
 */
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <drm/drm.h>
#include <drm/drm_mode.h>
int main(int argc, char **argv)
{
	uint32_t crtcs[8]; struct drm_mode_card_res res = {0};
	int fd = open("/dev/dri/card0", O_RDWR), x, y, count = argc == 3 && !strcmp(argv[1], "-c");
	uint32_t want = count ? strtoul(argv[2], NULL, 16) : 0; long n = 0;
	ioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &res);
	res.crtc_id_ptr = (uintptr_t)crtcs; res.count_fbs = res.count_connectors = res.count_encoders = 0;
	ioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &res);
	struct drm_mode_crtc c = { .crtc_id = crtcs[0] }; ioctl(fd, DRM_IOCTL_MODE_GETCRTC, &c);
	struct drm_mode_fb_cmd2 fb = { .fb_id = c.fb_id }; if (ioctl(fd, DRM_IOCTL_MODE_GETFB2, &fb)) { perror("getfb2"); return 1; }
	struct drm_mode_map_dumb m = { .handle = fb.handles[0] }; if (ioctl(fd, DRM_IOCTL_MODE_MAP_DUMB, &m)) { perror("map"); return 1; }
	uint8_t *p = mmap(0, fb.pitches[0] * fb.height, PROT_READ, MAP_SHARED, fd, m.offset);
	if (p == MAP_FAILED) { perror("mmap"); return 1; }
	if (!count) printf("P6\n%u %u\n255\n", fb.width, fb.height);
	for (y = 0; y < (int)fb.height; y++) for (x = 0; x < (int)fb.width; x++) {
		uint32_t v = *(uint32_t *)(p + y * fb.pitches[0] + x * 4);
		if (count) { n += (v & 0xffffff) == want; continue; }
		putchar(v >> 16); putchar(v >> 8); putchar(v);
	}
	if (count) printf("%ld\n", n);
	return 0;
}
