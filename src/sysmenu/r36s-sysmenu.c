// SPDX-License-Identifier: GPL-3.0-or-later
/*
 * r36s-sysmenu: the R36S system menu, drawn over whatever is on screen.
 *
 *   FN (press and release)     open / close the menu
 *   VOLUME UP / DOWN           volume
 *   FN held + VOLUME UP / DOWN brightness
 *
 * There is no compositor (RetroArch, the frontend, drives the display
 * through KMS itself), so the menu borrows the screen instead: every
 * process on tty1 (the frontend and the game it started) is stopped with
 * SIGSTOP, the framebuffer being scanned out is mapped through DRM
 * (GETFB2 + dumb map: root only) and the menu is drawn into it. Closing the
 * menu puts the original pixels back and continues the processes, so the
 * game resumes where it was. While the menu is open the gamepad is grabbed:
 * the paused programs never see the buttons used in it.
 *
 * Settings go through r36s-settings (volume, brightness, profile), which
 * also saves them and restores them at boot.
 *
 *   r36s-sysmenu                  daemon (r36s-sysmenu service)
 *   r36s-sysmenu --preview <ppm>  draw the menu over a test pattern into a
 *                                 640x480 PPM file (no device needed)
 */
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/input.h>
#include <poll.h>
#include <signal.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/sysinfo.h>
#include <sys/wait.h>
#include <syslog.h>
#include <time.h>
#include <unistd.h>
#include <drm/drm.h>
#include <drm/drm_fourcc.h>
#include <drm/drm_mode.h>
#include <linux/dma-buf.h>

#include "sysmenu-font.h"

#define GAMEPAD		"R36S Gamepad"	/* r36s-gamepad: buttons (FN too) + sticks */
#define VOLKEYS		"adc-keys"	/* VOLUME UP / DOWN */
#define SETTINGS	"/usr/bin/r36s-settings"
#define SUSPEND		"/usr/libexec/r36s/suspend"
#define SHOT_DIR	"/roms/screenshots"
#define TTY1		0x0401		/* tty_nr of /dev/tty1 (major 4, minor 1) */
#define STEP		5		/* volume / brightness step, percent */
#define MAX_PAUSED	256
#define BITS_PER_LONG	(8 * sizeof(long))

/* --- colours (0xRRGGBB) ----------------------------------------------------- */
#define C_PANEL		0x161b26
#define C_BORDER	0x2c3447
#define C_TEXT		0xe8ecf4
#define C_DIM		0x8a93a6
#define C_ACCENT	0x3d7bf2
#define C_SEL		0x24324f
#define C_TRACK		0x323a4d
#define C_WARN		0xf2a33d
#define C_BAD		0xf25c54

static volatile sig_atomic_t quit;

/* syslog, and a line in BOOT:/logs/boot.log, the timeline of the boot
 * (seconds since power on | stage | event; /usr/libexec/r36s/log keeps
 * the time Alpine started, since power on, in /run/r36s/t0) */
static void logmsg(const char *fmt, ...)
{
	char msg[256];
	double t0 = 0, up = 0;
	va_list ap;
	FILE *f;

	va_start(ap, fmt);
	vsnprintf(msg, sizeof(msg), fmt, ap);
	va_end(ap);
	syslog(LOG_INFO, "%s", msg);

	if ((f = fopen("/run/r36s/t0", "r"))) {
		if (fscanf(f, "%lf", &t0) != 1)
			t0 = 0;
		fclose(f);
	}
	if ((f = fopen("/proc/uptime", "r"))) {
		if (fscanf(f, "%lf", &up) != 1)
			up = 0;
		fclose(f);
	}
	if ((f = fopen("/boot/logs/boot.log", "a"))) {
		fprintf(f, "%9.3f  %-9s  %s\n", t0 + up, "sysmenu", msg);
		fclose(f);
	}
}

/* --- running programs ------------------------------------------------------ */

static pid_t paused[MAX_PAUSED];
static int npaused;

/* <state> <ppid> <tty_nr> of a process; 0 if it is gone */
static int proc_stat(pid_t pid, char *state, pid_t *ppid, int *tty)
{
	char path[64], buf[512], *p;
	int fd, n;

	snprintf(path, sizeof(path), "/proc/%d/stat", pid);
	fd = open(path, O_RDONLY);
	if (fd < 0)
		return 0;
	n = read(fd, buf, sizeof(buf) - 1);
	close(fd);
	if (n <= 0)
		return 0;
	buf[n] = 0;
	p = strrchr(buf, ')');		/* the name may contain spaces */
	if (!p)
		return 0;
	return sscanf(p + 2, "%c %d %*d %*d %d", state, ppid, tty) == 3;
}

static int proc_is(pid_t pid, const char *comm)
{
	char path[64], buf[32] = "";
	int fd, n;

	snprintf(path, sizeof(path), "/proc/%d/comm", pid);
	fd = open(path, O_RDONLY);
	if (fd < 0)
		return 0;
	n = read(fd, buf, sizeof(buf) - 1);
	close(fd);
	if (n > 0 && buf[n - 1] == '\n')
		n--;
	buf[n > 0 ? n : 0] = 0;
	return !strcmp(buf, comm);
}

/* Stop everything running on tty1 and wait until it has really stopped */
static void pause_tty1(void)
{
	DIR *d = opendir("/proc");
	struct dirent *e;
	int i, tries;

	npaused = 0;
	if (!d)
		return;
	while ((e = readdir(d)) && npaused < MAX_PAUSED) {
		pid_t pid = atoi(e->d_name), ppid;
		char st;
		int tty;

		if (pid <= 1 || pid == getpid())
			continue;
		if (!proc_stat(pid, &st, &ppid, &tty) || tty != TTY1)
			continue;
		if (kill(pid, SIGSTOP) == 0)
			paused[npaused++] = pid;
	}
	closedir(d);

	for (tries = 0; tries < 30; tries++) {
		int running = 0;

		for (i = 0; i < npaused; i++) {
			pid_t ppid;
			char st;
			int tty;

			if (proc_stat(paused[i], &st, &ppid, &tty) && st != 'T' && st != 't' &&
			    st != 'Z' && st != 'X')
				running++;
		}
		if (!running)
			break;
		usleep(10000);
	}
	/* a page flip queued just before the stop lands within a frame */
	usleep(40000);
}

