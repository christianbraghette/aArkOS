// SPDX-License-Identifier: GPL-3.0-or-later
//! The display, through the DRM/KMS ioctls (no libdrm).
//!
//! - [`Output`]: own the display (the home screen): on the DRM lease the
//!   system menu gave it (AARKOS_DRM_LEASE_FD, contract C11), else as DRM
//!   master; two dumb buffers, page flips.
//! - [`Master`]: hold the display for the whole session (r36s-sysmenu):
//!   lease connector + CRTC + primary plane to the program on screen, keep
//!   the overlay and cursor planes for menus and pop-ups (contract C12).
//! - [`Borrowed`]: the frame another program is showing (the system menu):
//!   the scanout framebuffer of the active CRTC is mapped (GETFB2 + dumb map,
//!   or a dma-buf; root only) and drawn into directly. On the RK3326 the
//!   display controller scans that memory out as it is, so changes show at
//!   once without the owner's cooperation.
//!
//! Both work with the [`Canvas`] format, XRGB8888; [`Borrowed`] converts
//! from/to the formats programs use (XRGB/ARGB/XBGR/ABGR8888, RGB565).

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::ptr;

use crate::draw::Canvas;
use crate::sys::{ioctl, iow, iowr};

// --- kernel structures (include/uapi/drm/drm_mode.h, drm.h, dma-buf.h) ---

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ModeInfo {
    clock: u32,
    hdisplay: u16,
    hsync_start: u16,
    hsync_end: u16,
    htotal: u16,
    hskew: u16,
    vdisplay: u16,
    vsync_start: u16,
    vsync_end: u16,
    vtotal: u16,
    vscan: u16,
    vrefresh: u32,
    flags: u32,
    type_: u32,
    name: [u8; 32],
}

#[repr(C)]
#[derive(Default)]
struct CardRes {
    fb_id_ptr: u64,
    crtc_id_ptr: u64,
    connector_id_ptr: u64,
    encoder_id_ptr: u64,
    count_fbs: u32,
    count_crtcs: u32,
    count_connectors: u32,
    count_encoders: u32,
    min_width: u32,
    max_width: u32,
    min_height: u32,
    max_height: u32,
}

#[repr(C)]
#[derive(Default)]
struct Crtc {
    set_connectors_ptr: u64,
    count_connectors: u32,
    crtc_id: u32,
    fb_id: u32,
    x: u32,
    y: u32,
    gamma_size: u32,
    mode_valid: u32,
    mode: ModeInfo,
}

#[repr(C)]
#[derive(Default)]
struct FbCmd2 {
    fb_id: u32,
    width: u32,
    height: u32,
    pixel_format: u32,
    flags: u32,
    handles: [u32; 4],
    pitches: [u32; 4],
    offsets: [u32; 4],
    modifier: [u64; 4],
}

#[repr(C)]
#[derive(Default)]
struct MapDumb {
    handle: u32,
    pad: u32,
    offset: u64,
}

#[repr(C)]
#[derive(Default)]
struct CreateDumb {
    height: u32,
    width: u32,
    bpp: u32,
    flags: u32,
    handle: u32,
    pitch: u32,
    size: u64,
}

#[repr(C)]
#[derive(Default)]
struct GemClose {
    handle: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Default)]
struct PrimeHandle {
    handle: u32,
    flags: u32,
    fd: i32,
}

#[repr(C)]
#[derive(Default)]
struct GetConnector {
    encoders_ptr: u64,
    modes_ptr: u64,
    props_ptr: u64,
    prop_values_ptr: u64,
    count_modes: u32,
    count_props: u32,
    count_encoders: u32,
    encoder_id: u32,
    connector_id: u32,
    connector_type: u32,
    connector_type_id: u32,
    connection: u32,
    mm_width: u32,
    mm_height: u32,
    subpixel: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Default)]
struct GetEncoder {
    encoder_id: u32,
    encoder_type: u32,
    crtc_id: u32,
    possible_crtcs: u32,
    possible_clones: u32,
}

#[repr(C)]
#[derive(Default)]
struct PageFlip {
    crtc_id: u32,
    fb_id: u32,
    flags: u32,
    reserved: u32,
    user_data: u64,
}

#[repr(C)]
#[derive(Default)]
struct DmaBufSync {
    flags: u64,
}

#[repr(C)]
#[derive(Default)]
struct DestroyDumb {
    handle: u32,
}

#[repr(C)]
#[derive(Default)]
struct SetClientCap {
    capability: u64,
    value: u64,
}

#[repr(C)]
#[derive(Default)]
struct GetPlaneRes {
    plane_id_ptr: u64,
    count_planes: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Default)]
struct GetPlane {
    plane_id: u32,
    crtc_id: u32,
    fb_id: u32,
    possible_crtcs: u32,
    gamma_size: u32,
    count_format_types: u32,
    format_type_ptr: u64,
}

#[repr(C)]
#[derive(Default)]
struct SetPlane {
    plane_id: u32,
    crtc_id: u32,
    fb_id: u32,
    flags: u32,
    crtc_x: i32,
    crtc_y: i32,
    crtc_w: u32,
    crtc_h: u32,
    // this order is the kernel's (drm_mode.h)
    src_x: u32,
    src_y: u32,
    src_h: u32,
    src_w: u32,
}

#[repr(C)]
#[derive(Default)]
struct ObjGetProps {
    props_ptr: u64,
    prop_values_ptr: u64,
    count_props: u32,
    obj_id: u32,
    obj_type: u32,
    pad: u32,
}

