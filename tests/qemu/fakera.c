// SPDX-License-Identifier: GPL-3.0-or-later
/*
 * fakera: a fake RetroArch for the QEMU scenarios, installed in the guest as
 * /usr/bin/retroarch (so its process name is "retroarch").
 *
 *   retroarch [--verbose] [--appendconfig=<f>] [-c <cfg>] [-L <core.so> <rom>]
 *
 * What it models of RetroArch 1.22.2 (docs/retroarch-notes.md):
 *  - with -L the core file is mmap()ed, so /proc/<pid>/maps shows
 *    /usr/lib/libretro/<core>_libretro.so: that is how r36s-sysmenu tells a
 *    game from RetroArch's own menu. A missing core or ROM: exit 1, as
 *    RetroArch does when content fails to load from the command line.
 *    Without -L it runs with its "menu" open (Advanced mode).
 *  - it is a DRM master and animates the screen (like drmapp): the system
 *    menu borrows that frame. The "RetroArch menu" (MENU_TOGGLE) is drawn
 *    as purple stripes, the current state slot as small squares top left.
 *    Without a controlling terminal it starts a session on /dev/tty1.
 *  - stdin commands (only when stdin is a FIFO): non-blocking, polled once
 *    per frame (~16 ms), every complete line of one poll is one batch.
 *    "Map" commands are virtual hotkey presses: identical lines in one poll
 *    are one press, and a command present in two consecutive polls is
 *    "held" (no new press). Within a frame: QUIT, then MENU_TOGGLE, then
 *    (only with the menu closed) STATE_SLOT_PLUS/MINUS, then SAVE_STATE /
 *    LOAD_STATE. LOAD_STATE_SLOT <n> runs at once (action command).
 *  - QUIT (and CLOSE_CONTENT when quit_on_close_content is 1 or 2) quits:
 *    <rom base>.state.auto + .state.auto.png, exit 0. quit_press_twice
 *    (default "true", as in RetroArch) makes the first one only arm a 3 s
 *    window. The two keys are read from ~/.config/retroarch/retroarch.cfg
 *    (or -c <cfg>) and the --appendconfig files.
 *  - SAVE_STATE writes <base>.state (slot 0), <base>.stateN or
 *    <base>.state.auto (slot -1), then the .png thumbnail. STATE_SLOT_PLUS
 *    wraps 999 -> 0, STATE_SLOT_MINUS stops at -1. The slot starts at 0
 *    (-e N sets it). Thumbnails are 160x120 PNGs of one colour per slot
 *    (fakera_slot_rgb: auto blue, 0 red, 1 yellow, 2 green, 3 cyan, other
 *    magenta, with a black border): a scenario can look for that colour
 *    in the system menu's preview.
 *  - SIGTERM / SIGINT: auto save and exit 0 (as RetroArch does).
 *
 * Logs (for the scenario checks; times are CLOCK_BOOTTIME ms = /proc/uptime):
 *   /tmp/ra-cmds    "<ms> <poll> <line>" for every line read from stdin;
 *                   <poll> numbers the read batches (same poll = same frame)
 *   /tmp/ra-events  "<ms> <event>": start (args), cont (pending=<bytes>
 *                   waiting on stdin at SIGCONT), slot <n>, save <file>,
 *                   load <file> ok|missing, menu open|closed,
 *                   quit armed|<file>, ignored <cmd> (menu open), exit <rc>
 *   stdout          "fakera: ..." lines (RetroArch's log, via run-core)
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <signal.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>
#include <drm/drm.h>
#include <drm/drm_mode.h>
#include <drm/drm_fourcc.h>

#define CMDS "/tmp/ra-cmds"
#define EVENTS "/tmp/ra-events"
#define TW 160
#define TH 120

static volatile sig_atomic_t got_cont, got_term;
static const char *rom;
static char base[4096];
static int slot, menu, quit_twice = 1, quit_on_close;
static long quit_armed_ms = -1;
static unsigned frame;

static long now_ms(void)
{
	struct timespec t;
	clock_gettime(CLOCK_BOOTTIME, &t);
	return t.tv_sec * 1000L + t.tv_nsec / 1000000;
}

static void append(const char *file, const char *fmt, ...)
{
	FILE *f = fopen(file, "a");
	va_list ap;
	if (!f)
		return;
	fprintf(f, "%ld ", now_ms());
	va_start(ap, fmt);
	vfprintf(f, fmt, ap);
	va_end(ap);
	fputc('\n', f);
	fclose(f);
}

#define event(...) append(EVENTS, __VA_ARGS__)

/* --- PNG (stored deflate blocks, no compression) --- */
static uint32_t crc_table[256];
static uint32_t crc(uint32_t c, const uint8_t *p, size_t n)
{
	if (!crc_table[1])
		for (uint32_t i = 0; i < 256; i++) {
			uint32_t v = i;
			for (int k = 0; k < 8; k++)
				v = v & 1 ? 0xedb88320u ^ (v >> 1) : v >> 1;
			crc_table[i] = v;
		}
	c = ~c;
	while (n--)
		c = crc_table[(c ^ *p++) & 0xff] ^ (c >> 8);
	return ~c;
}