static void resume_tty1(void)
{
	int i;

	for (i = 0; i < npaused; i++)
		kill(paused[i], SIGCONT);
	npaused = 0;
}

/* A core (a game) is loaded in RetroArch <pid>: one of /usr/lib/libretro's
 * cores is mapped (not the launcher core, which only starts the Tools) */
static int core_loaded(pid_t pid)
{
	char path[64], line[512];
	int found = 0;
	FILE *f;

	snprintf(path, sizeof(path), "/proc/%d/maps", pid);
	f = fopen(path, "r");
	if (!f)
		return 0;
	while (!found && fgets(line, sizeof(line), f))
		found = strstr(line, "/usr/lib/libretro/") && strstr(line, "_libretro.so") &&
			!strstr(line, "aarkos_launcher");
	fclose(f);
	return found;
}

/*
 * The game: RetroArch (the frontend: it is the whole user interface) with
 * a core loaded. Returns how many such processes were found.
 */
static int find_game(pid_t *game, int max)
{
	int i, n = 0;

	for (i = 0; i < npaused && n < max; i++)
		if (proc_is(paused[i], "retroarch") && core_loaded(paused[i]))
			game[n++] = paused[i];
	return n;
}

/* Quit the game but not RetroArch: CLOSE_CONTENT on its stdin command
 * interface (stdin_cmd_enable; the frontend connects RetroArch's stdin to
 * this FIFO), RetroArch goes back to its menu. If that cannot be sent,
 * SIGTERM: RetroArch quits and the frontend starts it again. */
#define RA_CMD	"/run/r36s/retroarch.cmd"
static void quit_game(pid_t *game, int n)
{
	static const char cmd[] = "CLOSE_CONTENT\n";
	int fd = open(RA_CMD, O_WRONLY | O_NONBLOCK), i;

	if (fd >= 0 && write(fd, cmd, sizeof(cmd) - 1) == (ssize_t)(sizeof(cmd) - 1)) {
		close(fd);
		return;
	}
	if (fd >= 0)
		close(fd);
	logmsg("%s: cannot send CLOSE_CONTENT, stopping RetroArch", RA_CMD);
	for (i = 0; i < n; i++)
		kill(game[i], SIGTERM);
}

/* --- r36s-settings ---------------------------------------------------------- */

/* Run r36s-settings with up to 3 arguments; its output goes to <out> */
static int settings(char *out, size_t len, const char *a, const char *b, const char *c)
{
	int fd[2], status;
	size_t got = 0;
	ssize_t r;
	pid_t pid;

	if (out && len)
		out[0] = 0;
	if (pipe(fd) < 0)
		return -1;
	pid = fork();
	if (pid < 0) {
		close(fd[0]);
		close(fd[1]);
		return -1;
	}
	if (pid == 0) {
		dup2(fd[1], 1);
		close(fd[0]);
		close(fd[1]);
		execl(SETTINGS, SETTINGS, a, b, c, (char *)NULL);
		_exit(127);
	}
	close(fd[1]);
	while (out && got + 1 < len && (r = read(fd[0], out + got, len - 1 - got)) > 0)
		got += r;
	if (out && len)
		out[got] = 0;
	close(fd[0]);
	waitpid(pid, &status, 0);
	return WIFEXITED(status) ? WEXITSTATUS(status) : -1;
}

static int settings_step(const char *key, int delta)
{
	char out[32], arg[16];

	snprintf(arg, sizeof(arg), "%+d", delta);
	if (settings(out, sizeof(out), "step", key, arg))
		return -1;
	return atoi(out);
}

/* Run a command and do not wait for it (power off, restart) */
static void spawn(const char *cmd)
{
	if (fork() == 0) {
		setsid();
		execl("/bin/sh", "sh", "-c", cmd, (char *)NULL);
		_exit(127);
	}
}

/* --- system status ---------------------------------------------------------- */

static int read_int(const char *path, int def)
{
	char buf[32];
	int fd = open(path, O_RDONLY), n;

	if (fd < 0)
		return def;
	n = read(fd, buf, sizeof(buf) - 1);
	close(fd);
	if (n <= 0)
		return def;
	buf[n] = 0;
	return atoi(buf);
}

static int read_str(const char *path, char *buf, size_t len)
{
	int fd = open(path, O_RDONLY), n;

	buf[0] = 0;
	if (fd < 0)
		return -1;
	n = read(fd, buf, len - 1);
	close(fd);
	if (n <= 0)
		return -1;
	while (n > 0 && (buf[n - 1] == '\n' || buf[n - 1] == ' '))
		n--;
	buf[n] = 0;
	return 0;
}

/* Battery: percent (-1 = none), charging */
static int battery(int *charging)
{
	DIR *d = opendir("/sys/class/power_supply");
	struct dirent *e;
	int pct = -1;

	*charging = 0;
	if (!d)
		return -1;
	while ((e = readdir(d))) {
		char path[300], buf[32];

		if (e->d_name[0] == '.')
			continue;
		snprintf(path, sizeof(path), "/sys/class/power_supply/%s/type", e->d_name);
		if (read_str(path, buf, sizeof(buf)) || strcmp(buf, "Battery"))
			continue;
		snprintf(path, sizeof(path), "/sys/class/power_supply/%s/capacity", e->d_name);
		pct = read_int(path, -1);
		snprintf(path, sizeof(path), "/sys/class/power_supply/%s/status", e->d_name);
		if (!read_str(path, buf, sizeof(buf)))
			*charging = !strcmp(buf, "Charging") || !strcmp(buf, "Full");
		break;
	}
	closedir(d);
	return pct;
}

