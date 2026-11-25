// SPDX-License-Identifier: GPL-3.0-or-later
/*
 * test: DRM master on tty1 animating a bar (a program that is not a game).
 * Run under a name containing "aarkos-home" (a scenario copies it to
 * /usr/bin/aarkos-home) it is also a Home stand-in for contracts C8/C9 in
 * docs/plan-phase2.md: it appends "<ms> usr1" / "<ms> usr2" to
 * /tmp/home-signals (ms: CLOCK_BOOTTIME); SIGUSR1 (fonts changed) is only
 * logged, SIGUSR2 (RetroArch requested) logs and exits 0, as Home does.
 */
#include <fcntl.h>
#include <signal.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>
#include <drm/drm.h>
#include <drm/drm_mode.h>
#include <drm/drm_fourcc.h>

static volatile sig_atomic_t got_usr1, got_usr2;

static void on_signal(int s)
{
	if (s == SIGUSR1) got_usr1++;
	else got_usr2 = 1;
}

static void note(const char *what)
{
	struct timespec t;
	FILE *f = fopen("/tmp/home-signals", "a");
	clock_gettime(CLOCK_BOOTTIME, &t);
	if (f) {
		fprintf(f, "%lld %s\n", (long long)t.tv_sec * 1000 + t.tv_nsec / 1000000, what);
		fclose(f);
	}
}

/* Home stand-in: log the signals that arrived (called once per frame) */
static void signals(void)
{
	for (; got_usr1 > 0; got_usr1--) note("usr1");
	if (got_usr2) {
		note("usr2");
		exit(0);
	}
}

int main(int argc, char **argv)
{
	uint32_t conns[8], crtcs[8], fbid[2]; uint32_t *px[2];
	int home = argc > 0 && strstr(argv[0], "aarkos-home");
	if (home) {
		struct sigaction sa = { .sa_handler = on_signal };
		sigaction(SIGUSR1, &sa, NULL);
		sigaction(SIGUSR2, &sa, NULL);
	}
	struct drm_mode_card_res res = {0}; struct drm_mode_get_connector c = {0};
	struct drm_mode_modeinfo modes[32]; int fd, i, f, w, h, pitch;
	setsid(); open("/dev/tty1", O_RDWR);
	fd = open("/dev/dri/card0", O_RDWR);
	ioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &res);
	res.connector_id_ptr = (uintptr_t)conns; res.crtc_id_ptr = (uintptr_t)crtcs;
	res.count_fbs = res.count_encoders = 0;
	ioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &res);
	c.connector_id = conns[0];
	ioctl(fd, DRM_IOCTL_MODE_GETCONNECTOR, &c);
	c.modes_ptr = (uintptr_t)modes; if (c.count_modes > 32) c.count_modes = 32;
	c.count_props = c.count_encoders = 0;
	ioctl(fd, DRM_IOCTL_MODE_GETCONNECTOR, &c);
	for (i = 0; i < (int)c.count_modes; i++) if (modes[i].hdisplay == 640 && modes[i].vdisplay == 480) break;
	if (i == (int)c.count_modes) i = 0;
	w = modes[i].hdisplay; h = modes[i].vdisplay;
	printf("drmapp: mode %dx%d\n", w, h);
	for (f = 0; f < 2; f++) {
		struct drm_mode_create_dumb cd = { .width = w, .height = h, .bpp = 32 };
		struct drm_mode_fb_cmd2 fb = { .width = w, .height = h, .pixel_format = DRM_FORMAT_XRGB8888 };
		struct drm_mode_map_dumb md = {0};
		ioctl(fd, DRM_IOCTL_MODE_CREATE_DUMB, &cd);
		fb.handles[0] = cd.handle; fb.pitches[0] = cd.pitch; pitch = cd.pitch;
		if (ioctl(fd, DRM_IOCTL_MODE_ADDFB2, &fb)) perror("addfb2");
		fbid[f] = fb.fb_id; md.handle = cd.handle;
		ioctl(fd, DRM_IOCTL_MODE_MAP_DUMB, &md);
		px[f] = mmap(0, cd.size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, md.offset);
	}
	for (f = 0;; f++) {
		uint32_t *p = px[f & 1]; int x, y, bx = (f * 8) % w;
		struct drm_mode_crtc cr = { .crtc_id = crtcs[0], .fb_id = fbid[f & 1], .set_connectors_ptr = (uintptr_t)conns, .count_connectors = 1, .mode = modes[i], .mode_valid = 1 };
		for (y = 0; y < h; y++) for (x = 0; x < w; x++)
			p[y * pitch / 4 + x] = (x >= bx && x < bx + 40) ? 0xffffff : ((x / 40 + y / 40) & 1) ? 0x406080 : 0xc08040;
		if (ioctl(fd, DRM_IOCTL_MODE_SETCRTC, &cr)) perror("setcrtc");
		if (f % 30 == 0) { printf("drmapp: frame %d\n", f); fflush(stdout); }
		usleep(33000);
		if (home) signals();
	}
}
