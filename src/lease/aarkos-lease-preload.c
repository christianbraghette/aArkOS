// SPDX-License-Identifier: GPL-3.0-or-later
/*
 * libaarkos-lease.so: LD_PRELOAD shim that hands a DRM lease to a program
 * that only knows how to open /dev/dri/cardN (RetroArch, SDL kmsdrm, ...).
 *
 * The lessor passes the lease as an inherited file descriptor whose number
 * is in AARKOS_DRM_LEASE_FD. When the program opens a DRM primary node of
 * the SAME device as the lease (same st_rdev), it gets dup(lease fd)
 * instead. Render nodes and other cards (e.g. panfrost's card node, which
 * has no KMS resources) are opened normally, so Mesa's kmsro still finds
 * the GPU render node.
 *
 * Master ioctls are deliberately NOT intercepted: on a lessee fd the kernel
 * already answers SET_MASTER with 0 while the lessor is the current master,
 * and DROP_MASTER with -EINVAL, which RetroArch ignores (drm_auth.c,
 * drm_setmaster_ioctl/drm_dropmaster_ioctl). See docs/drm-lease.md.
 *
 * Built against musl (RetroArch on Alpine is musl-dynamic): see README.md.
 */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/sysmacros.h>
#include <unistd.h>

/* some libcs alias the LFS64 names to the plain ones: we define both */
#undef open64
#undef openat64

static int lease_fd = -1;          /* inherited lease fd, -1 = shim inactive */
static dev_t lease_rdev;           /* device number of the leased card */
static int logged;                 /* log the first redirect only */

typedef int (*open_fn)(const char *, int, ...);
typedef int (*openat_fn)(int, const char *, int, ...);

static void msg(const char *s)
{
	/* write(2), not stdio: safe this early and in any libc state */
	ssize_t r = write(2, s, strlen(s));
	(void)r;
}

__attribute__((constructor)) static void lease_init(void)
{
	const char *v = getenv("AARKOS_DRM_LEASE_FD");
	struct stat st;
	char *end;
	long fd;

	if (!v || !*v)
		return;
	fd = strtol(v, &end, 10);
	if (*end || fd < 0 || fd > 65535 || fstat((int)fd, &st) || !S_ISCHR(st.st_mode)) {
		msg("aarkos-lease: AARKOS_DRM_LEASE_FD is not an open DRM device, shim inactive\n");
		return;
	}
	lease_fd = (int)fd;
	lease_rdev = st.st_rdev;
}

/* Is this a DRM primary node ("card*") of the leased device? */
static int is_leased_card(int dirfd, const char *path, int flags)
{
	const char *base;
	struct stat st;

	if (lease_fd < 0 || !path || (flags & (O_PATH | O_DIRECTORY)))
		return 0;
	base = strrchr(path, '/');
	base = base ? base + 1 : path;
	/* cheap name filter first: only stat candidate DRM nodes */
	if (strncmp(base, "card", 4) != 0 && !strstr(path, "/dri/"))
		return 0;
	if (fstatat(dirfd, path, &st, 0) || !S_ISCHR(st.st_mode))
		return 0;
	return st.st_rdev == lease_rdev;
}

static int give_lease(const char *path, int flags)
{
	int fd = fcntl(lease_fd, (flags & O_CLOEXEC) ? F_DUPFD_CLOEXEC : F_DUPFD, 0);

	if (fd >= 0 && !logged) {
		char b[256];

		logged = 1;
		snprintf(b, sizeof(b), "aarkos-lease: open(%s) -> dup of lease fd %d = %d (%u:%u)\n",
			 path, lease_fd, fd, major(lease_rdev), minor(lease_rdev));
		msg(b);
	}
	return fd;
}

/* mode is only meaningful with O_CREAT/O_TMPFILE, read it like libc does */
#define GET_MODE(flags, mode)                                      \
	do {                                                       \
		if ((flags) & (O_CREAT | O_TMPFILE)) {             \
			va_list ap;                                \
			va_start(ap, flags);                       \
			mode = va_arg(ap, int);                    \
			va_end(ap);                                \
		}                                                  \
	} while (0)

static int real_open(const char *name, const char *path, int flags, int mode)
{
	open_fn f = (open_fn)dlsym(RTLD_NEXT, name);

	if (!f) {
		errno = ENOSYS;
		return -1;
	}
	return f(path, flags, mode);
}

static int real_openat(const char *name, int dirfd, const char *path, int flags, int mode)
{
	openat_fn f = (openat_fn)dlsym(RTLD_NEXT, name);

	if (!f) {
		errno = ENOSYS;
		return -1;
	}
	return f(dirfd, path, flags, mode);
}

int open(const char *path, int flags, ...)
{
	int mode = 0;

	GET_MODE(flags, mode);
	if (is_leased_card(AT_FDCWD, path, flags))
		return give_lease(path, flags);
	return real_open("open", path, flags, mode);
}

int openat(int dirfd, const char *path, int flags, ...)
{
	int mode = 0;

	GET_MODE(flags, mode);
	if (is_leased_card(dirfd, path, flags))
		return give_lease(path, flags);
	return real_openat("openat", dirfd, path, flags, mode);
}

/*
 * musl has no separate *64 entry points (off_t is always 64-bit) but older
 * binaries/libs may still import them; glibc does. Forward to the real *64
 * if the libc has it, else to the plain one.
 */
int open64(const char *path, int flags, ...)
{
	int mode = 0;

	GET_MODE(flags, mode);
	if (is_leased_card(AT_FDCWD, path, flags))
		return give_lease(path, flags);
	if (dlsym(RTLD_NEXT, "open64"))
		return real_open("open64", path, flags, mode);
	return real_open("open", path, flags, mode);
}

int openat64(int dirfd, const char *path, int flags, ...)
{
	int mode = 0;

	GET_MODE(flags, mode);
	if (is_leased_card(dirfd, path, flags))
		return give_lease(path, flags);
	if (dlsym(RTLD_NEXT, "openat64"))
		return real_openat("openat64", dirfd, path, flags, mode);
	return real_openat("openat", dirfd, path, flags, mode);
}