/* "RAM 312/981 MB  zram 40 MB  52 C" */
static void status_line(char *buf, size_t len)
{
	long total = 0, avail = 0;
	char line[128];
	FILE *f = fopen("/proc/meminfo", "r");
	int n, temp;

	if (f) {
		while (fgets(line, sizeof(line), f)) {
			sscanf(line, "MemTotal: %ld", &total);
			sscanf(line, "MemAvailable: %ld", &avail);
		}
		fclose(f);
	}
	n = snprintf(buf, len, "RAM %ld/%ld MB", (total - avail) / 1024, total / 1024);
	/* mm_stat: orig_data_size compr_data_size mem_used_total ... */
	f = fopen("/sys/block/zram0/mm_stat", "r");
	if (f) {
		long orig = 0, compr = 0, used = 0;

		if (fscanf(f, "%ld %ld %ld", &orig, &compr, &used) == 3 && n < (int)len)
			n += snprintf(buf + n, len - n, "   zram %ld MB", used >> 20);
		fclose(f);
	}
	temp = read_int("/sys/class/thermal/thermal_zone0/temp", -1);
	if (temp > 0 && n < (int)len)
		snprintf(buf + n, len - n, "   CPU %d C", temp / 1000);
}

/* --- drawing ----------------------------------------------------------------- */

/* The menu is drawn on an XRGB8888 canvas, then copied to the screen */
struct canvas {
	uint32_t *px;
	int w, h;
};

static uint32_t blend(uint32_t dst, uint32_t src, int a)
{
	uint32_t rb = ((src & 0xff00ff) * a + (dst & 0xff00ff) * (255 - a)) >> 8;
	uint32_t g = ((src & 0x00ff00) * a + (dst & 0x00ff00) * (255 - a)) >> 8;

	return (rb & 0xff00ff) | (g & 0x00ff00);
}

static void fill(struct canvas *c, int x0, int y0, int w, int h, uint32_t col)
{
	int x, y;

	for (y = y0 < 0 ? 0 : y0; y < y0 + h && y < c->h; y++)
		for (x = x0 < 0 ? 0 : x0; x < x0 + w && x < c->w; x++)
			c->px[y * c->w + x] = col;
}

/* Rectangle with corners of radius r, anti-aliased */
static void rrect(struct canvas *c, int x0, int y0, int w, int h, int r, uint32_t col)
{
	int x, y;

	for (y = 0; y < h; y++) {
		if (y0 + y < 0 || y0 + y >= c->h)
			continue;
		for (x = 0; x < w; x++) {
			int dx = x < r ? r - x : x >= w - r ? x - (w - r - 1) : 0;
			int dy = y < r ? r - y : y >= h - r ? y - (h - r - 1) : 0;
			uint32_t *p;
			int a = 255;

			if (x0 + x < 0 || x0 + x >= c->w)
				continue;
			if (dx && dy) {
				/* edge coverage from the squared distance to the corner centre */
				int d2 = dx * dx + dy * dy, rr = r * r;

				if (d2 > rr + r)
					continue;
				if (d2 > rr - r)
					a = 255 * (rr + r - d2) / (2 * r);
			}
			p = &c->px[(y0 + y) * c->w + x0 + x];
			*p = a == 255 ? col : blend(*p, col, a);
		}
	}
}

static int text_width(const struct font *f, const char *s)
{
	int w = 0;

	for (; *s; s++)
		if (*s >= FONT_FIRST && *s <= FONT_LAST)
			w += f->g[*s - FONT_FIRST].adv;
	return w;
}

/* Draw <s> with its top-left corner at x,y; returns the pen position */
static int text(struct canvas *c, const struct font *f, int x, int y, uint32_t col, const char *s)
{
	for (; *s; s++) {
		const struct glyph *g;
		int gx, gy;

		if (*s < FONT_FIRST || *s > FONT_LAST)
			continue;
		g = &f->g[*s - FONT_FIRST];
		for (gy = 0; gy < f->height; gy++) {
			int py = y + gy;

			if (py < 0 || py >= c->h)
				continue;
			for (gx = 0; gx < g->w; gx++) {
				int px = x + g->xoff + gx;
				int a = font_alpha[g->off + gy * g->w + gx];

				if (a && px >= 0 && px < c->w)
					c->px[py * c->w + px] = blend(c->px[py * c->w + px], col, a);
			}
		}
		x += g->adv;
	}
	return x;
}

static void text_right(struct canvas *c, const struct font *f, int x1, int y, uint32_t col, const char *s)
{
	text(c, f, x1 - text_width(f, s), y, col, s);
}

static void text_centre(struct canvas *c, const struct font *f, int cx, int y, uint32_t col, const char *s)
{
	text(c, f, cx - text_width(f, s) / 2, y, col, s);
}

/* --- menu ---------------------------------------------------------------- */

enum item {
	I_RESUME, I_VOLUME, I_BRIGHTNESS, I_PROFILE, I_SCREENSHOT, I_QUIT_GAME,
	I_SLEEP, I_RESTART, I_POWEROFF, I_RECOVERY, I_COUNT
};

static const char *const labels[I_COUNT] = {
	"Resume", "Volume", "Brightness", "Performance", "Screenshot", "Quit game",
	"Sleep", "Restart", "Power off", "Reboot to recovery",
};

static const char *const profiles[] = { "powersave", "balanced", "performance" };
static const char *const profile_names[] = { "Power saving", "Balanced", "Performance" };

struct menu {
	int items[I_COUNT], n, sel;
	int volume, brightness, profile;
	int confirm;			/* item waiting for a second A, or -1 */
	char note[96];			/* message in the footer */
	uint32_t note_col;
};

