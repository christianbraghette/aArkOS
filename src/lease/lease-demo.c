// SPDX-License-Identifier: GPL-3.0-or-later
/*
 * lease-demo: DRM lease + overlay plane spike for aArkOS.
 *
 *   lease-demo [-d /dev/dri/cardN] [-p overlay|cursor] [-i ms] [-n] [command [args...]]
 *
 * 1. opens the card as DRM master (nothing else may be master: stop the
 *    frontend/RetroArch first);
 * 2. picks the connected connector, its CRTC, the CRTC's primary plane and
 *    one more plane that can show ARGB8888 (an OVERLAY plane, or with
 *    -p cursor the CURSOR plane);
 * 3. creates a lease with connector + CRTC + primary plane only;
 * 4. runs the command with the lease fd inherited, AARKOS_DRM_LEASE_FD set
 *    and LD_PRELOAD=libaarkos-lease.so (so open("/dev/dri/card0") returns
 *    the lease), unless -n;
 * 5. every -i ms (default 3000) shows/hides a semi-transparent bar on the
 *    plane it kept, and logs how many page flips the lessee did meanwhile
 *    (sampled from the primary plane's fb id), plus one GETFB2 of the
 *    lessee's framebuffer (the "borrow" path of the system menu);
 * 6. on exit (command ended, SIGINT/SIGTERM) hides the bar, revokes the
 *    lease and restores the CRTC it found.
 *
 * Without a command it just holds the lease and blinks the bar (Ctrl+C).
 * Logs go to stderr, prefixed "lease-demo:".
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <libgen.h>
#include <limits.h>
#include <signal.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#include <drm_fourcc.h>
#include <xf86drm.h>
#include <xf86drmMode.h>

static int fd = -1;
static volatile sig_atomic_t stop_sig;
static double t0;

static double now_ms(void)
{
	struct timespec ts;

	clock_gettime(CLOCK_MONOTONIC, &ts);
	return ts.tv_sec * 1e3 + ts.tv_nsec / 1e6;
}

static void logm(const char *fmt, ...)
{
	va_list ap;

	fprintf(stderr, "lease-demo: [%8.1f] ", now_ms() - t0);
	va_start(ap, fmt);
	vfprintf(stderr, fmt, ap);
	va_end(ap);
	fputc('\n', stderr);
}

static void die(const char *fmt, ...)
{
	va_list ap;

	fprintf(stderr, "lease-demo: FATAL: ");
	va_start(ap, fmt);
	vfprintf(stderr, fmt, ap);
	va_end(ap);
	fputc('\n', stderr);
	exit(2);
}

static void on_signal(int s)
{
	stop_sig = s;
}

/* "type" property of a plane: DRM_PLANE_TYPE_{OVERLAY,PRIMARY,CURSOR} */
static int plane_type(uint32_t id)
{
	drmModeObjectProperties *pr = drmModeObjectGetProperties(fd, id, DRM_MODE_OBJECT_PLANE);
	int type = -1;

	for (uint32_t i = 0; pr && i < pr->count_props; i++) {
		drmModePropertyRes *p = drmModeGetProperty(fd, pr->props[i]);

		if (p && !strcmp(p->name, "type"))
			type = (int)pr->prop_values[i];
		drmModeFreeProperty(p);
	}
	drmModeFreeObjectProperties(pr);
	return type;
}

static int has_format(drmModePlane *p, uint32_t f)
{
	for (uint32_t i = 0; i < p->count_formats; i++)
		if (p->formats[i] == f)
			return 1;
	return 0;
}

static const char *type_name(int t)
{
	return t == DRM_PLANE_TYPE_PRIMARY ? "primary" : t == DRM_PLANE_TYPE_CURSOR ? "cursor" :
	       t == DRM_PLANE_TYPE_OVERLAY ? "overlay" : "?";
}

struct dumb {
	uint32_t handle, fb, pitch, w, h;
	uint32_t *px;
	uint64_t size;
};

