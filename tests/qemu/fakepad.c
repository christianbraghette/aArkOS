// SPDX-License-Identifier: GPL-3.0-or-later
/* test: uinput device <name>; stdin lines: "<code>" tap, "d <code>" press, "u <code>" release */
#include <fcntl.h>
#include <linux/uinput.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <unistd.h>
static int u;
static void ev(int t, int c, int v) { struct input_event e = { .type = t, .code = c, .value = v }; if (write(u, &e, sizeof(e)) < 0) perror("write"); }
int main(int argc, char **argv)
{
	int keys[] = { BTN_SOUTH, BTN_EAST, BTN_NORTH, BTN_WEST, BTN_START, BTN_SELECT, BTN_MODE, BTN_DPAD_UP, BTN_DPAD_DOWN, BTN_DPAD_LEFT, BTN_DPAD_RIGHT, KEY_VOLUMEUP, KEY_VOLUMEDOWN };
	struct uinput_setup us = { .id = { .bustype = BUS_HOST, .vendor = 0x5233, .product = 0x3653 } };
	char line[64]; unsigned i;
	u = open("/dev/uinput", O_WRONLY);
	ioctl(u, UI_SET_EVBIT, EV_KEY);
	for (i = 0; i < sizeof(keys) / sizeof(keys[0]); i++) ioctl(u, UI_SET_KEYBIT, keys[i]);
	strcpy(us.name, argv[1]);
	ioctl(u, UI_DEV_SETUP, &us); ioctl(u, UI_DEV_CREATE);
	printf("fakepad %s: ready\n", argv[1]); fflush(stdout);
	while (fgets(line, sizeof(line), stdin)) {
		if (line[0] == 'd') { ev(EV_KEY, atoi(line + 2), 1); ev(EV_SYN, 0, 0); usleep(150000); continue; }
		if (line[0] == 'u') { ev(EV_KEY, atoi(line + 2), 0); ev(EV_SYN, 0, 0); usleep(150000); continue; }
		int c = atoi(line);
		ev(EV_KEY, c, 1); ev(EV_SYN, 0, 0); usleep(80000);
		ev(EV_KEY, c, 0); ev(EV_SYN, 0, 0); usleep(250000);
	}
	return 0;
}