static void menu_load(struct menu *m, int game)
{
	char out[256], *l;
	int i;

	m->n = 0;
	for (i = 0; i < I_COUNT; i++)
		if (i != I_QUIT_GAME || game)
			m->items[m->n++] = i;
	m->sel = 0;
	m->confirm = -1;
	m->note[0] = 0;
	m->volume = m->brightness = -1;
	m->profile = 1;
	settings(out, sizeof(out), "list", NULL, NULL);
	for (l = strtok(out, "\n"); l; l = strtok(NULL, "\n")) {
		if (!strncmp(l, "volume=", 7))
			m->volume = atoi(l + 7);
		else if (!strncmp(l, "brightness=", 11))
			m->brightness = atoi(l + 11);
		else if (!strncmp(l, "profile=", 8))
			for (i = 0; i < 3; i++)
				if (!strcmp(l + 8, profiles[i]))
					m->profile = i;
	}
}

static void slider(struct canvas *c, int x, int y, int w, int pct)
{
	char buf[8];

	rrect(c, x, y + 9, w, 8, 4, C_TRACK);
	if (pct > 0)
		rrect(c, x, y + 9, w * (pct > 100 ? 100 : pct) / 100, 8, 4, C_ACCENT);
	snprintf(buf, sizeof(buf), pct < 0 ? "--" : "%d%%", pct);
	text_right(c, &font_item, x + w + 62, y, C_TEXT, buf);
}

static void menu_draw(struct canvas *c, const struct canvas *bg, const struct menu *m)
{
	const int pw = 480, row = 31;
	int ph = 58 + m->n * row + 56;
	int px = (c->w - pw) / 2, py = (c->h - ph) / 2, i, x, y, chg, pct;
	char buf[128];
	time_t now = time(NULL);
	struct tm tm;

	memcpy(c->px, bg->px, (size_t)c->w * c->h * 4);

	rrect(c, px - 1, py - 1, pw + 2, ph + 2, 13, C_BORDER);
	rrect(c, px, py, pw, ph, 12, C_PANEL);

	/* header: title, battery, clock */
	text(c, &font_title, px + 20, py + 14, C_TEXT, "System");
	localtime_r(&now, &tm);
	strftime(buf, sizeof(buf), "%H:%M", &tm);
	x = px + pw - 20;
	text_right(c, &font_item, x, py + 17, C_TEXT, buf);
	x -= text_width(&font_item, buf) + 20;
	pct = battery(&chg);
	if (pct >= 0) {
		int bx;

		snprintf(buf, sizeof(buf), "%d%%", pct);
		text_right(c, &font_item, x, py + 17, pct <= 15 && !chg ? C_BAD : C_TEXT, buf);
		/* battery icon */
		bx = x - text_width(&font_item, buf) - 38;
		rrect(c, bx, py + 21, 28, 15, 3, C_DIM);
		rrect(c, bx + 2, py + 23, 24, 11, 2, C_PANEL);
		fill(c, bx + 28, py + 25, 3, 7, C_DIM);
		if (pct > 0)
			fill(c, bx + 3, py + 24, 22 * (pct > 100 ? 100 : pct) / 100, 9,
			     chg ? C_ACCENT : pct <= 15 ? C_BAD : C_TEXT);
	}
	fill(c, px + 16, py + 50, pw - 32, 1, C_BORDER);

	/* items */
	y = py + 58;
	for (i = 0; i < m->n; i++, y += row) {
		int it = m->items[i];
		const char *label = labels[it];
		uint32_t col = C_TEXT;

		if (i == m->sel)
			rrect(c, px + 10, y, pw - 20, row - 2, 7, C_SEL);
		if (i == m->sel && m->confirm == it) {
			snprintf(buf, sizeof(buf), "%s? Press A again", labels[it]);
			label = buf;
			col = C_WARN;
		}
		text(c, &font_item, px + 24, y + 3, col, label);
		switch (it) {
		case I_VOLUME:
			slider(c, px + pw - 262, y + 2, 170, m->volume);
			break;
		case I_BRIGHTNESS:
			slider(c, px + pw - 262, y + 2, 170, m->brightness);
			break;
		case I_PROFILE: {
			char v[48];

			snprintf(v, sizeof(v), "<  %s  >", profile_names[m->profile]);
			text_right(c, &font_item, px + pw - 30, y + 3,
				   i == m->sel ? C_TEXT : C_DIM, v);
			break;
		}
		}
		if (i == m->sel)
			fill(c, px + 10, y + 6, 3, row - 14, C_ACCENT);
	}

	/* footer: status or message, buttons */
	fill(c, px + 16, py + ph - 52, pw - 32, 1, C_BORDER);
	if (m->note[0]) {
		text_centre(c, &font_small, px + pw / 2, py + ph - 45, m->note_col, m->note);
	} else {
		status_line(buf, sizeof(buf));
		text_centre(c, &font_small, px + pw / 2, py + ph - 45, C_DIM, buf);
	}
	text_centre(c, &font_small, px + pw / 2, py + ph - 25, C_DIM,
		    "A: select    B / FN: close    Left / Right: change");
}

/* --- screen ------------------------------------------------------------------ */

struct screen {
	int fd, dmabuf;
	uint32_t handle, fmt;
	uint8_t *base, *map;		/* mapping, first pixel */
	size_t size;
	int w, h, pitch, x, y;		/* visible area inside the framebuffer */
	struct canvas orig, bg, draw;	/* screen as it was, dimmed, menu */
};