static void dumb_create(struct dumb *d, uint32_t w, uint32_t h, uint32_t format)
{
	struct drm_mode_create_dumb cd = { .width = w, .height = h, .bpp = 32 };
	struct drm_mode_map_dumb md = { 0 };
	uint32_t handles[4] = { 0 }, pitches[4] = { 0 }, offsets[4] = { 0 };

	if (drmIoctl(fd, DRM_IOCTL_MODE_CREATE_DUMB, &cd))
		die("CREATE_DUMB %ux%u: %s", w, h, strerror(errno));
	d->handle = cd.handle;
	d->pitch = cd.pitch;
	d->size = cd.size;
	d->w = w;
	d->h = h;
	handles[0] = cd.handle;
	pitches[0] = cd.pitch;
	if (drmModeAddFB2(fd, w, h, format, handles, pitches, offsets, &d->fb, 0))
		die("ADDFB2: %s", strerror(errno));
	md.handle = cd.handle;
	if (drmIoctl(fd, DRM_IOCTL_MODE_MAP_DUMB, &md))
		die("MAP_DUMB: %s", strerror(errno));
	d->px = mmap(NULL, cd.size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, md.offset);
	if (d->px == MAP_FAILED)
		die("mmap dumb: %s", strerror(errno));
}

/*
 * The test bar, as a volume pop-up would look. ARGB8888 is PREMULTIPLIED:
 * the Rockchip VOP driver programs SRC_COLOR_M0(ALPHA_SRC_PRE_MUL) for
 * every non-bottom window with alpha (rockchip_drm_vop.c, vop_plane_atomic_update),
 * so colour channels must already be multiplied by alpha.
 */
static uint32_t premul(uint32_t a, uint32_t r, uint32_t g, uint32_t b)
{
	return a << 24 | (r * a / 255) << 16 | (g * a / 255) << 8 | (b * a / 255);
}

static void draw_bar(struct dumb *d)
{
	uint32_t bg = premul(0xa0, 0x10, 0x10, 0x18);    /* dark, ~63% opaque */
	uint32_t edge = premul(0xff, 0xff, 0xff, 0xff);  /* opaque white */
	uint32_t fill = premul(0xd0, 0x40, 0xc0, 0xff);  /* light blue, ~82% */
	uint32_t level = d->w * 60 / 100;

	for (uint32_t y = 0; y < d->h; y++) {
		uint32_t *row = d->px + y * (d->pitch / 4);

		for (uint32_t x = 0; x < d->w; x++) {
			uint32_t c = bg;

			if (y < 2 || y >= d->h - 2 || x < 2 || x >= d->w - 2)
				c = edge;
			else if (y >= 8 && y < d->h - 8 && x >= 8 && x < level)
				c = fill;
			row[x] = c;
		}
	}
}

static void find_card(const char *path)
{
	char p[32];

	if (path) {
		fd = open(path, O_RDWR | O_CLOEXEC);
		if (fd < 0)
			die("open %s: %s", path, strerror(errno));
		return;
	}
	/* the first card with KMS resources (panfrost's card node has none) */
	for (int i = 0; i < 8; i++) {
		drmModeRes *r;

		snprintf(p, sizeof(p), "/dev/dri/card%d", i);
		fd = open(p, O_RDWR | O_CLOEXEC);
		if (fd < 0)
			continue;
		r = drmModeGetResources(fd);
		if (r && r->count_crtcs > 0 && r->count_connectors > 0) {
			drmModeFreeResources(r);
			logm("using %s", p);
			return;
		}
		drmModeFreeResources(r);
		close(fd);
	}
	die("no KMS card in /dev/dri");
}

static const char *preload_path(void)
{
	static char buf[PATH_MAX];
	const char *e = getenv("AARKOS_LEASE_PRELOAD");
	ssize_t n;

	if (e && *e)
		return e;
	/* next to this binary, else the install path */
	n = readlink("/proc/self/exe", buf, sizeof(buf) - 32);
	if (n > 0) {
		buf[n] = 0;
		strcat(dirname(buf), "/libaarkos-lease.so");
		if (access(buf, R_OK) == 0)
			return buf;
	}
	return "/usr/lib/libaarkos-lease.so";
}

