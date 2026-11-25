# SPDX-License-Identifier: GPL-3.0-or-later
# Native build on an Alpine (musl) aarch64 system or chroot: see README.md.
# Needs: build-base libdrm-dev linux-headers.
CC ?= gcc
CFLAGS ?= -O2 -Wall -Wextra
DRM_CFLAGS := $(shell pkg-config --cflags libdrm)
DRM_LIBS := $(shell pkg-config --libs libdrm)

all: libaarkos-lease.so lease-demo lease-client

libaarkos-lease.so: aarkos-lease-preload.c
	$(CC) $(CFLAGS) -fPIC -shared -o $@ $<

lease-demo: lease-demo.c
	$(CC) $(CFLAGS) $(DRM_CFLAGS) -o $@ $< $(DRM_LIBS)

lease-client: lease-client.c
	$(CC) $(CFLAGS) $(DRM_CFLAGS) -o $@ $< $(DRM_LIBS)

clean:
	rm -f libaarkos-lease.so lease-demo lease-client

.PHONY: all clean
