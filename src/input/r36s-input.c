// SPDX-License-Identifier: GPL-3.0-or-later
/*
 * r36s-input: tiny helper for the R36S firmware init (static binary).
 *
 *   r36s-input pressed <code>   exit 0 if key <code> is held down right now
 *   r36s-input wait <ms>        print the code of the next key press, or
 *                               "timeout" after <ms> milliseconds (0 = forever)
 *   r36s-input onsource         print the RK817 ON_SOURCE register (0xf5),
 *                               e.g. 0x40 = powered on by plugging the charger
 *   r36s-input clock            seconds since power on (ARM generic timer)
 *   r36s-input powerkey [ms]    watch the power key: prints "short" on a
 *                               short press, "long" once held <ms> (2000)
 *   r36s-input battery <charging|full|error> <pct> <frame> [background.ppm]
 *                               draw the battery level on /dev/fb0 inside the
 *                               outline of charge.ppm: 10 segments + percent;
 *                               frame = animation step: charging, the empty
 *                               segments fill up one per frame; error, a
 *                               red "!" blinks over the battery
 *
 * Key codes are the Linux input codes, e.g. 114 KEY_VOLUMEDOWN,
 * 115 KEY_VOLUMEUP, 116 KEY_POWER, 304 BTN_SOUTH (B), 305 BTN_EAST (A),
 * 315 BTN_START, 544/545 BTN_DPAD_UP/DOWN, 103/108/28 KEY_UP/DOWN/ENTER.
 */
#include <dirent.h>
#include <fcntl.h>
#include <linux/fb.h>
#include <linux/i2c-dev.h>
#include <linux/i2c.h>
#include <linux/input.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <time.h>
#include <unistd.h>

#define MAX_DEVS 16
#define BITS_PER_LONG (8 * sizeof(long))

static int open_inputs(struct pollfd *pfd)
{
	DIR *d = opendir("/dev/input");
	struct dirent *e;
	int n = 0;

	if (!d)
		return 0;
	while ((e = readdir(d)) && n < MAX_DEVS) {
		char path[300];
		int fd;

		if (strncmp(e->d_name, "event", 5))
			continue;
		snprintf(path, sizeof(path), "/dev/input/%s", e->d_name);
		fd = open(path, O_RDONLY | O_NONBLOCK);
		if (fd < 0)
			continue;
		pfd[n].fd = fd;
		pfd[n].events = POLLIN;
		n++;
	}
	closedir(d);
	return n;
}

static int cmd_pressed(int code)
{
	struct pollfd pfd[MAX_DEVS];
	int n = open_inputs(pfd);

	for (int i = 0; i < n; i++) {
		unsigned long keys[KEY_CNT / BITS_PER_LONG + 1] = { 0 };

		if (ioctl(pfd[i].fd, EVIOCGKEY(sizeof(keys)), keys) < 0)
			continue;
		if (keys[code / BITS_PER_LONG] & (1UL << (code % BITS_PER_LONG)))
			return 0;
	}
	return 1;
}

static int cmd_wait(int timeout_ms)
{
	struct pollfd pfd[MAX_DEVS];
	int n = open_inputs(pfd);

	if (!n) {
		/* no input device yet: never return instantly (menus would spin) */
		usleep((timeout_ms > 0 ? timeout_ms : 1000) * 1000);
		puts("timeout");
		return 0;
	}
	for (;;) {
		int r = poll(pfd, n, timeout_ms > 0 ? timeout_ms : -1);

		if (r <= 0) {
			puts("timeout");
			return 0;
		}
		for (int i = 0; i < n; i++) {
			struct input_event ev;

			if (!(pfd[i].revents & POLLIN))
				continue;
			while (read(pfd[i].fd, &ev, sizeof(ev)) == sizeof(ev)) {
				if (ev.type == EV_KEY && ev.value == 1) {
					printf("%d\n", ev.code);
					return 0;
				}
			}
		}
	}
}