#[repr(C)]
#[derive(Default)]
struct GetProperty {
    values_ptr: u64,
    enum_blob_ptr: u64,
    prop_id: u32,
    flags: u32,
    name: [u8; 32],
    count_values: u32,
    count_enum_blobs: u32,
}

#[repr(C)]
#[derive(Default)]
struct CreateLease {
    object_ids: u64,
    object_count: u32,
    flags: u32,
    lessee_id: u32,
    fd: u32,
}

#[repr(C)]
#[derive(Default)]
struct RevokeLease {
    lessee_id: u32,
}

const fn drm_iowr<T>(nr: u8) -> u64 {
    iowr(b'd', nr, std::mem::size_of::<T>())
}
const DRM_IOCTL_GEM_CLOSE: u64 = iow(b'd', 0x09, std::mem::size_of::<GemClose>());
const DRM_IOCTL_PRIME_HANDLE_TO_FD: u64 = drm_iowr::<PrimeHandle>(0x2d);
const DRM_IOCTL_MODE_GETRESOURCES: u64 = drm_iowr::<CardRes>(0xa0);
const DRM_IOCTL_MODE_GETCRTC: u64 = drm_iowr::<Crtc>(0xa1);
const DRM_IOCTL_MODE_SETCRTC: u64 = drm_iowr::<Crtc>(0xa2);
const DRM_IOCTL_MODE_GETENCODER: u64 = drm_iowr::<GetEncoder>(0xa6);
const DRM_IOCTL_MODE_GETCONNECTOR: u64 = drm_iowr::<GetConnector>(0xa7);
const DRM_IOCTL_MODE_PAGE_FLIP: u64 = drm_iowr::<PageFlip>(0xb0);
const DRM_IOCTL_MODE_CREATE_DUMB: u64 = drm_iowr::<CreateDumb>(0xb2);
const DRM_IOCTL_MODE_MAP_DUMB: u64 = drm_iowr::<MapDumb>(0xb3);
const DRM_IOCTL_MODE_ADDFB2: u64 = drm_iowr::<FbCmd2>(0xb8);
const DRM_IOCTL_MODE_GETFB2: u64 = drm_iowr::<FbCmd2>(0xce);
const DMA_BUF_IOCTL_SYNC: u64 = iow(b'b', 0, std::mem::size_of::<DmaBufSync>());
const DRM_IOCTL_SET_CLIENT_CAP: u64 = iow(b'd', 0x0d, std::mem::size_of::<SetClientCap>());
const DRM_IOCTL_SET_MASTER: u64 = crate::sys::ioc(0, b'd', 0x1e, 0);
const DRM_IOCTL_MODE_GETPROPERTY: u64 = drm_iowr::<GetProperty>(0xaa);
const DRM_IOCTL_MODE_RMFB: u64 = drm_iowr::<u32>(0xaf);
const DRM_IOCTL_MODE_DESTROY_DUMB: u64 = drm_iowr::<DestroyDumb>(0xb4);
const DRM_IOCTL_MODE_GETPLANERESOURCES: u64 = drm_iowr::<GetPlaneRes>(0xb5);
const DRM_IOCTL_MODE_GETPLANE: u64 = drm_iowr::<GetPlane>(0xb6);
const DRM_IOCTL_MODE_SETPLANE: u64 = drm_iowr::<SetPlane>(0xb7);
const DRM_IOCTL_MODE_OBJ_GETPROPERTIES: u64 = drm_iowr::<ObjGetProps>(0xb9);
const DRM_IOCTL_MODE_CREATE_LEASE: u64 = drm_iowr::<CreateLease>(0xc6);
const DRM_IOCTL_MODE_REVOKE_LEASE: u64 = drm_iowr::<RevokeLease>(0xc9);
const DRM_CLIENT_CAP_UNIVERSAL_PLANES: u64 = 2;
const DRM_MODE_OBJECT_PLANE: u32 = 0xeeeeeeee;
const DRM_PLANE_TYPE_OVERLAY: u64 = 0;
const DRM_PLANE_TYPE_PRIMARY: u64 = 1;
const DRM_PLANE_TYPE_CURSOR: u64 = 2;
const DRM_MODE_TYPE_PREFERRED: u32 = 1 << 3;

const fn fourcc(s: &[u8; 4]) -> u32 {
    s[0] as u32 | (s[1] as u32) << 8 | (s[2] as u32) << 16 | (s[3] as u32) << 24
}
pub const FMT_XRGB8888: u32 = fourcc(b"XR24");
pub const FMT_ARGB8888: u32 = fourcc(b"AR24");
pub const FMT_XBGR8888: u32 = fourcc(b"XB24");
pub const FMT_ABGR8888: u32 = fourcc(b"AB24");
pub const FMT_RGB565: u32 = fourcc(b"RG16");
const DRM_MODE_FB_MODIFIERS: u32 = 2;
const DRM_FORMAT_MOD_LINEAR: u64 = 0;
const DRM_MODE_PAGE_FLIP_EVENT: u32 = 1;
const DRM_MODE_CONNECTED: u32 = 1;
const DMA_BUF_SYNC_READ: u64 = 1;
const DMA_BUF_SYNC_WRITE: u64 = 2;
const DMA_BUF_SYNC_START: u64 = 0;
const DMA_BUF_SYNC_END: u64 = 4;

fn err(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::Other, msg.to_string())
}

fn open_card(n: u32) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_CLOEXEC)
        .open(format!("/dev/dri/card{n}"))
}