static void be32(uint8_t *p, uint32_t v) { p[0] = v >> 24; p[1] = v >> 16; p[2] = v >> 8; p[3] = v; }

static void chunk(FILE *f, const char *type, const uint8_t *data, uint32_t len)
{
	uint8_t h[8];
	be32(h, len);
	memcpy(h + 4, type, 4);
	fwrite(h, 1, 8, f);
	fwrite(data, 1, len, f);
	uint32_t c = crc(crc(0, (const uint8_t *)type, 4), data, len);
	be32(h, c);
	fwrite(h, 1, 4, f);
}

uint32_t fakera_slot_rgb(int s)
{
	switch (s) {
	case -1: return 0x0000ff;
	case 0: return 0xff0000;
	case 1: return 0xffff00;
	case 2: return 0x00ff00;
	case 3: return 0x00ffff;
	default: return 0xff00ff;
	}
}

static int write_png(const char *path, uint32_t rgb)
{
	enum { ROW = 1 + TW * 3, RAW = ROW * TH };
	static uint8_t raw[RAW], z[RAW + 64];
	uint8_t ihdr[13] = {0};
	size_t n = 0, off = 0;
	uint32_t a = 1, b = 0;
	FILE *f;

	for (int y = 0; y < TH; y++) {
		raw[y * ROW] = 0;
		for (int x = 0; x < TW; x++) {
			int edge = x < 4 || y < 4 || x >= TW - 4 || y >= TH - 4;
			uint32_t v = edge ? 0 : rgb;
			uint8_t *p = raw + y * ROW + 1 + x * 3;
			p[0] = v >> 16; p[1] = v >> 8; p[2] = v;
		}
	}
	z[n++] = 0x78; z[n++] = 0x01;
	while (off < RAW) { /* stored blocks of up to 65535 bytes */
		size_t len = RAW - off > 65535 ? 65535 : RAW - off;
		z[n++] = off + len == RAW;
		z[n++] = len; z[n++] = len >> 8; z[n++] = ~len; z[n++] = ~len >> 8;
		memcpy(z + n, raw + off, len);
		n += len; off += len;
	}
	for (size_t i = 0; i < RAW; i++) { a = (a + raw[i]) % 65521; b = (b + a) % 65521; }
	be32(z + n, b << 16 | a); n += 4;

	be32(ihdr, TW); be32(ihdr + 4, TH);
	ihdr[8] = 8; ihdr[9] = 2; /* 8-bit RGB */
	if (!(f = fopen(path, "wb")))
		return -1;
	fwrite("\x89PNG\r\n\x1a\n", 1, 8, f);
	chunk(f, "IHDR", ihdr, 13);
	chunk(f, "IDAT", z, n);
	chunk(f, "IEND", NULL, 0);
	return fclose(f);
}

/* --- states --- */
static void state_path(char *out, size_t sz, int s)
{
	if (s < 0)
		snprintf(out, sz, "%s.state.auto", base);
	else if (s == 0)
		snprintf(out, sz, "%s.state", base);
	else
		snprintf(out, sz, "%s.state%d", base, s);
}

static void save_state(int s)
{
	char p[4200], png[4300];
	FILE *f;
	state_path(p, sizeof(p), s);
	if (!(f = fopen(p, "w"))) {
		event("save %s failed", p);
		return;
	}
	fprintf(f, "fakera state slot %d frame %u\n", s, frame);
	fclose(f);
	snprintf(png, sizeof(png), "%s.png", p);
	write_png(png, fakera_slot_rgb(s));
	event("save %s", p);
	printf("fakera: saved %s\n", p);
}

static void load_state(int s)
{
	char p[4200];
	state_path(p, sizeof(p), s);
	event("load %s %s", p, access(p, R_OK) ? "missing" : "ok");
}