/*
 * powerkey <hold_ms>: watch KEY_POWER forever. Prints "short" when it is
 * released before <hold_ms>, "long" as soon as it has been held that long
 * (once per press). Only devices that have KEY_POWER are opened.
 */
static int cmd_powerkey(int hold_ms)
{
	struct pollfd pfd[MAX_DEVS];
	int n = 0, all = open_inputs(pfd), down = 0, fired = 0;
	struct timespec t0 = { 0 }, now;

	for (int i = 0; i < all; i++) {
		unsigned long caps[KEY_CNT / BITS_PER_LONG + 1] = { 0 };

		if (ioctl(pfd[i].fd, EVIOCGBIT(EV_KEY, sizeof(caps)), caps) >= 0 &&
		    (caps[KEY_POWER / BITS_PER_LONG] & (1UL << (KEY_POWER % BITS_PER_LONG))))
			pfd[n++] = pfd[i];
		else
			close(pfd[i].fd);
	}
	if (!n) {
		fprintf(stderr, "no input device with KEY_POWER\n");
		return 1;
	}
	setvbuf(stdout, NULL, _IOLBF, 0);
	for (;;) {
		int timeout = -1;

		if (down && !fired) {
			clock_gettime(CLOCK_MONOTONIC, &now);
			timeout = hold_ms - (int)((now.tv_sec - t0.tv_sec) * 1000 +
						  (now.tv_nsec - t0.tv_nsec) / 1000000);
			if (timeout <= 0) {
				puts("long");
				fired = 1;
				continue;
			}
		}
		if (poll(pfd, n, timeout) < 0)
			return 1;
		for (int i = 0; i < n; i++) {
			struct input_event ev;

			if (!(pfd[i].revents & POLLIN))
				continue;
			while (read(pfd[i].fd, &ev, sizeof(ev)) == sizeof(ev)) {
				if (ev.type != EV_KEY || ev.code != KEY_POWER)
					continue;
				if (ev.value == 1 && !down) {
					down = 1;
					fired = 0;
					clock_gettime(CLOCK_MONOTONIC, &t0);
				} else if (ev.value == 0 && down) {
					if (!fired)
						puts("short");
					down = 0;
				}
			}
		}
	}
}

static int cmd_onsource(void)
{
	int fd = open("/dev/i2c-0", O_RDWR);
	unsigned char reg = 0xf5, val;
	/*
	 * One transfer: between a write() and a read() the PMIC's drivers (the
	 * gauge, starting at the same time) can select another register
	 */
	struct i2c_msg msg[] = {
		{ .addr = 0x20, .len = 1, .buf = &reg },
		{ .addr = 0x20, .flags = I2C_M_RD, .len = 1, .buf = &val },
	};
	struct i2c_rdwr_ioctl_data xfer = { .msgs = msg, .nmsgs = 2 };

	if (fd < 0 || ioctl(fd, I2C_RDWR, &xfer) != 2) {
		puts("unknown");
		return 1;
	}
	printf("0x%02x\n", val);
	return 0;
}

/*
 * Seconds since power on: the ARM generic timer counts from SoC reset and
 * is never reset by the boot chain (U-Boot's bootstage times use it too,
 * and it keeps running across kexec). Linux lets user space read it.
 */
static int cmd_clock(void)
{
#ifdef __aarch64__
	unsigned long cnt, frq;

	asm volatile("isb; mrs %0, cntvct_el0" : "=r"(cnt));
	asm volatile("mrs %0, cntfrq_el0" : "=r"(frq));
	if (!frq)
		return 1;
	printf("%lu.%03lu\n", cnt / frq, (cnt % frq) * 1000 / frq);
	return 0;
#else
	return 1;
#endif
}

/* ---------------------------------------------------------------------- */
/* Battery drawing: pixel art on a 320x240 grid, each logical pixel 2x2  */
/* (as the splash). Geometry and colours must match make-images.py.      */

