// SPDX-License-Identifier: GPL-3.0-or-later
/*
 * r36s-gamepad: merge the R36S buttons ("gpio-keys") and analog sticks
 * ("adc-joystick") into one uinput gamepad, "R36S Gamepad".
 *
 * SDL (ports, other programs) does not see gpio-keys as a joystick (it has
 * buttons but no axes), and RetroArch would see the sticks as a second
 * controller. The two original devices are grabbed (their events only reach
 * us) and their /dev/input nodes are renamed to /dev/input/.r36s-*, so that
 * programs scanning /dev/input only find the merged gamepad.
 *
 * Button and axis codes are kept as they are, so the SDL/RetroArch button
 * numbers follow the key codes: 0 B, 1 A, 2 X, 3 Y, 4 L1, 5 R1, 6 L2, 7 R2,
 * 8 Select, 9 Start, 10 FN, 11 L3, 12 R3, 13-16 d-pad up/down/left/right;
 * axes 0/1 left stick X/Y, 2/3 right stick X/Y.
 */
#include <dirent.h>
#include <errno.h>
#include <fcntl.h>
#include <linux/input.h>
#include <linux/uinput.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <unistd.h>

#define NAME		"R36S Gamepad"
#define VENDOR		0x5233		/* "R3" */
#define PRODUCT		0x3653		/* "6S" */
#define BITS_PER_LONG	(8 * sizeof(long))
#define TEST(bits, n)	((bits)[(n) / BITS_PER_LONG] & (1UL << ((n) % BITS_PER_LONG)))

/* Open the event device called <name>; its path goes to <path> */
static int open_by_name(const char *name, char *path, size_t len)
{
	DIR *d = opendir("/dev/input");
	struct dirent *e;
	int fd = -1;

	if (!d)
		return -1;
	while ((e = readdir(d))) {
		char n[256] = "";

		if (strncmp(e->d_name, "event", 5))
			continue;
		snprintf(path, len, "/dev/input/%s", e->d_name);
		fd = open(path, O_RDONLY | O_NONBLOCK);
		if (fd < 0)
			continue;
		if (ioctl(fd, EVIOCGNAME(sizeof(n)), n) >= 0 && !strcmp(n, name))
			break;
		close(fd);
		fd = -1;
	}
	closedir(d);
	return fd;
}

/* Rename /dev/input/eventN and the matching jsN out of sight */
static void hide(const char *path)
{
	const char *ev = strrchr(path, '/') + 1;
	char sys[300], from[300], to[300];
	struct dirent *e;
	DIR *d;

	snprintf(to, sizeof(to), "/dev/input/.r36s-%s", ev);
	rename(path, to);
	snprintf(sys, sizeof(sys), "/sys/class/input/%s/device", ev);
	d = opendir(sys);
	if (!d)
		return;
	while ((e = readdir(d))) {
		if (strncmp(e->d_name, "js", 2))
			continue;
		snprintf(from, sizeof(from), "/dev/input/%s", e->d_name);
		snprintf(to, sizeof(to), "/dev/input/.r36s-%s", e->d_name);
		rename(from, to);
	}
	closedir(d);
}

static int open_uinput(void)
{
	int fd = open("/dev/uinput", O_WRONLY | O_NONBLOCK);

	if (fd < 0 && system("modprobe -q uinput") == 0)
		fd = open("/dev/uinput", O_WRONLY | O_NONBLOCK);
	return fd;
}

int main(void)
{
	char kpath[300], jpath[300];
	unsigned long keys[KEY_CNT / BITS_PER_LONG + 1] = { 0 };
	unsigned long abs[ABS_CNT / BITS_PER_LONG + 1] = { 0 };
	struct uinput_setup us = { 0 };
	struct pollfd pfd[2];
	int kfd = -1, jfd = -1, ufd, i;

	/* The drivers are modules: wait for them (up to 30 s) */
	for (i = 0; i < 60 && (kfd < 0 || jfd < 0); i++) {
		if (kfd < 0)
			kfd = open_by_name("gpio-keys", kpath, sizeof(kpath));
		if (jfd < 0)
			jfd = open_by_name("adc-joystick", jpath, sizeof(jpath));
		if (kfd < 0 || jfd < 0)
			usleep(500000);
	}
	if (kfd < 0) {
		fprintf(stderr, "r36s-gamepad: gpio-keys not found\n");
		return 1;
	}
	ufd = open_uinput();
	if (ufd < 0) {
		perror("r36s-gamepad: /dev/uinput");
		return 1;
	}

	ioctl(ufd, UI_SET_EVBIT, EV_KEY);
	ioctl(kfd, EVIOCGBIT(EV_KEY, sizeof(keys)), keys);
	for (i = 0; i < KEY_CNT; i++)
		if (TEST(keys, i))
			ioctl(ufd, UI_SET_KEYBIT, i);

	if (jfd >= 0) {
		ioctl(ufd, UI_SET_EVBIT, EV_ABS);
		ioctl(jfd, EVIOCGBIT(EV_ABS, sizeof(abs)), abs);
		for (i = 0; i < ABS_CNT; i++) {
			struct uinput_abs_setup as = { .code = i };

			if (!TEST(abs, i) || ioctl(jfd, EVIOCGABS(i), &as.absinfo) < 0)
				continue;
			ioctl(ufd, UI_SET_ABSBIT, i);
			ioctl(ufd, UI_ABS_SETUP, &as);
		}
	} else {
		fprintf(stderr, "r36s-gamepad: adc-joystick not found, buttons only\n");
	}

	us.id.bustype = BUS_HOST;
	us.id.vendor = VENDOR;
	us.id.product = PRODUCT;
	us.id.version = 1;
	snprintf(us.name, sizeof(us.name), "%s", NAME);
	if (ioctl(ufd, UI_DEV_SETUP, &us) < 0 || ioctl(ufd, UI_DEV_CREATE) < 0) {
		perror("r36s-gamepad: uinput setup");
		return 1;
	}

	/* From now on only the merged gamepad is visible */
	ioctl(kfd, EVIOCGRAB, 1);
	hide(kpath);
	if (jfd >= 0) {
		ioctl(jfd, EVIOCGRAB, 1);
		hide(jpath);
	}

	pfd[0] = (struct pollfd){ .fd = kfd, .events = POLLIN };
	pfd[1] = (struct pollfd){ .fd = jfd, .events = POLLIN };
	for (;;) {
		if (poll(pfd, jfd >= 0 ? 2 : 1, -1) < 0) {
			if (errno == EINTR)
				continue;
			return 1;
		}
		for (i = 0; i < 2; i++) {
			struct input_event ev;
			ssize_t r;

			if (!(pfd[i].revents & (POLLIN | POLLERR | POLLHUP)))
				continue;
			while ((r = read(pfd[i].fd, &ev, sizeof(ev))) == sizeof(ev)) {
				if (ev.type == EV_KEY || ev.type == EV_ABS || ev.type == EV_SYN)
					if (write(ufd, &ev, sizeof(ev)) < 0)
						return 1;
			}
			if (r < 0 && errno == ENODEV)
				return 1;	/* device gone: let the supervisor restart us */
		}
	}
}