static void quit(int rc)
{
	if (rom)
		save_state(-1);
	event("exit %d", rc);
	printf("fakera: exit %d\n", rc);
	exit(rc);
}

/* --- config: quit_press_twice, quit_on_close_content --- */
static void read_cfg(const char *path)
{
	char line[512], key[128], val[128];
	FILE *f = fopen(path, "r");
	if (!f)
		return;
	while (fgets(line, sizeof(line), f)) {
		if (sscanf(line, " %127[a-z_0-9] = \"%127[^\"]\"", key, val) != 2)
			continue;
		if (!strcmp(key, "quit_press_twice"))
			quit_twice = !strcmp(val, "true");
		else if (!strcmp(key, "quit_on_close_content"))
			quit_on_close = atoi(val);
	}
	fclose(f);
}

/* --- commands --- */
enum { C_QUIT, C_CLOSE, C_MENU, C_PLUS, C_MINUS, C_SAVE, C_LOAD, NMAP };
static const char *map_names[NMAP] = {
	"QUIT", "CLOSE_CONTENT", "MENU_TOGGLE", "STATE_SLOT_PLUS", "STATE_SLOT_MINUS", "SAVE_STATE", "LOAD_STATE",
};
static int now_set[NMAP], prev_set[NMAP];

static void quit_press(const char *what)
{
	long t = now_ms();
	if (quit_twice && (quit_armed_ms < 0 || t - quit_armed_ms > 3000)) {
		quit_armed_ms = t;
		event("quit armed (%s, press again)", what);
		return;
	}
	quit(0);
}

static void line_cmd(const char *l)
{
	int i;
	if (!strncmp(l, "LOAD_STATE_SLOT", 15) && (l[15] == ' ' || !l[15])) {
		load_state((int)strtoul(l + 15, NULL, 10));
		return;
	}
	for (i = 0; i < NMAP; i++)
		if (!strcmp(l, map_names[i])) {
			now_set[i] = 1;
			return;
		}
	event("unrecognized \"%s\"", l);
}

/* one frame's worth of hotkeys, in runloop_check_state order */
static void hotkeys(void)
{
	int press[NMAP], i;
	for (i = 0; i < NMAP; i++) {
		press[i] = now_set[i] && !prev_set[i];
		prev_set[i] = now_set[i];
		now_set[i] = 0;
	}
	if (press[C_CLOSE]) {
		if (rom && quit_on_close)
			quit_press("CLOSE_CONTENT");
		else
			event("close content (no effect: quit_on_close_content = 0 or no game)");
	}
	if (press[C_QUIT])
		quit_press("QUIT");
	if (press[C_MENU]) {
		menu = !menu || !rom; /* no content: the menu stays */
		event("menu %s", menu ? "open" : "closed");
	}
	for (i = C_PLUS; i <= C_LOAD; i++)
		if (press[i] && menu) {
			event("ignored %s (menu open)", map_names[i]);
			press[i] = 0;
		}
	if (press[C_PLUS] || press[C_MINUS]) {
		if (press[C_PLUS])
			slot = slot >= 999 ? 0 : slot + 1;
		if (press[C_MINUS] && slot > -1)
			slot--;
		event("slot %d", slot);
	}
	if (press[C_SAVE])
		save_state(slot);
	if (press[C_LOAD])
		load_state(slot);
}

static char buf[4096];
static size_t blen;
static unsigned polls;

static void poll_stdin(void)
{
	ssize_t n;
	int got = 0;
	while (blen < sizeof(buf) && (n = read(0, buf + blen, sizeof(buf) - blen)) > 0) {
		blen += n;
		got = 1;
	}
	if (got) {
		char *s = buf, *nl;
		polls++;
		while ((nl = memchr(s, '\n', buf + blen - s))) {
			*nl = 0;
			append(CMDS, "%u %s", polls, s);
			line_cmd(s);
			s = nl + 1;
		}
		blen -= s - buf;
		memmove(buf, s, blen);
		if (blen == sizeof(buf))
			blen = 0; /* full and no newline: discarded */
	}
	hotkeys();
}

/* --- display --- */
struct disp {
	int fd, w, h, pitch, ok;
	uint32_t conn, crtc, fbid[2], *px[2];
	struct drm_mode_modeinfo mode;
};

