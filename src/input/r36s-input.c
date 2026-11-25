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
 *   r36s-input battery <pct> <blink> [background.ppm]
 *                               draw the battery level on /dev/fb0 inside the
 *                               outline of charge.ppm: 10 segments + percent;
 *                               blink=1 also lights the next segment (charging)
 *
 * Key codes are the Linux input codes, e.g. 114 KEY_VOLUMEDOWN,
 * 115 KEY_VOLUMEUP, 116 KEY_POWER, 304 BTN_SOUTH (B), 305 BTN_EAST (A),
 * 315 BTN_START, 544/545 BTN_DPAD_UP/DOWN, 103/108/28 KEY_UP/DOWN/ENTER.
 */
#include <dirent.h>
#include <fcntl.h>
#include <linux/fb.h>
#include <linux/i2c-dev.h>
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

	/* The rk8xx driver owns 0x20: force access for this one read */
	if (fd < 0 || ioctl(fd, I2C_SLAVE_FORCE, 0x20) < 0 ||
	    write(fd, &reg, 1) != 1 || read(fd, &val, 1) != 1) {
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
/* Battery drawing. Geometry must match make-images.py (charge.ppm).       */

#define BX0 200
#define BY0 160
#define BX1 440
#define BY1 290
#define PAD 12
#define SEGS 10
#define SEG_GAP 5
#define TEXT_Y 318		/* top of the percent digits */
#define SCALE 7			/* 5x7 font -> 35x49 px per glyph */

static const unsigned char font5x7[11][7] = {
	{ 0x0e, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0e },	/* 0 */
	{ 0x04, 0x0c, 0x04, 0x04, 0x04, 0x04, 0x0e },	/* 1 */
	{ 0x0e, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1f },	/* 2 */
	{ 0x1f, 0x02, 0x04, 0x02, 0x01, 0x11, 0x0e },	/* 3 */
	{ 0x02, 0x06, 0x0a, 0x12, 0x1f, 0x02, 0x02 },	/* 4 */
	{ 0x1f, 0x10, 0x1e, 0x01, 0x01, 0x11, 0x0e },	/* 5 */
	{ 0x06, 0x08, 0x10, 0x1e, 0x11, 0x11, 0x0e },	/* 6 */
	{ 0x1f, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08 },	/* 7 */
	{ 0x0e, 0x11, 0x11, 0x0e, 0x11, 0x11, 0x0e },	/* 8 */
	{ 0x0e, 0x11, 0x11, 0x0f, 0x01, 0x02, 0x0c },	/* 9 */
	{ 0x18, 0x19, 0x02, 0x04, 0x08, 0x13, 0x03 },	/* % */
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

static void fb_glyph(struct fb *fb, int x, int y, int idx,
		     unsigned r, unsigned g, unsigned b)
{
	for (int row = 0; row < 7; row++)
		for (int col = 0; col < 5; col++)
			if (font5x7[idx][row] & (0x10 >> col))
				fb_rect(fb, x + col * SCALE, y + row * SCALE,
					x + (col + 1) * SCALE, y + (row + 1) * SCALE, r, g, b);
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

static int cmd_battery(int pct, int blink, const char *bg)
{
	struct fb_var_screeninfo var;
	struct fb_fix_screeninfo fix;
	struct fb fb;
	/* R36S_FB_FILE: draw into a 640x480 XRGB8888 file instead (previews) */
	const char *test = getenv("R36S_FB_FILE");
	int fd = open(test ? test : "/dev/fb0", O_RDWR);
	char txt[8];
	int lit, n, x, seg_w, inner_w;
	unsigned r, g, b;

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
	if (pct <= 15) {
		r = 225; g = 70; b = 60;
	} else if (pct <= 40) {
		r = 240; g = 185; b = 60;
	} else {
		r = 90; g = 205; b = 110;
	}

	/* 10 segments: lit = ceil(pct / 10), the next one blinks while charging */
	inner_w = (BX1 - BX0) - 2 * PAD;
	seg_w = (inner_w - (SEGS - 1) * SEG_GAP) / SEGS;
	lit = (pct + 9) / 10;
	for (int i = 0; i < SEGS; i++) {
		int sx = BX0 + PAD + i * (seg_w + SEG_GAP);

		if (i < lit || (blink && i == lit))
			fb_rect(&fb, sx, BY0 + PAD, sx + seg_w, BY1 - PAD, r, g, b);
		else
			fb_rect(&fb, sx, BY0 + PAD, sx + seg_w, BY1 - PAD, 28, 44, 64);
	}

	/* percent text, centred */
	n = snprintf(txt, sizeof(txt), "%d%%", pct);
	x = (fb.w - (n * 6 - 1) * SCALE) / 2;
	fb_restore_rows(&fb, bg, TEXT_Y - 4, TEXT_Y + 7 * SCALE + 4);
	for (int i = 0; i < n; i++, x += 6 * SCALE)
		fb_glyph(&fb, x, TEXT_Y, txt[i] == '%' ? 10 : txt[i] - '0', 235, 242, 250);

	munmap(fb.mem, fix.smem_len);
	close(fd);
	return 0;
}

int main(int argc, char **argv)
{
	if (argc >= 4 && !strcmp(argv[1], "battery"))
		return cmd_battery(atoi(argv[2]), atoi(argv[3]),
				   argc >= 5 ? argv[4] : "/charge.ppm");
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
	fprintf(stderr, "usage: %s pressed <code> | wait <ms> | onsource | clock | powerkey [hold_ms] | battery <pct> <blink>\n",
		argv[0]);
	return 2;
}
