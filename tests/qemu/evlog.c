// SPDX-License-Identifier: GPL-3.0-or-later
/*
 * test: log the key events an ordinary reader of an input device gets (a
 * game, Home), to see which presses the system menu swallowed (it grabs
 * the device with EVIOCGRAB while the screen is off).
 *
 *   evlog <device name> <file>
 *
 * Appends "<ms> <code> <value>" to <file> for every EV_KEY event (value 1
 * press, 0 release, 2 repeat); ms is CLOCK_BOOTTIME, the clock of
 * /proc/uptime. Exits 1 when no /dev/input/event* has that name.
 */
#include <dirent.h>
#include <fcntl.h>
#include <linux/input.h>
#include <stdio.h>
#include <string.h>
#include <sys/ioctl.h>
#include <time.h>
#include <unistd.h>

int main(int argc, char **argv)
{
	struct dirent *e;
	DIR *d = opendir("/dev/input");
	int fd = -1;
	FILE *out;

	if (argc != 3) { fprintf(stderr, "usage: evlog <device name> <file>\n"); return 2; }
	while (d && (e = readdir(d)) && fd < 0) {
		char path[300], name[256] = "";
		if (strncmp(e->d_name, "event", 5)) continue;
		snprintf(path, sizeof(path), "/dev/input/%s", e->d_name);
		fd = open(path, O_RDONLY);
		if (fd >= 0 && (ioctl(fd, EVIOCGNAME(sizeof(name) - 1), name) < 0 || strcmp(name, argv[1]))) {
			close(fd);
			fd = -1;
		}
	}
	if (fd < 0) { fprintf(stderr, "evlog: no device \"%s\"\n", argv[1]); return 1; }
	if (!(out = fopen(argv[2], "a"))) { perror(argv[2]); return 1; }
	for (;;) {
		struct input_event ev;
		struct timespec t;
		if (read(fd, &ev, sizeof(ev)) != sizeof(ev)) return 1;
		if (ev.type != EV_KEY) continue;
		clock_gettime(CLOCK_BOOTTIME, &t);
		fprintf(out, "%lld %d %d\n", (long long)t.tv_sec * 1000 + t.tv_nsec / 1000000, ev.code, ev.value);
		fflush(out);
	}
}