static int drm_screen(struct screen *s, int card)
{
	struct drm_mode_card_res res = { 0 };
	uint32_t crtcs[8];
	char path[32];
	unsigned int i;

	snprintf(path, sizeof(path), "/dev/dri/card%d", card);
	s->fd = open(path, O_RDWR | O_CLOEXEC);
	if (s->fd < 0)
		return -1;
	if (ioctl(s->fd, DRM_IOCTL_MODE_GETRESOURCES, &res) < 0 || !res.count_crtcs)
		goto fail;
	if (res.count_crtcs > 8)
		res.count_crtcs = 8;
	res.crtc_id_ptr = (uintptr_t)crtcs;
	res.count_fbs = res.count_connectors = res.count_encoders = 0;
	if (ioctl(s->fd, DRM_IOCTL_MODE_GETRESOURCES, &res) < 0)
		goto fail;

	for (i = 0; i < res.count_crtcs; i++) {
		struct drm_mode_crtc crtc = { .crtc_id = crtcs[i] };
		struct drm_mode_fb_cmd2 fb = { 0 };
		struct drm_mode_map_dumb map = { 0 };

		if (ioctl(s->fd, DRM_IOCTL_MODE_GETCRTC, &crtc) < 0 || !crtc.fb_id || !crtc.mode_valid)
			continue;
		fb.fb_id = crtc.fb_id;
		if (ioctl(s->fd, DRM_IOCTL_MODE_GETFB2, &fb) < 0 || !fb.handles[0]) {
			logmsg("GETFB2: %s", strerror(errno));
			continue;
		}
		if ((fb.flags & DRM_MODE_FB_MODIFIERS) && fb.modifier[0] != DRM_FORMAT_MOD_LINEAR) {
			logmsg("framebuffer modifier %llx not supported",
			       (unsigned long long)fb.modifier[0]);
			goto fail_handle;
		}
		switch (fb.pixel_format) {
		case DRM_FORMAT_XRGB8888: case DRM_FORMAT_ARGB8888:
		case DRM_FORMAT_XBGR8888: case DRM_FORMAT_ABGR8888:
		case DRM_FORMAT_RGB565:
			break;
		default:
			logmsg("framebuffer format %.4s not supported", (char *)&fb.pixel_format);
			goto fail_handle;
		}
		s->handle = fb.handles[0];
		s->fmt = fb.pixel_format;
		s->pitch = fb.pitches[0];
		s->size = (size_t)fb.pitches[0] * fb.height + fb.offsets[0];
		s->w = crtc.mode.hdisplay;
		s->h = crtc.mode.vdisplay;
		s->x = crtc.x;
		s->y = crtc.y;
		if (s->x + s->w > (int)fb.width)
			s->w = fb.width - s->x;
		if (s->y + s->h > (int)fb.height)
			s->h = fb.height - s->y;

		/* buffers made by KMS (dumb: Mesa's scanout buffers, fbdev)... */
		s->dmabuf = -1;
		s->base = MAP_FAILED;
		map.handle = s->handle;
		if (ioctl(s->fd, DRM_IOCTL_MODE_MAP_DUMB, &map) == 0)
			s->base = mmap(NULL, s->size, PROT_READ | PROT_WRITE, MAP_SHARED, s->fd, map.offset);
		/* ...or imported from elsewhere: through a dma-buf */
		if (s->base == MAP_FAILED) {
			struct drm_prime_handle prime = { .handle = s->handle, .flags = DRM_RDWR | DRM_CLOEXEC };

			if (ioctl(s->fd, DRM_IOCTL_PRIME_HANDLE_TO_FD, &prime) == 0) {
				s->dmabuf = prime.fd;
				s->base = mmap(NULL, s->size, PROT_READ | PROT_WRITE, MAP_SHARED, s->dmabuf, 0);
			}
		}
		if (s->base == MAP_FAILED) {
			logmsg("cannot map the framebuffer: %s", strerror(errno));
			s->base = NULL;
			if (s->dmabuf >= 0)
				close(s->dmabuf);
			s->dmabuf = -1;
			goto fail_handle;
		}
		s->map = s->base + fb.offsets[0];
		return 0;
fail_handle:
		{
			struct drm_gem_close gc = { .handle = fb.handles[0] };

			ioctl(s->fd, DRM_IOCTL_GEM_CLOSE, &gc);
		}
		break;
	}
fail:
	close(s->fd);
	s->fd = -1;
	s->handle = 0;
	return -1;
}

static void dmabuf_sync(struct screen *s, uint64_t flags)
{
	struct dma_buf_sync sync = { .flags = flags };

	if (s->dmabuf >= 0)
		ioctl(s->dmabuf, DMA_BUF_IOCTL_SYNC, &sync);
}

/* screen -> XRGB8888 canvas */
static void screen_read(struct screen *s, struct canvas *c)
{
	int x, y;

	dmabuf_sync(s, DMA_BUF_SYNC_START | DMA_BUF_SYNC_READ);
	for (y = 0; y < c->h; y++) {
		const uint8_t *row = s->map + (size_t)(s->y + y) * s->pitch;
		uint32_t *d = c->px + (size_t)y * c->w;

		if (s->fmt == DRM_FORMAT_RGB565) {
			const uint16_t *p = (const uint16_t *)row + s->x;

			for (x = 0; x < c->w; x++) {
				uint32_t v = p[x];
				uint32_t r = (v >> 11) & 31, g = (v >> 5) & 63, b = v & 31;

				d[x] = ((r << 19 | r << 14) & 0xff0000) | ((g << 10 | g << 4) & 0xff00) |
				       (b << 3 | b >> 2);
			}
		} else {
			const uint32_t *p = (const uint32_t *)row + s->x;

			memcpy(d, p, (size_t)c->w * 4);
			if (s->fmt == DRM_FORMAT_XBGR8888 || s->fmt == DRM_FORMAT_ABGR8888)
				for (x = 0; x < c->w; x++)
					d[x] = (d[x] & 0xff00) | (d[x] & 0xff) << 16 | (d[x] >> 16 & 0xff);
		}
	}
	dmabuf_sync(s, DMA_BUF_SYNC_END | DMA_BUF_SYNC_READ);
}