int main(int argc, char **argv)
{
	const char *card = NULL, *want = "overlay";
	int interval = 3000, no_preload = 0, opt;
	drmModeRes *res;
	drmModeConnector *conn = NULL;
	drmModeCrtc *saved;
	drmModePlaneRes *pres;
	drmModeModeInfo mode;
	uint32_t crtc_id = 0, primary = 0, extra = 0, objs[3], lessee_id;
	int crtc_idx = -1, lease_fd, created_black = 0;
	struct dumb bar, black;
	pid_t child = -1;
	int child_status = 0;

	t0 = now_ms();
	while ((opt = getopt(argc, argv, "+d:p:i:nh")) != -1) {
		switch (opt) {
		case 'd': card = optarg; break;
		case 'p': want = optarg; break;
		case 'i': interval = atoi(optarg); break;
		case 'n': no_preload = 1; break;
		default:
			fprintf(stderr, "usage: %s [-d /dev/dri/cardN] [-p overlay|cursor] [-i ms] [-n] [command [args...]]\n", argv[0]);
			return opt == 'h' ? 0 : 2;
		}
	}
	if (interval < 100)
		interval = 100;

	find_card(card);
	/* we must see every plane to keep one for ourselves */
	if (drmSetClientCap(fd, DRM_CLIENT_CAP_UNIVERSAL_PLANES, 1))
		die("UNIVERSAL_PLANES: %s", strerror(errno));
	/* the first opener becomes master; this only fails if someone else is */
	if (drmSetMaster(fd) && !drmIsMaster(fd))
		die("not DRM master (%s): stop the frontend / RetroArch / other DRM apps first", strerror(errno));
	logm("DRM master: yes");

	res = drmModeGetResources(fd);
	if (!res)
		die("GETRESOURCES: %s", strerror(errno));
	for (int i = 0; i < res->count_connectors && !conn; i++) {
		conn = drmModeGetConnector(fd, res->connectors[i]);
		if (conn && (conn->connection != DRM_MODE_CONNECTED || !conn->count_modes)) {
			drmModeFreeConnector(conn);
			conn = NULL;
		}
	}
	if (!conn)
		die("no connected connector");
	/* the CRTC currently driving it, else the first one it can use */
	if (conn->encoder_id) {
		drmModeEncoder *e = drmModeGetEncoder(fd, conn->encoder_id);

		if (e) {
			crtc_id = e->crtc_id;
			drmModeFreeEncoder(e);
		}
	}
	for (int i = 0; i < conn->count_encoders && !crtc_id; i++) {
		drmModeEncoder *e = drmModeGetEncoder(fd, conn->encoders[i]);

		for (int c = 0; e && c < res->count_crtcs; c++)
			if (e->possible_crtcs & (1u << c)) {
				crtc_id = res->crtcs[c];
				break;
			}
		drmModeFreeEncoder(e);
	}
	for (int c = 0; c < res->count_crtcs; c++)
		if (res->crtcs[c] == crtc_id)
			crtc_idx = c;
	if (crtc_idx < 0)
		die("no CRTC for connector %u", conn->connector_id);

	saved = drmModeGetCrtc(fd, crtc_id);
	if (saved && saved->mode_valid && saved->buffer_id) {
		mode = saved->mode;
		logm("connector %u, CRTC %u (index %d) active: %ux%u@%u, fb %u", conn->connector_id,
		     crtc_id, crtc_idx, mode.hdisplay, mode.vdisplay, mode.vrefresh, saved->buffer_id);
	} else {
		/*
		 * RetroArch takes the CRTC from connector->encoder->crtc_id, so
		 * the pipe must be lit before it starts: show a black frame.
		 */
		mode = conn->modes[0];
		for (int i = 0; i < conn->count_modes; i++)
			if (conn->modes[i].type & DRM_MODE_TYPE_PREFERRED)
				mode = conn->modes[i];
		dumb_create(&black, mode.hdisplay, mode.vdisplay, DRM_FORMAT_XRGB8888);
		memset(black.px, 0, black.size);
		if (drmModeSetCrtc(fd, crtc_id, black.fb, 0, 0, &conn->connector_id, 1, &mode))
			die("SETCRTC black: %s", strerror(errno));
		created_black = 1;
		logm("connector %u, CRTC %u was off: lit with a black %ux%u frame", conn->connector_id,
		     crtc_id, mode.hdisplay, mode.vdisplay);
	}

	pres = drmModeGetPlaneResources(fd);
	if (!pres)
		die("GETPLANERESOURCES: %s", strerror(errno));
	for (uint32_t i = 0; i < pres->count_planes; i++) {
		drmModePlane *p = drmModeGetPlane(fd, pres->planes[i]);
		int t = plane_type(pres->planes[i]);

		if (!p)
			continue;
		logm("plane %u: %s, crtcs 0x%x, %u formats, ARGB8888 %s, now on crtc %u fb %u", p->plane_id,
		     type_name(t), p->possible_crtcs, p->count_formats,
		     has_format(p, DRM_FORMAT_ARGB8888) ? "yes" : "no", p->crtc_id, p->fb_id);
		if (p->possible_crtcs & (1u << crtc_idx)) {
			if (t == DRM_PLANE_TYPE_PRIMARY && !primary)
				primary = p->plane_id;
			else if (!extra && has_format(p, DRM_FORMAT_ARGB8888) &&
				 ((t == DRM_PLANE_TYPE_OVERLAY && !strcmp(want, "overlay")) ||
				  (t == DRM_PLANE_TYPE_CURSOR && !strcmp(want, "cursor"))))
				extra = p->plane_id;
		}
		drmModeFreePlane(p);
	}
	if (!primary)
		die("no primary plane for CRTC %u", crtc_id);
	if (!extra)
		die("no %s plane with ARGB8888 for CRTC %u", want, crtc_id);
	logm("lease: connector %u + CRTC %u + primary plane %u; kept for us: %s plane %u",
	     conn->connector_id, crtc_id, primary, want, extra);

	/* the pop-up: 3/4 of the width, 40 px high, near the bottom */
	dumb_create(&bar, mode.hdisplay * 3 / 4, 40, DRM_FORMAT_ARGB8888);
	draw_bar(&bar);
	int bx = (mode.hdisplay - bar.w) / 2, by = mode.vdisplay - bar.h - 24;

	objs[0] = conn->connector_id;
	objs[1] = crtc_id;
	objs[2] = primary;
	/* flags 0: no O_CLOEXEC, the child must inherit it */
	lease_fd = drmModeCreateLease(fd, objs, 3, 0, &lessee_id);
	if (lease_fd < 0)
		die("CREATE_LEASE: %s", strerror(-lease_fd));
	logm("lease created: fd %d, lessee id %u", lease_fd, lessee_id);
	{
		drmModeLesseeListPtr l = drmModeListLessees(fd);

		logm("lessees of this master: %u", l ? l->count : 0);
		drmFree(l);
		/* what the lessee sees: only its objects */
		drmModeRes *lr = drmModeGetResources(lease_fd);
		drmModePlaneRes *lp = (drmSetClientCap(lease_fd, DRM_CLIENT_CAP_UNIVERSAL_PLANES, 1), drmModeGetPlaneResources(lease_fd));

		logm("lessee view: %d connectors, %d crtcs, %d encoders, %u planes",
		     lr ? lr->count_connectors : -1, lr ? lr->count_crtcs : -1,
		     lr ? lr->count_encoders : -1, lp ? lp->count_planes : 0);
		drmModeFreeResources(lr);
		drmModeFreePlaneResources(lp);
		/* the client cap is per file and we share this file with the
		 * child: put it back to what a fresh open would have */
		drmSetClientCap(lease_fd, DRM_CLIENT_CAP_UNIVERSAL_PLANES, 0);
	}

	signal(SIGINT, on_signal);
	signal(SIGTERM, on_signal);
	signal(SIGHUP, on_signal);

	if (optind < argc) {
		char v[16];
		const char *pre = preload_path();

		child = fork();
		if (child < 0)
			die("fork: %s", strerror(errno));
		if (child == 0) {
			signal(SIGINT, SIG_DFL);
			signal(SIGTERM, SIG_DFL);
			signal(SIGHUP, SIG_DFL);
			snprintf(v, sizeof(v), "%d", lease_fd);
			setenv("AARKOS_DRM_LEASE_FD", v, 1);
			/* the shim logs its redirect: the tests look for that line */
			setenv("AARKOS_LEASE_DEBUG", "1", 1);
			if (!no_preload)
				setenv("LD_PRELOAD", pre, 1);
			/* fd (the master) is O_CLOEXEC: the child gets only the lease */
			execvp(argv[optind], argv + optind);
			fprintf(stderr, "lease-demo: exec %s: %s\n", argv[optind], strerror(errno));
			_exit(127);
		}
		logm("started pid %d: %s (LD_PRELOAD=%s, AARKOS_DRM_LEASE_FD=%d)", child,
		     argv[optind], no_preload ? "(none)" : pre, lease_fd);
	} else {
		logm("no command: holding the lease, Ctrl+C to stop");
	}

	/*
	 * Main loop: sample the primary plane's fb every 20 ms (each change is
	 * a lessee page flip), toggle the bar every interval.
	 */
	int shown = 0, flips = 0, getfb_done = 0, setplane_fail = 0, toggles = 0;
	uint32_t last_fb = 0;
	double next = now_ms() + interval;

	while (!stop_sig) {
		drmModePlane *pp;

		if (child > 0) {
			pid_t r = waitpid(child, &child_status, WNOHANG);

			if (r == child) {
				logm("pid %d ended (%s %d)", child, WIFEXITED(child_status) ? "exit" : "signal",
				     WIFEXITED(child_status) ? WEXITSTATUS(child_status) : WTERMSIG(child_status));
				child = -1;
				break;
			}
		}
		pp = drmModeGetPlane(fd, primary);
		if (pp) {
			if (pp->fb_id != last_fb) {
				if (last_fb)
					flips++;
				last_fb = pp->fb_id;
			}
			drmModeFreePlane(pp);
		}
		if (now_ms() >= next) {
			double a = now_ms();
			int r;

			shown = !shown;
			if (shown)
				r = drmModeSetPlane(fd, extra, crtc_id, bar.fb, 0, bx, by, bar.w, bar.h,
						    0, 0, bar.w << 16, bar.h << 16);
			else
				r = drmModeSetPlane(fd, extra, crtc_id, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0);
			if (r)
				setplane_fail++;
			toggles++;
			logm("bar %s: SETPLANE %s in %.2f ms; lessee flips in the last %.1f s: %d (primary fb %u)",
			     shown ? "ON " : "OFF", r ? strerror(errno) : "ok", now_ms() - a,
			     interval / 1000.0, flips, last_fb);
			flips = 0;
			/* the pause-and-borrow menu path: can we read the lessee's fb? */
			if (!getfb_done && last_fb) {
				drmModeFB2 *f = drmModeGetFB2(fd, last_fb);

				getfb_done = 1;
				if (f) {
					logm("GETFB2 of the lessee fb %u: %ux%u %.4s handle %u (%s) modifier 0x%llx",
					     last_fb, f->width, f->height, (char *)&f->pixel_format, f->handles[0],
					     f->handles[0] ? "borrowable" : "NO handle",
					     (unsigned long long)f->modifier);
					if (f->handles[0])
						drmCloseBufferHandle(fd, f->handles[0]);
					drmModeFreeFB2(f);
				} else {
					logm("GETFB2 of the lessee fb %u failed: %s", last_fb, strerror(errno));
				}
			}
			next += interval;
		}
		usleep(20000);
	}

	if (stop_sig)
		logm("signal %d", (int)stop_sig);
	if (child > 0) {
		/* give the lessee time to restore its CRTC and quit cleanly */
		kill(child, SIGTERM);
		for (int i = 0; i < 50 && waitpid(child, &child_status, WNOHANG) == 0; i++)
			usleep(100000);
		if (waitpid(child, &child_status, WNOHANG) == 0) {
			kill(child, SIGKILL);
			waitpid(child, &child_status, 0);
		}
		logm("pid %d stopped", child);
	}
	if (drmModeSetPlane(fd, extra, crtc_id, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0))
		logm("hide bar: %s", strerror(errno));
	if (drmModeRevokeLease(fd, lessee_id))
		logm("revoke lease %u: %s (normal when the lessee already closed it)", lessee_id, strerror(errno));
	else
		logm("lease %u revoked", lessee_id);
	close(lease_fd);
	if (saved && saved->buffer_id && !created_black) {
		/* the frame we found (fbcon / frontend) back on screen */
		if (drmModeSetCrtc(fd, crtc_id, saved->buffer_id, saved->x, saved->y,
				   &conn->connector_id, 1, &saved->mode))
			logm("restore CRTC: %s", strerror(errno));
		else
			logm("CRTC restored (fb %u)", saved->buffer_id);
	}
	logm("summary: %d toggles, %d SETPLANE failures", toggles, setplane_fail);
	printf("LEASE-DEMO-RESULT toggles=%d setplane_fail=%d\n", toggles, setplane_fail);
	fflush(stdout);
	if (WIFEXITED(child_status))
		return WEXITSTATUS(child_status);
	return 0;
}
