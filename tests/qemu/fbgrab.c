// SPDX-License-Identifier: GPL-3.0-or-later
/*
 * test: what CRTC 0 shows
 *   fbgrab              dump it as PPM on stdout
 *   fbgrab -c RRGGBB    print how many of its pixels have exactly that colour
 *   fbgrab -p           list the planes, one line each:
 *                       "<id> primary|overlay|cursor fb <fb id> <w>x<h>+<x>+<y>"
 *                       (fb 0: the plane is off)
 * The picture is the primary plane's buffer (the CRTC's fb) with every
 * overlay plane, then the cursor plane, of CRTC 0 blended on top as
 * premultiplied ARGB8888, as the R36S VOP (and vkms) does. On bochs there
 * is only the primary plane. Planes must be dumb buffers (ours are).
 */
#include <fcntl.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/mman.h>
#include <drm/drm.h>
#include <drm/drm_mode.h>
#include <drm/drm_fourcc.h>

/* values of the plane "type" property (enum drm_plane_type, not in the uapi) */
enum { DRM_PLANE_TYPE_OVERLAY, DRM_PLANE_TYPE_PRIMARY, DRM_PLANE_TYPE_CURSOR };

static int fd;

struct buf { uint8_t *p; uint32_t w, h, pitch, format; };

static int map_fb(uint32_t id, struct buf *b)
{
	struct drm_mode_fb_cmd2 fb = { .fb_id = id };
	if (ioctl(fd, DRM_IOCTL_MODE_GETFB2, &fb)) { perror("getfb2"); return -1; }
	struct drm_mode_map_dumb m = { .handle = fb.handles[0] };
	if (ioctl(fd, DRM_IOCTL_MODE_MAP_DUMB, &m)) { perror("map"); return -1; }
	b->p = mmap(0, fb.pitches[0] * fb.height, PROT_READ, MAP_SHARED, fd, m.offset);
	if (b->p == MAP_FAILED) { perror("mmap"); return -1; }
	b->w = fb.width; b->h = fb.height; b->pitch = fb.pitches[0]; b->format = fb.pixel_format;
	return 0;
}

/* the plane's properties we need (CRTC_X/Y need the ATOMIC client cap) */
struct plane { uint32_t id, crtc, fb; int type; int64_t x, y; };

static void props(struct plane *pl)
{
	struct drm_mode_obj_get_properties op = { .obj_id = pl->id, .obj_type = DRM_MODE_OBJECT_PLANE };
	uint32_t ids[64]; uint64_t vals[64];
	pl->type = -1;
	if (ioctl(fd, DRM_IOCTL_MODE_OBJ_GETPROPERTIES, &op)) return;
	if (op.count_props > 64) op.count_props = 64;
	op.props_ptr = (uintptr_t)ids; op.prop_values_ptr = (uintptr_t)vals;
	if (ioctl(fd, DRM_IOCTL_MODE_OBJ_GETPROPERTIES, &op)) return;
	for (uint32_t i = 0; i < op.count_props; i++) {
		struct drm_mode_get_property gp = { .prop_id = ids[i] };
		if (ioctl(fd, DRM_IOCTL_MODE_GETPROPERTY, &gp)) continue;
		if (!strcmp(gp.name, "type")) pl->type = vals[i];
		else if (!strcmp(gp.name, "CRTC_X")) pl->x = (int64_t)vals[i];
		else if (!strcmp(gp.name, "CRTC_Y")) pl->y = (int64_t)vals[i];
	}
}

static const char *type_name(int t)
{
	return t == DRM_PLANE_TYPE_PRIMARY ? "primary" : t == DRM_PLANE_TYPE_CURSOR ? "cursor" :
	       t == DRM_PLANE_TYPE_OVERLAY ? "overlay" : "unknown";
}