/* XRGB8888 canvas -> screen */
static void screen_write(struct screen *s, const struct canvas *c)
{
	int x, y;

	dmabuf_sync(s, DMA_BUF_SYNC_START | DMA_BUF_SYNC_WRITE);
	for (y = 0; y < c->h; y++) {
		uint8_t *row = s->map + (size_t)(s->y + y) * s->pitch;
		const uint32_t *p = c->px + (size_t)y * c->w;

		if (s->fmt == DRM_FORMAT_RGB565) {
			uint16_t *d = (uint16_t *)row + s->x;

			for (x = 0; x < c->w; x++)
				d[x] = (p[x] >> 8 & 0xf800) | (p[x] >> 5 & 0x07e0) | (p[x] >> 3 & 0x1f);
		} else if (s->fmt == DRM_FORMAT_XBGR8888 || s->fmt == DRM_FORMAT_ABGR8888) {
			uint32_t *d = (uint32_t *)row + s->x;

			for (x = 0; x < c->w; x++)
				d[x] = 0xff000000 | (p[x] & 0xff00) | (p[x] & 0xff) << 16 | (p[x] >> 16 & 0xff);
		} else {
			uint32_t *d = (uint32_t *)row + s->x;

			for (x = 0; x < c->w; x++)
				d[x] = 0xff000000 | p[x];
		}
	}
	dmabuf_sync(s, DMA_BUF_SYNC_END | DMA_BUF_SYNC_WRITE);
}

static int canvas_alloc(struct canvas *c, int w, int h)
{
	c->w = w;
	c->h = h;
	c->px = malloc((size_t)w * h * 4);
	return c->px ? 0 : -1;
}

/* The saved screen, darkened: the menu's background */
static void dim(struct canvas *dst, const struct canvas *src)
{
	size_t i, n = (size_t)src->w * src->h;

	for (i = 0; i < n; i++)
		dst->px[i] = (src->px[i] >> 2) & 0x3f3f3f;
}

static int screen_open(struct screen *s)
{
	int card;

	memset(s, 0, sizeof(*s));
	s->fd = s->dmabuf = -1;
	for (card = 0; card < 4; card++)
		if (drm_screen(s, card) == 0)
			break;
	if (card == 4)
		return -1;
	if (canvas_alloc(&s->orig, s->w, s->h) || canvas_alloc(&s->bg, s->w, s->h) ||
	    canvas_alloc(&s->draw, s->w, s->h))
		return -1;
	screen_read(s, &s->orig);
	dim(&s->bg, &s->orig);
	return 0;
}

static void screen_close(struct screen *s, int restore)
{
	struct drm_gem_close gc = { .handle = s->handle };

	if (s->base) {
		if (restore && s->orig.px)
			screen_write(s, &s->orig);
		munmap(s->base, s->size);
	}
	free(s->orig.px);
	free(s->bg.px);
	free(s->draw.px);
	if (s->dmabuf >= 0)
		close(s->dmabuf);
	if (s->handle && s->fd >= 0)
		ioctl(s->fd, DRM_IOCTL_GEM_CLOSE, &gc);
	if (s->fd >= 0)
		close(s->fd);
	memset(s, 0, sizeof(*s));
	s->fd = s->dmabuf = -1;
}

/* --- screenshot (BMP, 24 bit) -------------------------------------------- */

static int screenshot(const struct canvas *c, char *name, size_t len)
{
	char path[256];
	uint8_t hdr[54] = { 'B', 'M' }, *row;
	int rowlen = (c->w * 3 + 3) & ~3, x, y;
	uint32_t size = 54 + rowlen * c->h;
	time_t now = time(NULL);
	struct tm tm;
	FILE *f;

	mkdir(SHOT_DIR, 0755);
	localtime_r(&now, &tm);
	strftime(name, len, "%Y%m%d-%H%M%S.bmp", &tm);
	snprintf(path, sizeof(path), SHOT_DIR "/%s", name);
	f = fopen(path, "wb");
	if (!f)
		return -1;
	#define LE32(o, v) do { hdr[o] = (v); hdr[o + 1] = (v) >> 8; hdr[o + 2] = (v) >> 16; hdr[o + 3] = (v) >> 24; } while (0)
	LE32(2, size);
	LE32(10, 54);
	LE32(14, 40);
	LE32(18, c->w);
	LE32(22, c->h);		/* bottom-up rows */
	hdr[26] = 1;
	hdr[28] = 24;
	LE32(34, rowlen * c->h);
	fwrite(hdr, 1, sizeof(hdr), f);
	row = calloc(1, rowlen);
	for (y = c->h - 1; row && y >= 0; y--) {
		for (x = 0; x < c->w; x++) {
			uint32_t p = c->px[y * c->w + x];

			row[x * 3] = p;
			row[x * 3 + 1] = p >> 8;
			row[x * 3 + 2] = p >> 16;
		}
		fwrite(row, 1, rowlen, f);
	}
	free(row);
	if (fclose(f) || !row)
		return -1;
	sync();
	return 0;
}

/* --- input ------------------------------------------------------------------- */

/* The input device called <want>, or -1 */
static int open_input(const char *want)
{
	DIR *d = opendir("/dev/input");
	struct dirent *e;
	int fd = -1;

	if (!d)
		return -1;
	while ((e = readdir(d))) {
		char path[300], name[256] = "";

		if (strncmp(e->d_name, "event", 5))
			continue;
		snprintf(path, sizeof(path), "/dev/input/%s", e->d_name);
		fd = open(path, O_RDONLY | O_NONBLOCK | O_CLOEXEC);
		if (fd < 0)
			continue;
		if (ioctl(fd, EVIOCGNAME(sizeof(name)), name) >= 0 && !strcmp(name, want))
			break;
		close(fd);
		fd = -1;
	}
	closedir(d);
	return fd;
}