fn crtc_ids(fd: RawFd) -> io::Result<Vec<u32>> {
    let mut res = CardRes::default();
    ioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &mut res)?;
    let mut crtcs = vec![0u32; res.count_crtcs as usize];
    let mut res2 = CardRes {
        crtc_id_ptr: crtcs.as_mut_ptr() as u64,
        count_crtcs: res.count_crtcs,
        ..Default::default()
    };
    ioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &mut res2)?;
    crtcs.truncate(res2.count_crtcs.min(res.count_crtcs) as usize);
    Ok(crtcs)
}

/// A shared memory mapping, unmapped on drop
struct Mapping {
    ptr: *mut u8,
    len: usize,
}

impl Mapping {
    fn new(fd: RawFd, len: usize, offset: u64) -> io::Result<Mapping> {
        // SAFETY: a fresh shared mapping of a DRM buffer object; the kernel
        // checks fd, length and offset.
        let ptr = unsafe {
            libc::mmap(
                ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_SHARED,
                fd,
                offset as libc::off_t,
            )
        };
        if ptr == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Mapping { ptr: ptr as *mut u8, len })
    }

    fn bytes(&mut self) -> &mut [u8] {
        // SAFETY: ptr/len describe a live mapping owned by self.
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}

impl Drop for Mapping {
    fn drop(&mut self) {
        // SAFETY: unmapping the mapping created in new().
        unsafe { libc::munmap(self.ptr as *mut libc::c_void, self.len) };
    }
}

fn gem_close(fd: RawFd, handle: u32) {
    let mut gc = GemClose { handle, pad: 0 };
    let _ = ioctl(fd, DRM_IOCTL_GEM_CLOSE, &mut gc);
}

// --- borrowed frame ----------------------------------------------------------

/// The frame another program is showing, mapped for reading and writing
pub struct Borrowed {
    card: File,
    handle: u32,
    dmabuf: Option<File>,
    map: Mapping,
    offset: usize,
    fmt: u32,
    pitch: usize,
    x: usize,
    y: usize,
    pub w: i32,
    pub h: i32,
}

