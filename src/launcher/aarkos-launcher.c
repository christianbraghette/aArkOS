// SPDX-License-Identifier: GPL-3.0-or-later
/*
 * aarkos_launcher_libretro.so: a libretro "core" that starts programs that
 * are not RetroArch cores (the Tools scripts, ports, other emulators).
 *
 * RetroArch owns the screen (KMS) and the gamepad while it runs, so the
 * program cannot start next to it. When a playlist entry is opened with
 * this core, it writes the entry's path to /run/r36s/launch and asks
 * RetroArch to shut down (RETRO_ENVIRONMENT_SHUTDOWN; retroarch.cfg has
 * load_dummy_on_core_shutdown = false, so RetroArch quits). The frontend
 * (rootfs/frontend) then runs the program and starts RetroArch again.
 *
 * No C library: the few system calls are made directly (aarch64), so the
 * cross compiler builds it and it loads in RetroArch whatever libc that has.
 */
typedef unsigned long size_t;
typedef _Bool bool;
#define true 1
#define false 0

#define RETRO_API_VERSION			1
#define RETRO_ENVIRONMENT_SHUTDOWN		7
#define RETRO_ENVIRONMENT_SET_PIXEL_FORMAT	10
#define RETRO_PIXEL_FORMAT_RGB565		2
#define RETRO_REGION_NTSC			0
#define EXPORT __attribute__((visibility("default")))

struct retro_system_info {
	const char *library_name, *library_version, *valid_extensions;
	bool need_fullpath, block_extract;
};
struct retro_game_geometry {
	unsigned base_width, base_height, max_width, max_height;
	float aspect_ratio;
};
struct retro_system_timing {
	double fps, sample_rate;
};
struct retro_system_av_info {
	struct retro_game_geometry geometry;
	struct retro_system_timing timing;
};
struct retro_game_info {
	const char *path;
	const void *data;
	size_t size;
	const char *meta;
};

typedef bool (*retro_environment_t)(unsigned cmd, void *data);
typedef void (*retro_video_refresh_t)(const void *data, unsigned w, unsigned h, size_t pitch);

#define LAUNCH	"/run/r36s/launch"
#define W	320
#define H	240

static retro_environment_t env;
static retro_video_refresh_t video;
static unsigned short frame[W * H];	/* black */
static bool shutdown_asked;

/* --- system calls (aarch64) ----------------------------------------------- */
static long sys4(long n, long a, long b, long c, long d)
{
	register long x8 __asm__("x8") = n;
	register long x0 __asm__("x0") = a;
	register long x1 __asm__("x1") = b;
	register long x2 __asm__("x2") = c;
	register long x3 __asm__("x3") = d;

	__asm__ volatile("svc 0" : "+r"(x0) : "r"(x8), "r"(x1), "r"(x2), "r"(x3) : "memory");
	return x0;
}
#define SYS_openat	56
#define SYS_close	57
#define SYS_write	64
#define AT_FDCWD	-100
#define O_WRONLY	01
#define O_CREAT		0100
#define O_TRUNC		01000

static bool write_launch(const char *path)
{
	size_t n = 0;
	long fd;

	while (path[n])
		n++;
	fd = sys4(SYS_openat, AT_FDCWD, (long)LAUNCH, O_WRONLY | O_CREAT | O_TRUNC, 0644);
	if (fd < 0)
		return false;
	n = sys4(SYS_write, fd, (long)path, n, 0) == (long)n;
	sys4(SYS_close, fd, 0, 0, 0);
	return n;
}

/* --- libretro API ---------------------------------------------------------- */
EXPORT void retro_set_environment(retro_environment_t cb) { env = cb; }
EXPORT void retro_set_video_refresh(retro_video_refresh_t cb) { video = cb; }
EXPORT void retro_set_audio_sample(void *cb) { (void)cb; }
EXPORT void retro_set_audio_sample_batch(void *cb) { (void)cb; }
EXPORT void retro_set_input_poll(void *cb) { (void)cb; }
EXPORT void retro_set_input_state(void *cb) { (void)cb; }
EXPORT void retro_init(void) { }
EXPORT void retro_deinit(void) { }
EXPORT unsigned retro_api_version(void) { return RETRO_API_VERSION; }

EXPORT void retro_get_system_info(struct retro_system_info *info)
{
	info->library_name = "aArkOS launcher";
	info->library_version = "1.0";
	info->valid_extensions = "sh";
	info->need_fullpath = true;
	info->block_extract = true;
}

EXPORT void retro_get_system_av_info(struct retro_system_av_info *info)
{
	info->geometry.base_width = W;
	info->geometry.base_height = H;
	info->geometry.max_width = W;
	info->geometry.max_height = H;
	info->geometry.aspect_ratio = 4.0f / 3.0f;
	info->timing.fps = 60.0;
	info->timing.sample_rate = 48000.0;
}

EXPORT void retro_set_controller_port_device(unsigned port, unsigned device)
{
	(void)port;
	(void)device;
}

EXPORT void retro_reset(void) { }

EXPORT void retro_run(void)
{
	video(frame, W, H, W * 2);
	if (!shutdown_asked) {
		shutdown_asked = true;
		env(RETRO_ENVIRONMENT_SHUTDOWN, 0);
	}
}

EXPORT size_t retro_serialize_size(void) { return 0; }
EXPORT bool retro_serialize(void *data, size_t size) { (void)data; (void)size; return false; }
EXPORT bool retro_unserialize(const void *data, size_t size) { (void)data; (void)size; return false; }
EXPORT void retro_cheat_reset(void) { }
EXPORT void retro_cheat_set(unsigned i, bool on, const char *code) { (void)i; (void)on; (void)code; }

EXPORT bool retro_load_game(const struct retro_game_info *game)
{
	int fmt = RETRO_PIXEL_FORMAT_RGB565;

	if (!game || !game->path || !write_launch(game->path))
		return false;
	env(RETRO_ENVIRONMENT_SET_PIXEL_FORMAT, &fmt);
	shutdown_asked = false;
	return true;
}

EXPORT bool retro_load_game_special(unsigned type, const struct retro_game_info *info, size_t num)
{
	(void)type;
	(void)info;
	(void)num;
	return false;
}

EXPORT void retro_unload_game(void) { }
EXPORT unsigned retro_get_region(void) { return RETRO_REGION_NTSC; }
EXPORT void *retro_get_memory_data(unsigned id) { (void)id; return 0; }
EXPORT size_t retro_get_memory_size(unsigned id) { (void)id; return 0; }
