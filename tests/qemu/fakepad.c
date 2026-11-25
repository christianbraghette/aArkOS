// SPDX-License-Identifier: GPL-3.0-or-later
/*
 * test: the R36S buttons as three uinput devices, like on the device:
 * "R36S Gamepad" (every button, FN = BTN_MODE 316), "adc-keys" (the
 * volume keys 114 / 115) and "rk805 pwrkey" (KEY_POWER 116: the name the
 * kernel's rk805-pwrkey driver gives the RK817 PMIC's power key).
 *
 *   fakepad <fifo>
 *
 * Creates <fifo> and holds it open read-write (writers never block, no
 * EOF), then runs its lines in order, one at a time, so presses on all
 * devices keep the order they were written in:
 *   <code>         tap (press 80 ms, release, 250 ms pause)
 *   d <code>       press   (150 ms pause)
 *   u <code>       release (150 ms pause)
 *   h <code> <ms>  hold: press, <ms> ms, release (150 ms pause)
 *   sync <file>    create <file> (every line before it is done)
 * Codes 114/115 go to "adc-keys", 116 to "rk805 pwrkey", the others to
 * "R36S Gamepad".
 */
#include <fcntl.h>
#include <linux/uinput.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <unistd.h>

static int make(const char *name, const int *keys, int n, int product)
{
	struct uinput_setup us = { .id = { .bustype = BUS_HOST, .vendor = 0x5233, .product = product } };
	int u = open("/dev/uinput", O_WRONLY);
	if (u < 0) { perror("/dev/uinput"); exit(1); }
	ioctl(u, UI_SET_EVBIT, EV_KEY);
	for (int i = 0; i < n; i++) ioctl(u, UI_SET_KEYBIT, keys[i]);
	snprintf(us.name, sizeof(us.name), "%s", name);
	ioctl(u, UI_DEV_SETUP, &us);
	ioctl(u, UI_DEV_CREATE);
	return u;
}

static void ev(int u, int t, int c, int v)
{
	struct input_event e = { .type = t, .code = c, .value = v };
	if (write(u, &e, sizeof(e)) < 0) perror("write");
}

static void key(int u, int c, int v)
{
	ev(u, EV_KEY, c, v);
	ev(u, EV_SYN, SYN_REPORT, 0);
}

int main(int argc, char **argv)
{
	int pad_keys[] = { BTN_SOUTH, BTN_EAST, BTN_NORTH, BTN_WEST, BTN_TL, BTN_TR, BTN_TL2, BTN_TR2,
		BTN_START, BTN_SELECT, BTN_MODE, BTN_THUMBL, BTN_THUMBR,
		BTN_DPAD_UP, BTN_DPAD_DOWN, BTN_DPAD_LEFT, BTN_DPAD_RIGHT };
	int vol_keys[] = { KEY_VOLUMEUP, KEY_VOLUMEDOWN };
	char line[256];
	FILE *in;
	if (argc != 2) { fprintf(stderr, "usage: fakepad <fifo>\n"); return 2; }
	mkfifo(argv[1], 0600);
	if (!(in = fopen(argv[1], "r+"))) { perror(argv[1]); return 1; }
	int pad = make("R36S Gamepad", pad_keys, sizeof(pad_keys) / sizeof(*pad_keys), 0x3653);
	int vol = make("adc-keys", vol_keys, 2, 0x0001);
	int pwr_keys[] = { KEY_POWER };
	int pwr = make("rk805 pwrkey", pwr_keys, 1, 0x0002);
	printf("fakepad: ready\n"); fflush(stdout);
	while (fgets(line, sizeof(line), in)) {
		line[strcspn(line, "\n")] = 0;
		if (!strncmp(line, "sync ", 5)) {
			int f = open(line + 5, O_WRONLY | O_CREAT, 0644);
			if (f >= 0) close(f);
			continue;
		}
		int down = line[0] == 'd', up = line[0] == 'u', hold = line[0] == 'h';
		char *end;
		int c = strtol(line + (down || up || hold ? 2 : 0), &end, 10);
		int u = c == KEY_VOLUMEUP || c == KEY_VOLUMEDOWN ? vol : c == KEY_POWER ? pwr : pad;
		if (c <= 0) continue;
		if (hold) {
			key(u, c, 1); usleep(strtol(end, NULL, 10) * 1000);
			key(u, c, 0); usleep(150000);
			continue;
		}
		if (down || up) { key(u, c, down); usleep(150000); continue; }
		key(u, c, 1); usleep(80000);
		key(u, c, 0); usleep(250000);
	}
	return 0;
}