int main(int argc, char **argv)
{
	uint32_t crtcs[8], pids[64]; struct drm_mode_card_res res = {0};
	int x, y, count = argc == 3 && !strcmp(argv[1], "-c"), list = argc == 2 && !strcmp(argv[1], "-p");
	uint32_t want = count ? strtoul(argv[2], NULL, 16) : 0; long n = 0;
	struct plane pl[64]; int np = 0;
	struct drm_set_client_cap cap_u = { DRM_CLIENT_CAP_UNIVERSAL_PLANES, 1 }, cap_a = { DRM_CLIENT_CAP_ATOMIC, 1 };

	fd = open("/dev/dri/card0", O_RDWR);
	ioctl(fd, DRM_IOCTL_SET_CLIENT_CAP, &cap_u);
	ioctl(fd, DRM_IOCTL_SET_CLIENT_CAP, &cap_a);
	ioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &res);
	res.crtc_id_ptr = (uintptr_t)crtcs; res.count_fbs = res.count_connectors = res.count_encoders = 0;
	if (res.count_crtcs > 8) res.count_crtcs = 8;
	ioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &res);
	struct drm_mode_get_plane_res pr = { .plane_id_ptr = (uintptr_t)pids, .count_planes = 64 };
	if (!ioctl(fd, DRM_IOCTL_MODE_GETPLANERESOURCES, &pr))
		for (uint32_t i = 0; i < pr.count_planes && i < 64; i++) {
			struct drm_mode_get_plane gp = { .plane_id = pids[i] };
			if (ioctl(fd, DRM_IOCTL_MODE_GETPLANE, &gp)) continue;
			pl[np] = (struct plane){ .id = pids[i], .crtc = gp.crtc_id, .fb = gp.fb_id };
			props(&pl[np]);
			np++;
		}
	if (list) {
		for (int i = 0; i < np; i++) {
			struct drm_mode_fb_cmd2 fb = { .fb_id = pl[i].fb };
			if (pl[i].fb) ioctl(fd, DRM_IOCTL_MODE_GETFB2, &fb);
			printf("%u %s fb %u %ux%u+%lld+%lld\n", pl[i].id, type_name(pl[i].type), pl[i].fb,
			       fb.width, fb.height, (long long)pl[i].x, (long long)pl[i].y);
		}
		return 0;
	}

	struct drm_mode_crtc c = { .crtc_id = crtcs[0] }; ioctl(fd, DRM_IOCTL_MODE_GETCRTC, &c);
	struct buf base;
	if (map_fb(c.fb_id, &base)) return 1;
	uint32_t *img = malloc((size_t)base.w * base.h * 4);
	for (y = 0; y < (int)base.h; y++)
		memcpy(img + y * base.w, base.p + y * base.pitch, base.w * 4);
	/* overlays, then the cursor: the VOP's fixed order WIN0 < WIN1 < WIN2 */
	for (int pass = 0; pass < 2; pass++)
		for (int i = 0; i < np; i++) {
			int t = pass ? DRM_PLANE_TYPE_CURSOR : DRM_PLANE_TYPE_OVERLAY;
			struct buf o;
			if (pl[i].type != t || !pl[i].fb || pl[i].crtc != crtcs[0] || map_fb(pl[i].fb, &o)) continue;
			int alpha = o.format == DRM_FORMAT_ARGB8888;
			for (y = 0; y < (int)o.h; y++) for (x = 0; x < (int)o.w; x++) {
				long dx = pl[i].x + x, dy = pl[i].y + y;
				if (dx < 0 || dy < 0 || dx >= (long)base.w || dy >= (long)base.h) continue;
				uint32_t s = *(uint32_t *)(o.p + y * o.pitch + x * 4), *d = img + dy * base.w + dx, r = 0;
				uint32_t a = alpha ? s >> 24 : 255;
				for (int k = 0; k < 24; k += 8) {
					uint32_t v = ((s >> k) & 255) + ((*d >> k) & 255) * (255 - a) / 255;
					r |= (v > 255 ? 255 : v) << k;
				}
				*d = r;
			}
		}
	if (!count) printf("P6\n%u %u\n255\n", base.w, base.h);
	for (y = 0; y < (int)base.h; y++) for (x = 0; x < (int)base.w; x++) {
		uint32_t v = img[y * base.w + x];
		if (count) { n += (v & 0xffffff) == want; continue; }
		putchar(v >> 16); putchar(v >> 8); putchar(v);
	}
	if (count) printf("%ld\n", n);
	return 0;
}