static int disp_open(struct disp *d)
{
	uint32_t conns[8], crtcs[8];
	struct drm_mode_card_res res = {0};
	struct drm_mode_get_connector c = {0};
	/* GETCONNECTOR copies the modes only when they all fit (vkms has many) */
	static struct drm_mode_modeinfo modes[256];
	int i;
	memset(d, 0, sizeof(*d));
	if ((d->fd = open("/dev/dri/card0", O_RDWR | O_CLOEXEC)) < 0)
		return -1;
	ioctl(d->fd, DRM_IOCTL_MODE_GETRESOURCES, &res);
	if (!res.count_connectors || !res.count_crtcs)
		return -1;
	res.connector_id_ptr = (uintptr_t)conns; res.crtc_id_ptr = (uintptr_t)crtcs;
	if (res.count_connectors > 8) res.count_connectors = 8;
	if (res.count_crtcs > 8) res.count_crtcs = 8;
	res.count_fbs = res.count_encoders = 0;
	ioctl(d->fd, DRM_IOCTL_MODE_GETRESOURCES, &res);
	c.connector_id = conns[0];
	ioctl(d->fd, DRM_IOCTL_MODE_GETCONNECTOR, &c);
	if (!c.count_modes)
		return -1;
	if (c.count_modes > 256)
		return -1;
	c.modes_ptr = (uintptr_t)modes;
	c.count_props = c.count_encoders = 0;
	ioctl(d->fd, DRM_IOCTL_MODE_GETCONNECTOR, &c);
	for (i = 0; i < (int)c.count_modes; i++)
		if (modes[i].hdisplay == 640 && modes[i].vdisplay == 480)
			break;
	if (i == (int)c.count_modes)
		i = 0;
	d->mode = modes[i]; d->conn = conns[0]; d->crtc = crtcs[0];
	d->w = d->mode.hdisplay; d->h = d->mode.vdisplay;
	for (int f = 0; f < 2; f++) {
		struct drm_mode_create_dumb cd = { .width = d->w, .height = d->h, .bpp = 32 };
		struct drm_mode_fb_cmd2 fb = { .width = d->w, .height = d->h, .pixel_format = DRM_FORMAT_XRGB8888 };
		struct drm_mode_map_dumb md = {0};
		if (ioctl(d->fd, DRM_IOCTL_MODE_CREATE_DUMB, &cd))
			return -1;
		fb.handles[0] = cd.handle; fb.pitches[0] = cd.pitch; d->pitch = cd.pitch;
		if (ioctl(d->fd, DRM_IOCTL_MODE_ADDFB2, &fb))
			return -1;
		d->fbid[f] = fb.fb_id; md.handle = cd.handle;
		ioctl(d->fd, DRM_IOCTL_MODE_MAP_DUMB, &md);
		d->px[f] = mmap(0, cd.size, PROT_READ | PROT_WRITE, MAP_SHARED, d->fd, md.offset);
		if (d->px[f] == MAP_FAILED)
			return -1;
	}
	d->ok = 1;
	printf("fakera: display %dx%d\n", d->w, d->h);
	return 0;
}

static void disp_frame(struct disp *d)
{
	static unsigned drawn;
	int b = drawn++ & 1;
	uint32_t *p = d->px[b];
	int x, y, bx = (frame * 8) % d->w;
	struct drm_mode_crtc cr = {
		.crtc_id = d->crtc, .fb_id = d->fbid[b], .set_connectors_ptr = (uintptr_t)&d->conn,
		.count_connectors = 1, .mode = d->mode, .mode_valid = 1,
	};
	for (y = 0; y < d->h; y++) {
		uint32_t *row = p + y * d->pitch / 4;
		for (x = 0; x < d->w; x++) {
			uint32_t v;
			if (menu)
				v = (y / 24) & 1 ? 0x281e64 : 0x503c8c; /* "RGUI" */
			else
				v = ((x / 40 + y / 40) & 1) ? 0x406080 : 0xc08040;
			if (x >= bx && x < bx + 40)
				v = 0xffffff;
			row[x] = v;
		}
	}
	/* current slot: slot+1 squares (none for auto) */
	for (int s = 0; s <= slot && s < 20; s++)
		for (y = 8; y < 24; y++)
			for (x = 8 + s * 22; x < 24 + s * 22; x++)
				p[y * d->pitch / 4 + x] = 0x202020;
	if (ioctl(d->fd, DRM_IOCTL_MODE_SETCRTC, &cr)) {
		/* not the master (yet): someone else still has the display */
		if (frame % 60 == 0)
			printf("fakera: setcrtc: %s\n", strerror(errno));
		ioctl(d->fd, DRM_IOCTL_SET_MASTER, 0);
	}
}