#define LS 2			/* screen pixels per logical pixel */
#define SEGS 10
#define SX0 106			/* first segment, logical */
#define SEG_W 9
#define SEG_GAP 2
#define SY0 74
#define SY1 130
#define TEXT_Y 147		/* top of the percent digits, logical */
#define TSCALE 4		/* 5x7 font -> 20x28 logical px per glyph */
#define TADV 7			/* glyph advance in font columns (2 apart) */
#define BLUE 0x2878ff		/* letter outlines of the splash */
#define EDGE 0x0a1e50		/* their dark edge */
#define RED 0xf0465a		/* the same for the charge error */
#define RED_EDGE 0x3c0a14
#define SLOT 0x101830		/* an empty segment */

/* the pixel font of the splash (make-images.py GLYPHS): digits, %, ! */
#define G_PERCENT 10
#define G_BANG 11
static const unsigned char font5x7[12][7] = {
	{ 0x0e, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0e },	/* 0 */
	{ 0x04, 0x0c, 0x04, 0x04, 0x04, 0x04, 0x0e },	/* 1 */
	{ 0x1e, 0x01, 0x01, 0x0e, 0x10, 0x10, 0x1f },	/* 2 */
	{ 0x1e, 0x01, 0x01, 0x0e, 0x01, 0x01, 0x1e },	/* 3 */
	{ 0x11, 0x11, 0x11, 0x1f, 0x01, 0x01, 0x01 },	/* 4 */
	{ 0x1f, 0x10, 0x10, 0x1e, 0x01, 0x01, 0x1e },	/* 5 */
	{ 0x0e, 0x10, 0x10, 0x1e, 0x11, 0x11, 0x0e },	/* 6 */
	{ 0x1f, 0x01, 0x02, 0x04, 0x04, 0x04, 0x04 },	/* 7 */
	{ 0x0e, 0x11, 0x11, 0x0e, 0x11, 0x11, 0x0e },	/* 8 */
	{ 0x0e, 0x11, 0x11, 0x0f, 0x01, 0x01, 0x0e },	/* 9 */
	{ 0x19, 0x19, 0x02, 0x04, 0x08, 0x13, 0x13 },	/* % */
	{ 0x0e, 0x0e, 0x0e, 0x0e, 0x0e, 0x00, 0x0e },	/* ! (bold, for the warning) */
};

struct fb {
	unsigned char *mem;
	int w, h, bpp, stride;
};

static void fb_rect(struct fb *fb, int x0, int y0, int x1, int y1,
		    unsigned r, unsigned g, unsigned b)
{
	for (int y = y0; y < y1 && y < fb->h; y++) {
		for (int x = x0; x < x1 && x < fb->w; x++) {
			unsigned char *p = fb->mem + y * fb->stride + x * (fb->bpp / 8);

			if (fb->bpp == 32) {
				p[0] = b; p[1] = g; p[2] = r; p[3] = 0xff;
			} else if (fb->bpp == 16) {
				unsigned short v = ((r >> 3) << 11) | ((g >> 2) << 5) | (b >> 3);
				memcpy(p, &v, 2);
			}
		}
	}
}

/* a rectangle of logical pixels, colour 0xRRGGBB */
static void lrect(struct fb *fb, int x0, int y0, int x1, int y1, unsigned rgb)
{
	fb_rect(fb, x0 * LS, y0 * LS, x1 * LS, y1 * LS, rgb >> 16, (rgb >> 8) & 0xff, rgb & 0xff);
}

/* rgb moved toward `to` by a/256 */
static unsigned mix(unsigned rgb, unsigned to, int a)
{
	unsigned out = 0;

	for (int sh = 0; sh <= 16; sh += 8) {
		int c = (rgb >> sh) & 0xff, t = (to >> sh) & 0xff;

		out |= (unsigned)(c + (t - c) * a / 256) << sh;
	}
	return out;
}