/* Wait (up to 3 s) until no button is held, so that releasing the grab
 * does not hand a half press to the program behind */
static void wait_released(int fd)
{
	int i, j;

	for (i = 0; i < 300; i++) {
		unsigned long keys[KEY_CNT / BITS_PER_LONG + 1] = { 0 };
		struct input_event ev;
		int held = 0;

		while (read(fd, &ev, sizeof(ev)) == sizeof(ev))
			;
		if (ioctl(fd, EVIOCGKEY(sizeof(keys)), keys) < 0)
			return;
		for (j = 0; j < (int)(sizeof(keys) / sizeof(keys[0])); j++)
			held |= keys[j] != 0;
		if (!held)
			return;
		usleep(10000);
	}
}

/* Key repeat for d-pad and volume keys (the gamepad has none of its own) */
#define REPEAT_DELAY	400
#define REPEAT_RATE	90

static long now_ms(void)
{
	struct timespec ts;

	clock_gettime(CLOCK_MONOTONIC, &ts);
	return ts.tv_sec * 1000 + ts.tv_nsec / 1000000;
}

static int repeats(int code)
{
	return code == BTN_DPAD_UP || code == BTN_DPAD_DOWN || code == BTN_DPAD_LEFT ||
	       code == BTN_DPAD_RIGHT || code == KEY_VOLUMEUP || code == KEY_VOLUMEDOWN;
}

/*
 * fd[0]: the gamepad (all buttons, FN included; grabbed while the menu is
 * open). fd[1]: the volume keys, a device of their own ("adc-keys": a
 * resistor ladder on the SARADC), -1 if missing.
 */
struct keys {
	int fd[2];
	int held, fn, fn_used;
	long next;			/* time of the next repeat of <held> */
};

/*
 * Next key press (or repeat) from the gamepad or the volume keys, within
 * <timeout_ms> (-1 = forever). Returns the code, 0 on timeout, -1 if a
 * device is gone. FN releases are reported as -BTN_MODE.
 */
static int next_key(struct keys *k, int timeout_ms)
{
	long deadline = timeout_ms < 0 ? -1 : now_ms() + timeout_ms;

	for (;;) {
		struct pollfd pfd[2] = {
			{ .fd = k->fd[0], .events = POLLIN },
			{ .fd = k->fd[1], .events = POLLIN },	/* ignored if -1 */
		};
		struct input_event ev;
		long t = now_ms(), wait = deadline < 0 ? -1 : deadline - t;
		ssize_t r;
		int i;

		if (k->held && (wait < 0 || k->next - t < wait))
			wait = k->next - t;
		if (wait < 0 && (deadline >= 0 || k->held))
			wait = 0;
		if (quit)
			return 0;
		if (poll(pfd, 2, wait) < 0 && errno != EINTR)
			return -1;
		if (quit)
			return 0;
		for (i = 0; i < 2; i++) {
			if (k->fd[i] < 0)
				continue;
			while ((r = read(k->fd[i], &ev, sizeof(ev))) == sizeof(ev)) {
				if (ev.type != EV_KEY)
					continue;
				if (ev.code == BTN_MODE) {
					k->fn = ev.value != 0;
					if (ev.value == 1) {
						k->fn_used = 0;
						continue;
					}
					if (ev.value == 0)
						return -BTN_MODE;
					continue;
				}
				if (ev.value == 1) {
					if (k->fn)
						k->fn_used = 1;
					k->held = repeats(ev.code) ? ev.code : 0;
					k->next = now_ms() + REPEAT_DELAY;
					return ev.code;
				}
				if (ev.value == 0 && ev.code == k->held)
					k->held = 0;
			}
			if (r < 0 && errno == ENODEV)
				return -1;
		}
		t = now_ms();
		if (k->held && t >= k->next) {
			k->next = t + REPEAT_RATE;
			return k->held;
		}
		if (deadline >= 0 && t >= deadline)
			return 0;
	}
}

/* --- the menu session ---------------------------------------------------- */

static void note(struct menu *m, uint32_t col, const char *fmt, ...)
{
	va_list ap;

	va_start(ap, fmt);
	vsnprintf(m->note, sizeof(m->note), fmt, ap);
	va_end(ap);
	m->note_col = col;
}

/* Same helper as the power key: it keeps the waking press from suspending again */
static void suspend_now(void)
{
	pid_t pid = fork();

	if (pid == 0) {
		execl(SUSPEND, SUSPEND, (char *)NULL);
		_exit(127);
	}
	if (pid > 0)
		waitpid(pid, NULL, 0);
}

