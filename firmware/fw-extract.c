// SPDX-License-Identifier: GPL-3.0-or-later
/*
 * fw-extract: unpack the firmware partition of a slot (FWA/FWB) for the
 * R36S firmware init (static binary, libfdt).
 *
 *   fw-extract <device> <dir>
 *
 * The partition holds a FIT image written raw (build.sh stage_image), no
 * file system: every image under /images is written to <dir>, its node
 * name with ',' read as '/' (dtbs,overlays,r36s-panel4.dtbo ->
 * <dir>/dtbs/overlays/r36s-panel4.dtbo). U-Boot reads the same image and
 * checks the SHA-256 of what it boots (imxtract).
 *
 * Exit 1, with the reason on stderr, if the partition holds no FIT image
 * or a file cannot be written.
 */
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <unistd.h>

#include <libfdt.h>

#define FIT_MAX (32 << 20)	/* the partition's size (build.sh FW_SIZE_MB) */

static int read_at(int fd, void *buf, size_t len, off_t off)
{
	char *p = buf;

	while (len) {
		ssize_t n = pread(fd, p, len, off);
		if (n <= 0)
			return -1;
		p += n;
		off += n;
		len -= n;
	}
	return 0;
}

static int write_file(const char *path, const void *data, size_t len)
{
	const char *p = data;
	int fd = open(path, O_WRONLY | O_CREAT | O_TRUNC, 0644);

	if (fd < 0)
		return -1;
	while (len) {
		ssize_t n = write(fd, p, len);
		if (n <= 0) {
			close(fd);
			return -1;
		}
		p += n;
		len -= n;
	}
	return close(fd);
}

/* the directories of <path> (not its last component) */
static void make_dirs(char *path)
{
	for (char *p = strchr(path + 1, '/'); p; p = strchr(p + 1, '/')) {
		*p = '\0';
		mkdir(path, 0755);
		*p = '/';
	}
}

int main(int argc, char **argv)
{
	struct fdt_header h;
	void *fit;
	size_t size;
	int fd, images, node, count = 0;

	if (argc != 3) {
		fprintf(stderr, "usage: fw-extract <device> <dir>\n");
		return 2;
	}
	fd = open(argv[1], O_RDONLY);
	if (fd < 0) {
		fprintf(stderr, "fw-extract: %s: %s\n", argv[1], strerror(errno));
		return 1;
	}
	if (read_at(fd, &h, sizeof(h), 0) || fdt_magic(&h) != FDT_MAGIC) {
		fprintf(stderr, "fw-extract: %s: no FIT image\n", argv[1]);
		return 1;
	}
	size = fdt_totalsize(&h);
	if (size < sizeof(h) || size > FIT_MAX) {
		fprintf(stderr, "fw-extract: %s: bad FIT size %zu\n", argv[1], size);
		return 1;
	}
	fit = malloc(size);
	if (!fit || read_at(fd, fit, size, 0) || fdt_check_header(fit)) {
		fprintf(stderr, "fw-extract: %s: cannot read the FIT image\n", argv[1]);
		return 1;
	}
	close(fd);
	images = fdt_path_offset(fit, "/images");
	if (images < 0) {
		fprintf(stderr, "fw-extract: %s: no /images\n", argv[1]);
		return 1;
	}
	fdt_for_each_subnode(node, fit, images) {
		const char *name = fdt_get_name(fit, node, NULL);
		const void *data;
		char path[4096];
		int len, n;

		data = fdt_getprop(fit, node, "data", &len);
		if (!name || !data || strstr(name, "..")) {
			fprintf(stderr, "fw-extract: bad image %s\n", name ? name : "?");
			return 1;
		}
		n = snprintf(path, sizeof(path), "%s/%s", argv[2], name);
		if (n < 0 || n >= (int)sizeof(path))
			return 1;
		for (char *p = path + strlen(argv[2]) + 1; *p; p++)
			if (*p == ',')
				*p = '/';
		make_dirs(path);
		if (write_file(path, data, len)) {
			fprintf(stderr, "fw-extract: %s: %s\n", path, strerror(errno));
			return 1;
		}
		count++;
	}
	printf("%d files, %zu bytes\n", count, size);
	return 0;
}