/* segment i in colour base: a light top row, a darker bottom */
static void segment(struct fb *fb, int i, unsigned base)
{
	int x0 = SX0 + i * (SEG_W + SEG_GAP), x1 = x0 + SEG_W;

	lrect(fb, x0, SY0, x1, SY1, base);
	if (base == SLOT)
		return;
	lrect(fb, x0, SY0, x1, SY0 + 1, mix(base, 0xffffff, 115));
	lrect(fb, x0, SY1 - 2, x1, SY1, mix(base, 0x000000, 90));
}

/*
 * txt centred on x = cx, top at y (logical) in the splash's letter style:
 * the glyphs in `fill` (black: hollow), an outline around them in `line`
 * and an edge around that in `edge`
 */
#define TW 116
#define TH 34
static void hollow_text(struct fb *fb, const char *txt, int cx, int y,
			unsigned fill, unsigned line, unsigned edge)
{
	static unsigned char m[TH][TW];	/* 1 glyph, 2 outline, 3 edge */
	int n = strlen(txt), tw = (n * TADV - 2) * TSCALE, ox, oy;

	memset(m, 0, sizeof(m));
	for (int i = 0; i < n && i < 4; i++) {
		int idx = txt[i] == '%' ? G_PERCENT : txt[i] == '!' ? G_BANG : txt[i] - '0';

		for (int row = 0; row < 7; row++)
			for (int col = 0; col < 5; col++)
				if (font5x7[idx][row] & (0x10 >> col))
					for (int dy = 0; dy < TSCALE; dy++)
						for (int dx = 0; dx < TSCALE; dx++)
							m[2 + row * TSCALE + dy][2 + (i * TADV + col) * TSCALE + dx] = 1;
	}
	/* outline: next to a glyph pixel; edge: next to the outline */
	for (int pass = 2; pass <= 3; pass++)
		for (int y = 1; y < TH - 1; y++)
			for (int x = 1; x < TW - 1; x++) {
				if (m[y][x])
					continue;
				for (int k = 0; k < 9; k++) {
					unsigned char v = m[y - 1 + k / 3][x - 1 + k % 3];

					if (v && v < pass) {
						m[y][x] = pass;
						break;
					}
				}
			}
	ox = cx - tw / 2 - 2;
	oy = y - 2;
	for (int j = 0; j < TH; j++)
		for (int i = 0; i < TW; i++)
			if (m[j][i])
				lrect(fb, ox + i, oy + j, ox + i + 1, oy + j + 1,
				      m[j][i] == 1 ? fill : m[j][i] == 2 ? line : edge);
}

/* Copy rows [y0, y1) of a binary PPM (P6, 8 bit) back onto the framebuffer */
static void fb_restore_rows(struct fb *fb, const char *ppm, int y0, int y1)
{
	FILE *f = fopen(ppm, "rb");
	int w, h, max;
	unsigned char *row;

	if (!f)
		return;
	if (fscanf(f, "P6 %d %d %d", &w, &h, &max) != 3 || max != 255 || w > 4096) {
		fclose(f);
		return;
	}
	fgetc(f);			/* single whitespace after the header */
	row = malloc(w * 3);
	for (int y = 0; y < h && y < y1 && row; y++) {
		if (fread(row, 3, w, f) != (size_t)w)
			break;
		if (y < y0)
			continue;
		for (int x = 0; x < w; x++)
			fb_rect(fb, x, y, x + 1, y + 1, row[3 * x], row[3 * x + 1], row[3 * x + 2]);
	}
	free(row);
	fclose(f);
}

enum charge_state { CHARGING, FULL, ERROR };