impl Borrowed {
    /// The scanout framebuffer of the first active CRTC of any card
    pub fn open() -> io::Result<Borrowed> {
        let mut last = err("no active display");
        for n in 0..4 {
            let Ok(card) = open_card(n) else { continue };
            match Borrowed::from_card(card) {
                Ok(b) => return Ok(b),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    fn from_card(card: File) -> io::Result<Borrowed> {
        let fd = card.as_raw_fd();
        for id in crtc_ids(fd)? {
            let mut crtc = Crtc { crtc_id: id, ..Default::default() };
            if ioctl(fd, DRM_IOCTL_MODE_GETCRTC, &mut crtc).is_err()
                || crtc.fb_id == 0
                || crtc.mode_valid == 0
            {
                continue;
            }
            let mut fb = FbCmd2 { fb_id: crtc.fb_id, ..Default::default() };
            ioctl(fd, DRM_IOCTL_MODE_GETFB2, &mut fb)?;
            if fb.handles[0] == 0 {
                return Err(err("GETFB2 gave no handle (not root?)"));
            }
            let handle = fb.handles[0];
            let fail = |e: io::Error| {
                gem_close(fd, handle);
                e
            };
            if fb.flags & DRM_MODE_FB_MODIFIERS != 0 && fb.modifier[0] != DRM_FORMAT_MOD_LINEAR {
                return Err(fail(err(&format!(
                    "framebuffer modifier {:#x} not supported",
                    fb.modifier[0]
                ))));
            }
            if ![FMT_XRGB8888, FMT_ARGB8888, FMT_XBGR8888, FMT_ABGR8888, FMT_RGB565]
                .contains(&fb.pixel_format)
            {
                let f = fb.pixel_format.to_le_bytes();
                return Err(fail(err(&format!(
                    "framebuffer format {} not supported",
                    String::from_utf8_lossy(&f)
                ))));
            }
            let len = fb.pitches[0] as usize * fb.height as usize + fb.offsets[0] as usize;
            // Buffers made by KMS (dumb: Mesa's scanout buffers, fbdev)...
            let mut map_dumb = MapDumb { handle, ..Default::default() };
            let (map, dmabuf) = match ioctl(fd, DRM_IOCTL_MODE_MAP_DUMB, &mut map_dumb)
                .and_then(|_| Mapping::new(fd, len, map_dumb.offset))
            {
                Ok(m) => (m, None),
                // ...or imported from elsewhere: through a dma-buf
                Err(_) => {
                    let mut prime = PrimeHandle {
                        handle,
                        flags: (libc::O_RDWR | libc::O_CLOEXEC) as u32,
                        fd: -1,
                    };
                    ioctl(fd, DRM_IOCTL_PRIME_HANDLE_TO_FD, &mut prime).map_err(fail)?;
                    // SAFETY: the kernel just gave us this new descriptor.
                    let f = unsafe { File::from_raw_fd(prime.fd) };
                    let m = Mapping::new(f.as_raw_fd(), len, 0).map_err(fail)?;
                    (m, Some(f))
                }
            };
            let x = crtc.x as usize;
            let y = crtc.y as usize;
            let w = (crtc.mode.hdisplay as u32).min(fb.width.saturating_sub(crtc.x));
            let h = (crtc.mode.vdisplay as u32).min(fb.height.saturating_sub(crtc.y));
            return Ok(Borrowed {
                card,
                handle,
                dmabuf,
                map,
                offset: fb.offsets[0] as usize,
                fmt: fb.pixel_format,
                pitch: fb.pitches[0] as usize,
                x,
                y,
                w: w as i32,
                h: h as i32,
            });
        }
        Err(err("no active CRTC"))
    }

    fn sync(&self, flags: u64) {
        if let Some(f) = &self.dmabuf {
            let mut s = DmaBufSync { flags };
            let _ = ioctl(f.as_raw_fd(), DMA_BUF_IOCTL_SYNC, &mut s);
        }
    }

    /// The frame as it is now
    pub fn read(&mut self) -> Canvas {
        let mut c = Canvas::new(self.w, self.h);
        self.sync(DMA_BUF_SYNC_START | DMA_BUF_SYNC_READ);
        let (fmt, pitch, off, x0, y0, w) = (self.fmt, self.pitch, self.offset, self.x, self.y, self.w as usize);
        let bytes = self.map.bytes();
        for y in 0..c.h as usize {
            let row = &bytes[off + (y0 + y) * pitch..];
            let d = &mut c.px[y * w..(y + 1) * w];
            for (x, p) in d.iter_mut().enumerate() {
                *p = if fmt == FMT_RGB565 {
                    let i = (x0 + x) * 2;
                    let v = u16::from_le_bytes([row[i], row[i + 1]]) as u32;
                    let (r, g, b) = ((v >> 11) & 31, (v >> 5) & 63, v & 31);
                    ((r << 3 | r >> 2) << 16) | ((g << 2 | g >> 4) << 8) | (b << 3 | b >> 2)
                } else {
                    let i = (x0 + x) * 4;
                    let v = u32::from_le_bytes([row[i], row[i + 1], row[i + 2], row[i + 3]]);
                    if fmt == FMT_XBGR8888 || fmt == FMT_ABGR8888 {
                        (v & 0xff00) | (v & 0xff) << 16 | (v >> 16 & 0xff)
                    } else {
                        v & 0xffffff
                    }
                };
            }
        }
        self.sync(DMA_BUF_SYNC_END | DMA_BUF_SYNC_READ);
        c
    }

    /// Show `c` (same size as the frame)
    pub fn write(&mut self, c: &Canvas) {
        self.sync(DMA_BUF_SYNC_START | DMA_BUF_SYNC_WRITE);
        let (fmt, pitch, off, x0, y0, w) = (self.fmt, self.pitch, self.offset, self.x, self.y, self.w as usize);
        let bytes = self.map.bytes();
        for y in 0..(c.h.min(self.h)) as usize {
            let row = &mut bytes[off + (y0 + y) * pitch..];
            let s = &c.px[y * c.w as usize..][..w];
            for (x, &p) in s.iter().enumerate() {
                if fmt == FMT_RGB565 {
                    let v = ((p >> 8 & 0xf800) | (p >> 5 & 0x07e0) | (p >> 3 & 0x1f)) as u16;
                    row[(x0 + x) * 2..][..2].copy_from_slice(&v.to_le_bytes());
                } else {
                    let v = if fmt == FMT_XBGR8888 || fmt == FMT_ABGR8888 {
                        0xff000000 | (p & 0xff00) | (p & 0xff) << 16 | (p >> 16 & 0xff)
                    } else {
                        0xff000000 | p
                    };
                    row[(x0 + x) * 4..][..4].copy_from_slice(&v.to_le_bytes());
                }
            }
        }
        self.sync(DMA_BUF_SYNC_END | DMA_BUF_SYNC_WRITE);
    }
}

impl Drop for Borrowed {
    fn drop(&mut self) {
        gem_close(self.card.as_raw_fd(), self.handle);
    }
}

// --- owned display -----------------------------------------------------------

struct DumbBuffer {
    handle: u32,
    fb_id: u32,
    pitch: usize,
    map: Mapping,
}

impl DumbBuffer {
    /// A w x h dumb buffer of 32-bit `format`, added as a framebuffer and
    /// mapped
    fn new(fd: RawFd, w: u32, h: u32, format: u32) -> io::Result<DumbBuffer> {
        let mut cd = CreateDumb { width: w, height: h, bpp: 32, ..Default::default() };
        ioctl(fd, DRM_IOCTL_MODE_CREATE_DUMB, &mut cd)?;
        let fail = |e: io::Error| {
            let mut d = DestroyDumb { handle: cd.handle };
            let _ = ioctl(fd, DRM_IOCTL_MODE_DESTROY_DUMB, &mut d);
            e
        };
        let mut fb = FbCmd2 { width: w, height: h, pixel_format: format, ..Default::default() };
        fb.handles[0] = cd.handle;
        fb.pitches[0] = cd.pitch;
        ioctl(fd, DRM_IOCTL_MODE_ADDFB2, &mut fb).map_err(fail)?;
        let mut md = MapDumb { handle: cd.handle, ..Default::default() };
        let map = ioctl(fd, DRM_IOCTL_MODE_MAP_DUMB, &mut md)
            .and_then(|_| Mapping::new(fd, cd.size as usize, md.offset))
            .map_err(|e| {
                let mut id = fb.fb_id;
                let _ = ioctl(fd, DRM_IOCTL_MODE_RMFB, &mut id);
                fail(e)
            })?;
        Ok(DumbBuffer { handle: cd.handle, fb_id: fb.fb_id, pitch: cd.pitch as usize, map })
    }

    /// Copy `c` into the buffer as ARGB8888 (premultiplied when `c` has
    /// alpha, opaque otherwise; the X of XRGB is ignored by the hardware)
    fn write(&mut self, c: &Canvas) {
        let pitch = self.pitch;
        let bytes = self.map.bytes();
        let w = c.w as usize;
        let mut row = vec![0u8; w * 4];
        for y in 0..c.h as usize {
            let px = &c.px[y * w..][..w];
            // built in memory, then one copy: the mapping is write-combined
            match &c.alpha {
                Some(al) => {
                    for ((d, &p), &a) in row.chunks_exact_mut(4).zip(px).zip(&al[y * w..][..w]) {
                        d.copy_from_slice(&((a as u32) << 24 | (p & 0xffffff)).to_le_bytes());
                    }
                }
                None => {
                    for (d, &p) in row.chunks_exact_mut(4).zip(px) {
                        d.copy_from_slice(&(0xff000000 | p).to_le_bytes());
                    }
                }
            }
            bytes[y * pitch..][..w * 4].copy_from_slice(&row);
        }
    }

    /// Remove the framebuffer and free the buffer
    fn free(self, fd: RawFd) {
        let mut id = self.fb_id;
        let _ = ioctl(fd, DRM_IOCTL_MODE_RMFB, &mut id);
        drop(self.map);
        let mut d = DestroyDumb { handle: self.handle };
        let _ = ioctl(fd, DRM_IOCTL_MODE_DESTROY_DUMB, &mut d);
    }
}

/// The display owned as DRM master: double buffered, page flipped
pub struct Output {
    card: File,
    crtc_id: u32,
    conn_id: u32,
    mode: ModeInfo,
    bufs: Vec<DumbBuffer>,
    front: usize,
    flip_pending: bool,
    pub w: i32,
    pub h: i32,
}

impl Output {
    /// The display of the lease in AARKOS_DRM_LEASE_FD (contract C11), else
    /// the first connected connector of the first card that has one; in
    /// its preferred (first) mode
    pub fn open() -> io::Result<Output> {
        if let Some(card) = crate::lease::card_from_env() {
            return Output::from_card(card);
        }
        let mut last = err("no connected display");
        for n in 0..4 {
            let Ok(card) = open_card(n) else { continue };
            match Output::from_card(card) {
                Ok(o) => return Ok(o),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    fn from_card(card: File) -> io::Result<Output> {
        let fd = card.as_raw_fd();
        let mut res = CardRes::default();
        ioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &mut res)?;
        let mut crtcs = vec![0u32; res.count_crtcs as usize];
        let mut conns = vec![0u32; res.count_connectors as usize];
        let mut encs = vec![0u32; res.count_encoders as usize];
        let mut res2 = CardRes {
            crtc_id_ptr: crtcs.as_mut_ptr() as u64,
            count_crtcs: res.count_crtcs,
            connector_id_ptr: conns.as_mut_ptr() as u64,
            count_connectors: res.count_connectors,
            encoder_id_ptr: encs.as_mut_ptr() as u64,
            count_encoders: res.count_encoders,
            ..Default::default()
        };
        ioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &mut res2)?;

        for &conn_id in &conns {
            let mut c = GetConnector { connector_id: conn_id, ..Default::default() };
            ioctl(fd, DRM_IOCTL_MODE_GETCONNECTOR, &mut c)?;
            if c.connection != DRM_MODE_CONNECTED || c.count_modes == 0 {
                continue;
            }
            let mut modes = vec![ModeInfo::default(); c.count_modes as usize];
            let mut c2 = GetConnector {
                connector_id: conn_id,
                modes_ptr: modes.as_mut_ptr() as u64,
                count_modes: c.count_modes,
                ..Default::default()
            };
            ioctl(fd, DRM_IOCTL_MODE_GETCONNECTOR, &mut c2)?;
            let mode = modes[0];
            // the CRTC of its current encoder, else the first one
            let mut crtc_id = crtcs.first().copied().ok_or_else(|| err("no CRTC"))?;
            if c2.encoder_id != 0 {
                let mut e = GetEncoder { encoder_id: c2.encoder_id, ..Default::default() };
                if ioctl(fd, DRM_IOCTL_MODE_GETENCODER, &mut e).is_ok() && e.crtc_id != 0 {
                    crtc_id = e.crtc_id;
                }
            }
            let (w, h) = (mode.hdisplay as u32, mode.vdisplay as u32);
            let mut bufs = Vec::new();
            for _ in 0..2 {
                bufs.push(DumbBuffer::new(fd, w, h, FMT_XRGB8888)?);
            }
            let mut conn = conn_id;
            let mut set = Crtc {
                set_connectors_ptr: &mut conn as *mut u32 as u64,
                count_connectors: 1,
                crtc_id,
                fb_id: bufs[0].fb_id,
                mode_valid: 1,
                mode,
                ..Default::default()
            };
            ioctl(fd, DRM_IOCTL_MODE_SETCRTC, &mut set)?;
            return Ok(Output {
                card,
                crtc_id,
                conn_id,
                mode,
                bufs,
                front: 0,
                flip_pending: false,
                w: w as i32,
                h: h as i32,
            });
        }
        Err(err("no connected display"))
    }

    /// Wait for the page flip asked by the previous present()
    fn wait_flip(&mut self) {
        if !self.flip_pending {
            return;
        }
        let mut buf = [0u8; 1024];
        let mut pfd = libc::pollfd { fd: self.card.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: one valid pollfd. At most 100 ms: never hang on a lost event.
        if unsafe { libc::poll(&mut pfd, 1, 100) } > 0 {
            let _ = self.card.read(&mut buf);
        }
        self.flip_pending = false;
    }

    /// Show `c` at the next vertical blank
    pub fn present(&mut self, c: &Canvas) {
        self.wait_flip();
        let back = 1 - self.front;
        let (w, h) = (self.w.min(c.w) as usize, self.h.min(c.h) as usize);
        let b = &mut self.bufs[back];
        let pitch = b.pitch;
        let bytes = b.map.bytes();
        for y in 0..h {
            let src = &c.px[y * c.w as usize..][..w];
            let dst = &mut bytes[y * pitch..][..w * 4];
            for (d, s) in dst.chunks_exact_mut(4).zip(src) {
                d.copy_from_slice(&s.to_le_bytes());
            }
        }
        let mut flip = PageFlip {
            crtc_id: self.crtc_id,
            fb_id: self.bufs[back].fb_id,
            flags: DRM_MODE_PAGE_FLIP_EVENT,
            ..Default::default()
        };
        if ioctl(self.card.as_raw_fd(), DRM_IOCTL_MODE_PAGE_FLIP, &mut flip).is_ok() {
            self.flip_pending = true;
        } else {
            // no page flip (driver without it): set the CRTC
            let mut conn = self.conn_id;
            let mut set = Crtc {
                set_connectors_ptr: &mut conn as *mut u32 as u64,
                count_connectors: 1,
                crtc_id: self.crtc_id,
                fb_id: self.bufs[back].fb_id,
                mode_valid: 1,
                mode: self.mode,
                ..Default::default()
            };
            let _ = ioctl(self.card.as_raw_fd(), DRM_IOCTL_MODE_SETCRTC, &mut set);
        }
        self.front = back;
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.wait_flip();
    }
}

// --- the display owner (r36s-sysmenu) ----------------------------------------

/// The planes the master keeps for itself on the CRTC (contract C12)
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Plane {
    /// full-screen menus (WIN1 on the R36S)
    Overlay,
    /// pop-ups (WIN2): its updates never make a lessee's page flip fail
    Cursor,
}

/// A plane with its two ARGB buffers: one is drawn while the other may
/// still be scanned out
struct PlaneBufs {
    id: u32,
    bufs: Vec<DumbBuffer>,
    size: (i32, i32),
    next: usize,
}

/// The display held as DRM master for the whole session: it lends the
/// connector, the CRTC and the primary plane to the program on screen
/// (DRM leases, contract C10), shows frames of its own on the primary plane
/// between leases, and draws on the overlay and cursor planes, which are
/// never leased.
pub struct Master {
    card: File,
    crtc_id: u32,
    conn_id: u32,
    mode: ModeInfo,
    primary: u32,
    planes: [Option<PlaneBufs>; 2],
    frame: Option<DumbBuffer>,
    pub w: i32,
    pub h: i32,
}

/// A plane: id, "type" property, possible CRTCs, formats
type PlaneInfo = (u32, u64, u32, Vec<u32>);

fn plane_list(fd: RawFd) -> io::Result<Vec<PlaneInfo>> {
    let mut pr = GetPlaneRes::default();
    ioctl(fd, DRM_IOCTL_MODE_GETPLANERESOURCES, &mut pr)?;
    let mut ids = vec![0u32; pr.count_planes as usize];
    let mut pr2 = GetPlaneRes { plane_id_ptr: ids.as_mut_ptr() as u64, count_planes: pr.count_planes, pad: 0 };
    ioctl(fd, DRM_IOCTL_MODE_GETPLANERESOURCES, &mut pr2)?;
    ids.truncate(pr2.count_planes.min(pr.count_planes) as usize);
    let mut out = Vec::new();
    for id in ids {
        let mut p = GetPlane { plane_id: id, ..Default::default() };
        ioctl(fd, DRM_IOCTL_MODE_GETPLANE, &mut p)?;
        let mut formats = vec![0u32; p.count_format_types as usize];
        let mut p2 = GetPlane {
            plane_id: id,
            count_format_types: p.count_format_types,
            format_type_ptr: formats.as_mut_ptr() as u64,
            ..Default::default()
        };
        ioctl(fd, DRM_IOCTL_MODE_GETPLANE, &mut p2)?;
        formats.truncate(p2.count_format_types.min(p.count_format_types) as usize);
        let ty = plane_type(fd, id).unwrap_or(DRM_PLANE_TYPE_OVERLAY);
        out.push((id, ty, p2.possible_crtcs, formats));
    }
    Ok(out)
}

/// The "type" property of a plane (needs UNIVERSAL_PLANES)
fn plane_type(fd: RawFd, id: u32) -> Option<u64> {
    let mut op = ObjGetProps { obj_id: id, obj_type: DRM_MODE_OBJECT_PLANE, ..Default::default() };
    ioctl(fd, DRM_IOCTL_MODE_OBJ_GETPROPERTIES, &mut op).ok()?;
    let n = op.count_props as usize;
    let (mut props, mut values) = (vec![0u32; n], vec![0u64; n]);
    let mut op2 = ObjGetProps {
        props_ptr: props.as_mut_ptr() as u64,
        prop_values_ptr: values.as_mut_ptr() as u64,
        count_props: op.count_props,
        obj_id: id,
        obj_type: DRM_MODE_OBJECT_PLANE,
        pad: 0,
    };
    ioctl(fd, DRM_IOCTL_MODE_OBJ_GETPROPERTIES, &mut op2).ok()?;
    let n = n.min(op2.count_props as usize);
    (0..n).find_map(|i| {
        let mut gp = GetProperty { prop_id: props[i], ..Default::default() };
        ioctl(fd, DRM_IOCTL_MODE_GETPROPERTY, &mut gp).ok()?;
        let end = gp.name.iter().position(|&b| b == 0).unwrap_or(32);
        (&gp.name[..end] == b"type").then_some(values[i])
    })
}

impl Master {
    /// Take the first card with a connected display as DRM master: fails
    /// when another program is master
    pub fn open() -> io::Result<Master> {
        let mut last = err("no connected display");
        for n in 0..4 {
            let Ok(card) = open_card(n) else { continue };
            match Master::from_card(card) {
                Ok(m) => return Ok(m),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    fn from_card(card: File) -> io::Result<Master> {
        let fd = card.as_raw_fd();
        let mut res = CardRes::default();
        ioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &mut res)?;
        if res.count_crtcs == 0 || res.count_connectors == 0 {
            return Err(err("no KMS display on this card"));
        }
        // every plane must be visible to keep some for ourselves: without
        // the cap a lease would take the cursor plane too (drm_lease.c)
        let mut cap = SetClientCap { capability: DRM_CLIENT_CAP_UNIVERSAL_PLANES, value: 1 };
        ioctl(fd, DRM_IOCTL_SET_CLIENT_CAP, &mut cap)?;
        // the first opener is master already; this fails if someone else is
        crate::sys::ioctl_int(fd, DRM_IOCTL_SET_MASTER, 0)
            .map_err(|e| err(&format!("not DRM master ({e}): another program holds the display")))?;

        let mut crtcs = vec![0u32; res.count_crtcs as usize];
        let mut conns = vec![0u32; res.count_connectors as usize];
        let mut res2 = CardRes {
            crtc_id_ptr: crtcs.as_mut_ptr() as u64,
            count_crtcs: res.count_crtcs,
            connector_id_ptr: conns.as_mut_ptr() as u64,
            count_connectors: res.count_connectors,
            ..Default::default()
        };
        ioctl(fd, DRM_IOCTL_MODE_GETRESOURCES, &mut res2)?;
        for &conn_id in &conns {
            let mut c = GetConnector { connector_id: conn_id, ..Default::default() };
            ioctl(fd, DRM_IOCTL_MODE_GETCONNECTOR, &mut c)?;
            if c.connection != DRM_MODE_CONNECTED || c.count_modes == 0 {
                continue;
            }
            let mut modes = vec![ModeInfo::default(); c.count_modes as usize];
            let mut encs = vec![0u32; c.count_encoders as usize];
            let mut c2 = GetConnector {
                connector_id: conn_id,
                modes_ptr: modes.as_mut_ptr() as u64,
                count_modes: c.count_modes,
                encoders_ptr: encs.as_mut_ptr() as u64,
                count_encoders: c.count_encoders,
                ..Default::default()
            };
            ioctl(fd, DRM_IOCTL_MODE_GETCONNECTOR, &mut c2)?;
            modes.truncate(c2.count_modes.min(c.count_modes) as usize);
            encs.truncate(c2.count_encoders.min(c.count_encoders) as usize);
            if modes.is_empty() {
                continue;
            }
            // the CRTC lit now (fbdev, the splash), else the first one the
            // connector's encoders can drive
            let mut crtc_id = 0;
            if c2.encoder_id != 0 {
                let mut e = GetEncoder { encoder_id: c2.encoder_id, ..Default::default() };
                if ioctl(fd, DRM_IOCTL_MODE_GETENCODER, &mut e).is_ok() {
                    crtc_id = e.crtc_id;
                }
            }
            for &enc in &encs {
                if crtc_id != 0 {
                    break;
                }
                let mut e = GetEncoder { encoder_id: enc, ..Default::default() };
                if ioctl(fd, DRM_IOCTL_MODE_GETENCODER, &mut e).is_ok() {
                    crtc_id = crtcs
                        .iter()
                        .enumerate()
                        .find(|(i, _)| e.possible_crtcs & (1 << i) != 0)
                        .map_or(0, |(_, &id)| id);
                }
            }
            let Some(idx) = crtcs.iter().position(|&id| id == crtc_id && id != 0) else { continue };
            let mut cur = Crtc { crtc_id, ..Default::default() };
            let _ = ioctl(fd, DRM_IOCTL_MODE_GETCRTC, &mut cur);
            let mode = if cur.mode_valid != 0 {
                cur.mode
            } else {
                *modes.iter().find(|m| m.type_ & DRM_MODE_TYPE_PREFERRED != 0).unwrap_or(&modes[0])
            };
            let (mut primary, mut overlay, mut cursor) = (0, None, None);
            for (id, ty, possible, formats) in plane_list(fd)? {
                if possible & (1 << idx) == 0 {
                    continue;
                }
                let argb = formats.contains(&FMT_ARGB8888);
                match ty {
                    DRM_PLANE_TYPE_PRIMARY if primary == 0 => primary = id,
                    DRM_PLANE_TYPE_OVERLAY if argb && overlay.is_none() => overlay = Some(id),
                    DRM_PLANE_TYPE_CURSOR if argb && cursor.is_none() => cursor = Some(id),
                    _ => {}
                }
            }
            if primary == 0 {
                return Err(err("no primary plane"));
            }
            let pb = |id| PlaneBufs { id, bufs: Vec::new(), size: (0, 0), next: 0 };
            return Ok(Master {
                card,
                crtc_id,
                conn_id,
                mode,
                primary,
                planes: [overlay.map(pb), cursor.map(pb)],
                frame: None,
                w: mode.hdisplay as i32,
                h: mode.vdisplay as i32,
            });
        }
        Err(err("no connected display"))
    }

    fn fd(&self) -> RawFd {
        self.card.as_raw_fd()
    }

    /// The id of a plane we keep, if the card has it
    pub fn plane_id(&self, p: Plane) -> Option<u32> {
        self.planes[p as usize].as_ref().map(|b| b.id)
    }

    /// A lease of connector + CRTC + primary plane: its fd (O_CLOEXEC)
    /// and lessee id
    pub fn create_lease(&self) -> io::Result<(File, u32)> {
        let objs = [self.conn_id, self.crtc_id, self.primary];
        let mut cl = CreateLease {
            object_ids: objs.as_ptr() as u64,
            object_count: objs.len() as u32,
            flags: libc::O_CLOEXEC as u32,
            ..Default::default()
        };
        ioctl(self.fd(), DRM_IOCTL_MODE_CREATE_LEASE, &mut cl)?;
        // SAFETY: the kernel just gave us this new descriptor.
        Ok((unsafe { File::from_raw_fd(cl.fd as RawFd) }, cl.lessee_id))
    }

    /// End a lease: the lessee's KMS calls fail from now on
    pub fn revoke_lease(&self, lessee: u32) -> io::Result<()> {
        let mut rl = RevokeLease { lessee_id: lessee };
        ioctl(self.fd(), DRM_IOCTL_MODE_REVOKE_LEASE, &mut rl)
    }

    /// Show `c` (screen sized) on the primary plane: between leases, and
    /// the splash when the system goes down
    pub fn show_frame(&mut self, c: &Canvas) -> io::Result<()> {
        let fd = self.fd();
        if self.frame.is_none() {
            self.frame = Some(DumbBuffer::new(fd, self.w as u32, self.h as u32, FMT_XRGB8888)?);
        }
        let f = self.frame.as_mut().expect("frame buffer");
        if c.w == self.w && c.h == self.h {
            f.write(c);
        }
        let mut conn = self.conn_id;
        let mut set = Crtc {
            set_connectors_ptr: &mut conn as *mut u32 as u64,
            count_connectors: 1,
            crtc_id: self.crtc_id,
            fb_id: f.fb_id,
            mode_valid: 1,
            mode: self.mode,
            ..Default::default()
        };
        ioctl(fd, DRM_IOCTL_MODE_SETCRTC, &mut set)
    }

    /// Show `c` on plane `p` with its top-left corner at x,y (legacy
    /// SETPLANE). A canvas with alpha is blended by the display controller
    /// (premultiplied ARGB8888); one without is opaque. The plane can't
    /// scale: the canvas is shown at its size, cut to the screen.
    pub fn show(&mut self, p: Plane, c: &Canvas, x: i32, y: i32) -> io::Result<()> {
        let fd = self.fd();
        let (crtc_id, sw, sh) = (self.crtc_id, self.w, self.h);
        let pb = self.planes[p as usize].as_mut().ok_or_else(|| err("no such plane"))?;
        let (x, y) = (x.clamp(0, sw - 1), y.clamp(0, sh - 1));
        let cut;
        let c = if c.w > sw - x || c.h > sh - y {
            cut = c.crop(0, 0, sw - x, sh - y);
            &cut
        } else {
            c
        };
        if c.w <= 0 || c.h <= 0 {
            return Err(err("empty canvas"));
        }
        if pb.size != (c.w, c.h) {
            for b in pb.bufs.drain(..) {
                b.free(fd);
            }
            pb.size = (0, 0);
            for _ in 0..2 {
                pb.bufs.push(DumbBuffer::new(fd, c.w as u32, c.h as u32, FMT_ARGB8888)?);
            }
            pb.size = (c.w, c.h);
            pb.next = 0;
        }
        // the buffer not on screen: SETPLANE returns once the previous one
        // has been replaced, so it is free by the next call
        let b = &mut pb.bufs[pb.next];
        b.write(c);
        let mut sp = SetPlane {
            plane_id: pb.id,
            crtc_id,
            fb_id: b.fb_id,
            crtc_x: x,
            crtc_y: y,
            crtc_w: c.w as u32,
            crtc_h: c.h as u32,
            src_w: (c.w as u32) << 16,
            src_h: (c.h as u32) << 16,
            ..Default::default()
        };
        ioctl(fd, DRM_IOCTL_MODE_SETPLANE, &mut sp)?;
        pb.next = 1 - pb.next;
        Ok(())
    }

    /// Turn plane `p` off
    pub fn hide(&mut self, p: Plane) -> io::Result<()> {
        let id = self.plane_id(p).ok_or_else(|| err("no such plane"))?;
        let mut sp = SetPlane { plane_id: id, ..Default::default() };
        ioctl(self.fd(), DRM_IOCTL_MODE_SETPLANE, &mut sp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ioctl_structs_match_the_kernel() {
        // sizes from include/uapi/drm/drm.h, drm_mode.h (64-bit)
        assert_eq!(std::mem::size_of::<SetClientCap>(), 16);
        assert_eq!(std::mem::size_of::<GetPlaneRes>(), 16);
        assert_eq!(std::mem::size_of::<GetPlane>(), 32);
        assert_eq!(std::mem::size_of::<SetPlane>(), 48);
        assert_eq!(std::mem::size_of::<ObjGetProps>(), 32);
        assert_eq!(std::mem::size_of::<GetProperty>(), 64);
        assert_eq!(std::mem::size_of::<CreateLease>(), 24);
        assert_eq!(DRM_IOCTL_MODE_CREATE_LEASE, 0xc01864c6);
        assert_eq!(DRM_IOCTL_MODE_REVOKE_LEASE, 0xc00464c9);
        assert_eq!(DRM_IOCTL_MODE_SETPLANE, 0xc03064b7);
        assert_eq!(DRM_IOCTL_SET_MASTER, 0x641e);
    }
}
