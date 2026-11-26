// SPDX-License-Identifier: GPL-3.0-or-later
/*
 * libaarkos-lease.so: LD_PRELOAD shim that hands a DRM lease to a program
 * that only knows how to open /dev/dri/cardN (RetroArch, SDL kmsdrm, ...).
 * In aArkOS, aarkos-lease-run (src/leaserun) puts it in LD_PRELOAD.
 *
 * The lease is an inherited file descriptor whose number is in
 * AARKOS_DRM_LEASE_FD. When the program opens the DRM primary node of the
 * SAME device as the lease (same st_rdev, e.g. /dev/dri/card0), it gets
 * dup(lease fd) instead. Render nodes and other cards (e.g. panfrost's card
 * node, which has no KMS resources) are opened normally, so Mesa's kmsro
 * still finds the GPU render node.
 *
 * Covered: open, open64, openat, openat64 and glibc's fortify entry points
 * (__open_2, ...). musl has no fortify entry points: Alpine's
 * fortify-headers wrap open() inline and call the real open, which is ours.
 *
 * Master ioctls are deliberately NOT intercepted: on a lessee fd the kernel
 * already answers SET_MASTER with 0 while the lessor is the current master,
 * and DROP_MASTER with -EINVAL, which RetroArch ignores (drm_auth.c,
 * drm_setmaster_ioctl/drm_dropmaster_ioctl). See docs/drm-lease.md.
 *
 * Quiet unless AARKOS_LEASE_DEBUG is set (to anything non-empty): then it
 * logs to stderr why it is inactive, or the first redirect.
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

#define DRM_MAJOR 226
#define DRM_PRIMARY_MINORS 64	/* card0..63; render nodes are 128 and up */

static int lease_fd = -1;          /* inherited lease fd, -1 = shim inactive */
static dev_t lease_rdev;           /* device number of the leased card */
static int debug;                  /* AARKOS_LEASE_DEBUG set */
static int logged;                 /* log the first redirect only */

typedef int (*open_fn)(const char *, int, ...);
typedef int (*openat_fn)(int, const char *, int, ...);

static void msg(const char *s)
{
	/* write(2), not stdio: safe this early and in any libc state */
	ssize_t r;

	if (!debug)
		return;
	r = write(2, s, strlen(s));
	(void)r;
}

__attribute__((constructor)) static void lease_init(void)
{
	const char *v = getenv("AARKOS_DRM_LEASE_FD");
	const char *d = getenv("AARKOS_LEASE_DEBUG");
	struct stat st;
	char *end;
	long fd;

	debug = d && *d;
	if (!v || !*v) {
		msg("aarkos-lease: no AARKOS_DRM_LEASE_FD, shim inactive\n");
		return;
	}
	errno = 0;
	fd = strtol(v, &end, 10);
	if (errno || *end || fd < 0 || fd > 65535 || fstat((int)fd, &st) || !S_ISCHR(st.st_mode) ||
	    major(st.st_rdev) != DRM_MAJOR || minor(st.st_rdev) >= DRM_PRIMARY_MINORS) {
		msg("aarkos-lease: AARKOS_DRM_LEASE_FD is not an open DRM primary node, shim inactive\n");
		return;
	}
	lease_fd = (int)fd;
	lease_rdev = st.st_rdev;
}

/* Is this the DRM primary node of the leased device? */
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
	/* same rdev: the same primary node (lease_rdev is one, checked above) */
	return st.st_rdev == lease_rdev;
}

static int give_lease(const char *path, int flags)
{
	int fd = fcntl(lease_fd, (flags & O_CLOEXEC) ? F_DUPFD_CLOEXEC : F_DUPFD, 0);

	if (fd >= 0 && debug && !logged) {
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

/* the next definition of `name`, else of `fallback` (a libc without it) */
static void *next(const char *name, const char *fallback)
{
	void *f = dlsym(RTLD_NEXT, name);

	return f ? f : dlsym(RTLD_NEXT, fallback);
}

static int real_open(const char *name, const char *fallback, const char *path, int flags, int mode)
{
	open_fn f = (open_fn)next(name, fallback);

	if (!f) {
		errno = ENOSYS;
		return -1;
	}
	return f(path, flags, mode);
}

static int real_openat(const char *name, const char *fallback, int dirfd, const char *path,
		       int flags, int mode)
{
	openat_fn f = (openat_fn)next(name, fallback);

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
	return real_open("open", "open", path, flags, mode);
}

int openat(int dirfd, const char *path, int flags, ...)
{
	int mode = 0;

	GET_MODE(flags, mode);
	if (is_leased_card(dirfd, path, flags))
		return give_lease(path, flags);
	return real_openat("openat", "openat", dirfd, path, flags, mode);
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
	return real_open("open64", "open", path, flags, mode);
}

int openat64(int dirfd, const char *path, int flags, ...)
{
	int mode = 0;

	GET_MODE(flags, mode);
	if (is_leased_card(dirfd, path, flags))
		return give_lease(path, flags);
	return real_openat("openat64", "openat", dirfd, path, flags, mode);
}

/*
 * glibc's _FORTIFY_SOURCE entry points (no mode: they abort on O_CREAT
 * without one, so the real ones handle that). Exported on musl too, where
 * nothing calls them.
 */
int __open_2(const char *path, int flags);
int __open64_2(const char *path, int flags);
int __openat_2(int dirfd, const char *path, int flags);
int __openat64_2(int dirfd, const char *path, int flags);

int __open_2(const char *path, int flags)
{
	if (is_leased_card(AT_FDCWD, path, flags))
		return give_lease(path, flags);
	return real_open("__open_2", "open", path, flags, 0);
}

int __open64_2(const char *path, int flags)
{
	if (is_leased_card(AT_FDCWD, path, flags))
		return give_lease(path, flags);
	return real_open("__open64_2", "open", path, flags, 0);
}

int __openat_2(int dirfd, const char *path, int flags)
{
	if (is_leased_card(dirfd, path, flags))
		return give_lease(path, flags);
	return real_openat("__openat_2", "openat", dirfd, path, flags, 0);
}

int __openat64_2(int dirfd, const char *path, int flags)
{
	if (is_leased_card(dirfd, path, flags))
		return give_lease(path, flags);
	return real_openat("__openat64_2", "openat", dirfd, path, flags, 0);
}