static void run_menu(struct keys *k)
{
	struct screen s;
	struct menu m;
	pid_t game[16];
	int gfd = k->fd[0], ngame, key, done = 0, quit_game_now = 0;
	const char *after = NULL;	/* command to run once the menu is closed */

	pause_tty1();
	if (screen_open(&s)) {
		logmsg("no screen to draw on");
		screen_close(&s, 0);
		resume_tty1();
		return;
	}
	ioctl(gfd, EVIOCGRAB, 1);
	ngame = find_game(game, 16);
	menu_load(&m, ngame);
	logmsg("menu open (%d paused, %d game)", npaused, ngame);

	while (!done && !quit) {
		int it = m.items[m.sel];

		menu_draw(&s.draw, &s.bg, &m);
		screen_write(&s, &s.draw);
		/* refresh the clock and the status line now and then */
		key = next_key(k, 5000);
		if (key < 0 && key != -BTN_MODE)
			break;
		if (key == 0)
			continue;
		if (key != BTN_EAST && key != -BTN_MODE)
			m.confirm = -1;
		if (key != 0)
			m.note[0] = 0;
		switch (key) {
		case -BTN_MODE:		/* FN alone, not used with VOLUME */
			done = !k->fn_used;
			break;
		case BTN_SOUTH:		/* B */
		case BTN_START:
			done = 1;
			break;
		case BTN_DPAD_UP:
			m.sel = (m.sel + m.n - 1) % m.n;
			break;
		case BTN_DPAD_DOWN:
			m.sel = (m.sel + 1) % m.n;
			break;
		case KEY_VOLUMEUP:
		case KEY_VOLUMEDOWN:
			if (k->fn)
				m.brightness = settings_step("brightness", key == KEY_VOLUMEUP ? STEP : -STEP);
			else
				m.volume = settings_step("volume", key == KEY_VOLUMEUP ? STEP : -STEP);
			break;
		case BTN_DPAD_LEFT:
		case BTN_DPAD_RIGHT: {
			int d = key == BTN_DPAD_RIGHT ? 1 : -1;

			if (it == I_VOLUME)
				m.volume = settings_step("volume", d * STEP);
			else if (it == I_BRIGHTNESS)
				m.brightness = settings_step("brightness", d * STEP);
			else if (it == I_PROFILE) {
				int p = m.profile + d;

				if (p >= 0 && p < 3 && !settings(NULL, 0, "set", "profile", profiles[p]))
					m.profile = p;
			}
			break;
		}
		case BTN_EAST:		/* A */
			switch (it) {
			case I_RESUME:
				done = 1;
				break;
			case I_SCREENSHOT: {
				char name[64];

				if (screenshot(&s.orig, name, sizeof(name)) == 0)
					note(&m, C_ACCENT, "Saved screenshots/%s", name);
				else
					note(&m, C_BAD, "Screenshot failed (is the games card mounted?)");
				break;
			}
			case I_SLEEP:
				suspend_now();
				break;
			case I_QUIT_GAME:
			case I_RESTART:
			case I_POWEROFF:
			case I_RECOVERY:
				if (m.confirm != it) {
					m.confirm = it;
					break;
				}
				if (it == I_QUIT_GAME) {
					quit_game_now = 1;
				} else if (it == I_RESTART) {
					after = "reboot";
				} else if (it == I_POWEROFF) {
					after = "poweroff";
				} else {
					after = "touch /boot/recovery && sync && reboot";
				}
				done = 1;
				break;
			}
			break;
		}
	}

	/* the game sees the screen as it left it, then continues (or quits) */
	wait_released(gfd);
	ioctl(gfd, EVIOCGRAB, 0);
	screen_close(&s, 1);
	resume_tty1();
	if (quit_game_now)
		quit_game(game, ngame);
	logmsg("menu closed%s%s", after ? ": " : "", after ? after : "");
	if (after)
		spawn(after);
}

/* --- preview ----------------------------------------------------------------- */

static int preview(const char *path)
{
	struct canvas bg, draw;
	struct menu m;
	int x, y;
	FILE *f;

	if (canvas_alloc(&bg, 640, 480) || canvas_alloc(&draw, 640, 480))
		return 1;
	for (y = 0; y < 480; y++)
		for (x = 0; x < 640; x++)
			bg.px[y * 640 + x] = ((x / 40 + y / 40) & 1) ? 0x406080 : 0xc08040;
	dim(&bg, &bg);
	memset(&m, 0, sizeof(m));
	for (m.n = 0; m.n < I_COUNT; m.n++)
		m.items[m.n] = m.n;
	m.sel = 1;
	m.volume = 60;
	m.brightness = 80;
	m.profile = 1;
	m.confirm = -1;
	menu_draw(&draw, &bg, &m);
	f = fopen(path, "wb");
	if (!f)
		return 1;
	fprintf(f, "P6\n640 480\n255\n");
	for (x = 0; x < 640 * 480; x++) {
		uint8_t rgb[3] = { draw.px[x] >> 16, draw.px[x] >> 8, draw.px[x] };

		fwrite(rgb, 1, 3, f);
	}
	return fclose(f) ? 1 : 0;
}

/* --------------------------------------------------------------------------- */

static void on_signal(int sig)
{
	(void)sig;
	quit = 1;
}

int main(int argc, char **argv)
{
	struct sigaction sa = { .sa_handler = on_signal };
	struct keys k = { .fd = { -1, -1 } };

	if (argc == 3 && !strcmp(argv[1], "--preview"))
		return preview(argv[2]);

	openlog("r36s-sysmenu", 0, LOG_DAEMON);
	sigaction(SIGTERM, &sa, NULL);
	sigaction(SIGINT, &sa, NULL);
	signal(SIGCHLD, SIG_DFL);

	while (!quit) {
		int key;

		/* reap the commands started by spawn() */
		while (waitpid(-1, NULL, WNOHANG) > 0)
			;
		if (k.fd[0] < 0) {
			k.fd[0] = open_input(GAMEPAD);
			if (k.fd[0] < 0) {
				sleep(1);
				continue;
			}
			k.fd[1] = open_input(VOLKEYS);
			k.held = k.fn = k.fn_used = 0;
			logmsg("listening to \"%s\"%s", GAMEPAD,
			       k.fd[1] >= 0 ? " and \"" VOLKEYS "\"" : ", no volume keys");
		}
		key = next_key(&k, 1000);
		if (key == -1) {	/* device gone (r36s-gamepad restarted) */
			close(k.fd[0]);
			if (k.fd[1] >= 0)
				close(k.fd[1]);
			k.fd[0] = k.fd[1] = -1;
			continue;
		}
		if (key == -BTN_MODE) {
			if (!k.fn_used)
				run_menu(&k);
			k.fn = k.fn_used = 0;
		} else if (key == KEY_VOLUMEUP || key == KEY_VOLUMEDOWN) {
			int d = key == KEY_VOLUMEUP ? STEP : -STEP;

			settings_step(k.fn ? "brightness" : "volume", d);
		}
	}
	return 0;
}
