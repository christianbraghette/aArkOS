// SPDX-License-Identifier: GPL-3.0-or-later
/*
 * lease-client: a minimal stand-in for RetroArch's KMS context, to test the
 * lease shim without a GPU. It does what gfx/drivers_context/drm_ctx.c
 * (RetroArch 1.22) does with the card: open("/dev/dri/card0", O_RDWR),
 * GETRESOURCES, first connected connector, its encoder's CRTC, drmSetMaster,
 * SETCRTC once, then drmModePageFlip + wait for the flip event in a loop,
 * and on exit restores the original CRTC and calls drmDropMaster.
 *
 *   lease-client [seconds]      (default 10; animates a moving bar)
 *
 * Prints "lease-client: ... flips" once a second.
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>
#include <drm_fourcc.h>
#include <xf86drm.h>
#include <xf86drmMode.h>

static int pending;

static void on_flip(int fd, unsigned seq, unsigned s, unsigned us, void *data)
{
	(void)fd; (void)seq; (void)s; (void)us; (void)data;
	pending = 0;
}

int main(int argc, char **argv)
{
	int secs = argc > 1 ? atoi(argv[1]) : 10, fd, r, flips = 0, fails = 0;
	drmModeRes *res;
	drmModeConnector *conn = NULL;
	drmModeEncoder *enc;
	drmModeCrtc *orig;
	uint32_t fb[2], *px[2], pitch = 0, w, h;
	drmEventContext ev = { .version = 2, .page_flip_handler = on_flip };
	time_t end, tick;

	fd = open("/dev/dri/card0", O_RDWR);
	if (fd < 0) {
		perror("lease-client: open /dev/dri/card0");
		return 1;
	}
	res = drmModeGetResources(fd);
	if (!res) {
		perror("lease-client: GETRESOURCES");
		return 1;
	}
	printf("lease-client: sees %d connectors, %d crtcs, %d encoders\n",
	       res->count_connectors, res->count_crtcs, res->count_encoders);
	for (int i = 0; i < res->count_connectors && !conn; i++) {
		conn = drmModeGetConnector(fd, res->connectors[i]);
		if (conn && (conn->connection != DRM_MODE_CONNECTED || !conn->count_modes)) {
			drmModeFreeConnector(conn);
			conn = NULL;
		}
	}
	if (!conn || !(enc = drmModeGetEncoder(fd, conn->encoder_id))) {
		fprintf(stderr, "lease-client: no connector/encoder (as RetroArch: needs a lit CRTC)\n");
		return 1;
	}
	orig = drmModeGetCrtc(fd, enc->crtc_id);
	r = drmSetMaster(fd);
	printf("lease-client: drmSetMaster = %d (%s), drmIsMaster = %d\n", r, r ? strerror(errno) : "ok",
	       drmIsMaster(fd));
	w = orig->mode.hdisplay;
	h = orig->mode.vdisplay;
	for (int f = 0; f < 2; f++) {
		struct drm_mode_create_dumb cd = { .width = w, .height = h, .bpp = 32 };
		struct drm_mode_map_dumb md = { 0 };
		uint32_t hd[4] = { 0 }, pt[4] = { 0 }, of[4] = { 0 };

		if (drmIoctl(fd, DRM_IOCTL_MODE_CREATE_DUMB, &cd)) {
			perror("lease-client: CREATE_DUMB");
			return 1;
		}
		hd[0] = cd.handle;
		pt[0] = pitch = cd.pitch;
		if (drmModeAddFB2(fd, w, h, DRM_FORMAT_XRGB8888, hd, pt, of, &fb[f], 0)) {
			perror("lease-client: ADDFB2");
			return 1;
		}
		md.handle = cd.handle;
		drmIoctl(fd, DRM_IOCTL_MODE_MAP_DUMB, &md);
		px[f] = mmap(NULL, cd.size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, md.offset);
	}
	if (drmModeSetCrtc(fd, enc->crtc_id, fb[0], 0, 0, &conn->connector_id, 1, &orig->mode)) {
		perror("lease-client: SETCRTC");
		return 1;
	}
	printf("lease-client: SETCRTC ok on CRTC %u, %ux%u\n", enc->crtc_id, w, h);
	fflush(stdout);
	end = time(NULL) + secs;
	tick = time(NULL);
	for (int n = 1; time(NULL) < end; n++) {
		uint32_t *p = px[n & 1];
		uint32_t bx = (n * 6) % w;

		for (uint32_t y = 0; y < h; y++)
			for (uint32_t x = 0; x < w; x++)
				p[y * pitch / 4 + x] = (x >= bx && x < bx + 32) ? 0xffffff :
					((x / 40 + y / 40) & 1) ? 0x204060 : 0x806020;
		if (drmModePageFlip(fd, enc->crtc_id, fb[n & 1], DRM_MODE_PAGE_FLIP_EVENT, NULL)) {
			/* EBUSY here would mean a lessor commit collided with ours */
			fails++;
			fprintf(stderr, "lease-client: PAGE_FLIP: %s\n", strerror(errno));
			usleep(16000);
			continue;
		}
		pending = 1;
		while (pending) {
			struct pollfd pfd = { .fd = fd, .events = POLLIN };

			if (poll(&pfd, 1, 1000) <= 0)
				break;
			drmHandleEvent(fd, &ev);
		}
		flips++;
		if (time(NULL) != tick) {
			tick = time(NULL);
			printf("lease-client: %d flips, %d failed\n", flips, fails);
			fflush(stdout);
		}
	}
	/* RetroArch: drm_restore_crtc() then drmDropMaster() */
	drmModeSetCrtc(fd, orig->crtc_id, orig->buffer_id, orig->x, orig->y, &conn->connector_id, 1, &orig->mode);
	r = drmDropMaster(fd);
	printf("lease-client: drmDropMaster = %d (%s)\n", r, r ? strerror(errno) : "ok");
	printf("LEASE-CLIENT-RESULT flips=%d fails=%d\n", flips, fails);
	return fails ? 1 : 0;
}
