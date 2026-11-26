// SPDX-License-Identifier: GPL-3.0-or-later
/*
 * test: a raw client of the lease service (contract C10 in
 * docs/plan-phase3.md), independent of aarkos-lease-run (C11), so the
 * daemon's side can be tested on its own.
 *
 *   leaseget [-p] [-s <socket>] <command> [args...]
 *
 * Connects to /run/r36s/display.sock (or -s), writes "lease\n", reads the
 * reply: "L" + the lease fd (SCM_RIGHTS), or "E<message>\n". On success it
 * clears FD_CLOEXEC on the lease fd and on the socket (the lease lives as
 * long as the connection, so the command keeps the socket), sets
 * AARKOS_DRM_LEASE_FD=<fd> and, with -p, LD_PRELOAD=/usr/lib/libaarkos-lease.so
 * (prepended), then execs the command.
 * Unlike aarkos-lease-run there is no fallback: a refused or failed request
 * prints "leaseget: ..." on stderr and exits 3 (connect: 4), so a scenario
 * sees the daemon's failure. Every request is logged to /tmp/leaseget as
 * "<ms> <pid> L <fd>" / "<ms> <pid> E <message>" / "<ms> <pid> X <error>".
 * The reply is waited for at most 5 s.
 */
#define _GNU_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/un.h>
#include <time.h>
#include <unistd.h>

#define SHIM "/usr/lib/libaarkos-lease.so"

static void note(const char *kind, const char *msg)
{
	struct timespec t;
	FILE *f = fopen("/tmp/leaseget", "a");
	clock_gettime(CLOCK_BOOTTIME, &t);
	if (f) {
		fprintf(f, "%lld %d %s %s\n", (long long)t.tv_sec * 1000 + t.tv_nsec / 1000000, getpid(), kind, msg);
		fclose(f);
	}
	fprintf(stderr, "leaseget: %s %s\n", kind, msg);
}

static void fail(int rc, const char *what)
{
	char m[256];
	snprintf(m, sizeof m, "%s: %s", what, errno ? strerror(errno) : "unexpected reply");
	note("X", m);
	exit(rc);
}

int main(int argc, char **argv)
{
	const char *path = "/run/r36s/display.sock";
	int preload = 0, opt, s, fd = -1;
	struct sockaddr_un a = { .sun_family = AF_UNIX };
	char buf[256], ctl[CMSG_SPACE(sizeof(int))], n[16];
	struct iovec io = { buf, sizeof buf - 1 };
	struct msghdr mh = { .msg_iov = &io, .msg_iovlen = 1, .msg_control = ctl, .msg_controllen = sizeof ctl };
	struct pollfd p;
	ssize_t r;

	while ((opt = getopt(argc, argv, "+ps:")) != -1) {
		if (opt == 'p') preload = 1;
		else if (opt == 's') path = optarg;
		else return 2;
	}
	if (optind >= argc) {
		fprintf(stderr, "usage: leaseget [-p] [-s socket] command [args...]\n");
		return 2;
	}
	strncpy(a.sun_path, path, sizeof a.sun_path - 1);
	if ((s = socket(AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0)) < 0 ||
	    connect(s, (struct sockaddr *)&a, sizeof a))
		fail(4, "connect");
	if (write(s, "lease\n", 6) != 6)
		fail(3, "write");
	p = (struct pollfd){ .fd = s, .events = POLLIN };
	errno = 0;
	if (poll(&p, 1, 5000) != 1) {
		errno = ETIMEDOUT;
		fail(3, "no reply in 5 s");
	}
	if ((r = recvmsg(s, &mh, MSG_CMSG_CLOEXEC)) <= 0) {
		if (r == 0) errno = 0;
		fail(3, "recvmsg (EOF: daemon closed the connection)");
	}
	buf[r] = 0;
	for (struct cmsghdr *c = CMSG_FIRSTHDR(&mh); c; c = CMSG_NXTHDR(&mh, c))
		if (c->cmsg_level == SOL_SOCKET && c->cmsg_type == SCM_RIGHTS)
			memcpy(&fd, CMSG_DATA(c), sizeof fd);
	if (buf[0] == 'E') {
		buf[strcspn(buf, "\n")] = 0;
		note("E", buf + 1);
		return 3;
	}
	errno = 0;
	if (buf[0] != 'L' || fd < 0)
		fail(3, buf[0] == 'L' ? "reply L without an fd" : "reply is neither L nor E");
	fcntl(fd, F_SETFD, 0);
	fcntl(s, F_SETFD, 0);
	snprintf(n, sizeof n, "%d", fd);
	note("L", n);
	setenv("AARKOS_DRM_LEASE_FD", n, 1);
	if (preload) {
		const char *old = getenv("LD_PRELOAD");
		char v[1024];
		snprintf(v, sizeof v, "%s%s%s", SHIM, old && *old ? ":" : "", old ? old : "");
		setenv("LD_PRELOAD", v, 1);
	}
	execvp(argv[optind], argv + optind);
	fail(5, argv[optind]);
	return 5;
}