static void on_cont(int s) { (void)s; got_cont = 1; }
static void on_term(int s) { (void)s; got_term = 1; }

int main(int argc, char **argv)
{
	const char *core = NULL, *cfg = NULL;
	char appended[8][512], args[1024] = "";
	int napp = 0, fifo, fd;
	struct stat st;
	struct disp d;

	setvbuf(stdout, NULL, _IOLBF, 0);
	for (int i = 1; i < argc; i++) {
		size_t l = strlen(args);
		snprintf(args + l, sizeof(args) - l, "%s%s", l ? " " : "", argv[i]);
	}
	for (int i = 1; i < argc; i++) {
		if (!strcmp(argv[i], "-L") && i + 1 < argc)
			core = argv[++i];
		else if ((!strcmp(argv[i], "-c") || !strcmp(argv[i], "--config")) && i + 1 < argc)
			cfg = argv[++i];
		else if (!strcmp(argv[i], "-e") && i + 1 < argc)
			slot = atoi(argv[++i]);
		else if (!strcmp(argv[i], "--appendconfig") && i + 1 < argc && napp < 8)
			snprintf(appended[napp++], 512, "%s", argv[++i]);
		else if (!strncmp(argv[i], "--appendconfig=", 15) && napp < 8)
			snprintf(appended[napp++], 512, "%s", argv[i] + 15);
		else if (argv[i][0] != '-')
			rom = argv[i];
	}
	event("start %s", args);
	printf("fakera: started: %s\n", args);

	if (cfg)
		read_cfg(cfg);
	else {
		char p[512];
		snprintf(p, sizeof(p), "%s/.config/retroarch/retroarch.cfg", getenv("HOME") ? getenv("HOME") : "/root");
		read_cfg(p);
	}
	for (int i = 0; i < napp; i++) /* "a|b" lists, as RetroArch */
		for (char *s = strtok(appended[i], "|"); s; s = strtok(NULL, "|"))
			read_cfg(s);
	printf("fakera: quit_press_twice=%d quit_on_close_content=%d\n", quit_twice, quit_on_close);

	if (core) {
		void *m;
		if ((fd = open(core, O_RDONLY)) < 0 || fstat(fd, &st) || !st.st_size ||
		    (m = mmap(0, st.st_size, PROT_READ, MAP_PRIVATE, fd, 0)) == MAP_FAILED) {
			printf("fakera: cannot load core %s\n", core);
			event("exit 1 (core %s)", core);
			return 1;
		}
		(void)m;
		if (!rom || access(rom, R_OK)) {
			printf("fakera: cannot load content %s\n", rom ? rom : "(none)");
			event("exit 1 (content)");
			return 1;
		}
		snprintf(base, sizeof(base), "%s", rom);
		char *dot = strrchr(base, '.'), *sl = strrchr(base, '/');
		if (dot && (!sl || dot > sl))
			*dot = 0;
	} else {
		rom = NULL;
		menu = 1;
	}

	/* on tty1, like RetroArch started by the frontend */
	if ((fd = open("/dev/tty", O_RDWR)) >= 0)
		close(fd);
	else {
		setsid();
		/* kept open: the last close of a tty drops it as controlling terminal */
		if (open("/dev/tty1", O_RDWR) < 0)
			printf("fakera: /dev/tty1: %s\n", strerror(errno));
	}

	signal(SIGCONT, on_cont);
	signal(SIGTERM, on_term);
	signal(SIGINT, on_term);
	signal(SIGPIPE, SIG_IGN);
	fifo = !fstat(0, &st) && S_ISFIFO(st.st_mode);
	if (fifo)
		fcntl(0, F_SETFL, fcntl(0, F_GETFL) | O_NONBLOCK);
	else
		printf("fakera: stdin is not a FIFO: no commands\n");

	if (disp_open(&d))
		printf("fakera: no display (%s)\n", strerror(errno));
	for (frame = 0;; frame++) {
		if (got_cont) {
			int pending = 0;
			got_cont = 0;
			if (fifo)
				ioctl(0, FIONREAD, &pending);
			event("cont pending=%d", pending);
		}
		if (got_term)
			quit(0);
		if (fifo)
			poll_stdin();
		if (d.ok && !(frame & 1))
			disp_frame(&d);
		if (frame % 120 == 0)
			printf("fakera: frame %u slot %d%s\n", frame, slot, menu ? " (menu)" : "");
		usleep(16000);
	}
}