static int cmd_battery(enum charge_state state, int pct, int frame, const char *bg)
{
	struct fb_var_screeninfo var;
	struct fb_fix_screeninfo fix;
	struct fb fb;
	/* R36S_FB_FILE: draw into a 640x480 XRGB8888 file instead (previews) */
	const char *test = getenv("R36S_FB_FILE");
	int fd = open(test ? test : "/dev/fb0", O_RDWR);
	char txt[8];
	int lit, fill;
	unsigned base;

	if (fd < 0)
		return 1;
	if (test) {
		memset(&var, 0, sizeof(var));
		memset(&fix, 0, sizeof(fix));
		var.xres = 640;
		var.yres = 480;
		var.bits_per_pixel = 32;
		fix.line_length = 640 * 4;
		fix.smem_len = 640 * 480 * 4;
	} else if (ioctl(fd, FBIOGET_VSCREENINFO, &var) < 0 ||
		   ioctl(fd, FBIOGET_FSCREENINFO, &fix) < 0) {
		return 1;
	}
	fb.w = var.xres;
	fb.h = var.yres;
	fb.bpp = var.bits_per_pixel;
	fb.stride = fix.line_length;
	fb.mem = mmap(NULL, fix.smem_len, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0);
	if (fb.mem == MAP_FAILED)
		return 1;

	if (pct < 0)
		pct = 0;
	if (pct > 100)
		pct = 100;
	base = pct <= 15 ? 0xf0465a : pct <= 40 ? 0xffc83c : 0x50d778;

	/*
	 * 10 segments: lit = ceil(pct / 10).
	 * charging: the empty ones fill up one per frame in a dim colour, then
	 *           start again;
	 * error:    the level in the dim colour, and every other frame a red
	 *           "!" in the empty battery instead
	 */
	lit = (pct + 9) / 10;
	fill = state == CHARGING && lit < SEGS ? lit + frame % (SEGS - lit + 1) : lit;
	if (state == ERROR)
		base = mix(base, 0x000000, 140);
	if (state == ERROR && frame % 2 == 0) {
		lrect(&fb, SX0, SY0, SX0 + SEGS * (SEG_W + SEG_GAP) - SEG_GAP, SY1, 0);
		hollow_text(&fb, "!", 160, (SY0 + SY1) / 2 - 7 * TSCALE / 2, RED, RED, RED_EDGE);
	} else {
		for (int i = 0; i < SEGS; i++)
			segment(&fb, i, i < lit ? base : i < fill ? mix(base, 0x000000, 140) : SLOT);
	}

	/* percent, centred: its rows from the background first */
	snprintf(txt, sizeof(txt), "%d%%", pct);
	fb_restore_rows(&fb, bg, (TEXT_Y - 2) * LS, (TEXT_Y - 2 + TH) * LS);
	hollow_text(&fb, txt, 160, TEXT_Y, 0, BLUE, EDGE);

	munmap(fb.mem, fix.smem_len);
	close(fd);
	return 0;
}

int main(int argc, char **argv)
{
	if (argc >= 5 && !strcmp(argv[1], "battery")) {
		enum charge_state st = !strcmp(argv[2], "full") ? FULL :
				       !strcmp(argv[2], "error") ? ERROR : CHARGING;

		return cmd_battery(st, atoi(argv[3]), atoi(argv[4]),
				   argc >= 6 ? argv[5] : "/charge.ppm");
	}
	if (argc >= 3 && !strcmp(argv[1], "pressed"))
		return cmd_pressed(atoi(argv[2]));
	if (argc >= 3 && !strcmp(argv[1], "wait"))
		return cmd_wait(atoi(argv[2]));
	if (argc >= 2 && !strcmp(argv[1], "onsource"))
		return cmd_onsource();
	if (argc >= 2 && !strcmp(argv[1], "clock"))
		return cmd_clock();
	if (argc >= 2 && !strcmp(argv[1], "powerkey"))
		return cmd_powerkey(argc >= 3 ? atoi(argv[2]) : 2000);
	fprintf(stderr, "usage: %s pressed <code> | wait <ms> | onsource | clock | powerkey [hold_ms] | battery <charging|full|error> <pct> <frame> [bg]\n",
		argv[0]);
	return 2;
}
