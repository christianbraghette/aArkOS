// SPDX-License-Identifier: GPL-3.0-or-later
//! The display, owned by the daemon (docs/contracts.md).
//!
//! Lease mode: r36s-sysmenu is DRM master for the whole session. The
//! program on screen (Home, RetroArch) gets connector + CRTC + primary
//! plane as a DRM lease through /run/r36s/display.sock (contract C10); the
//! menus go on the overlay plane and the volume pop-up on the cursor plane,
//! which the daemon keeps. Between leases the daemon shows the boot splash
//! on the primary plane (at boot until Home, while a game starts, when
//! going down); NIGHT if the splash can't be read.
//!
//! Borrow mode (no master, or a card without those planes, as QEMU's
//! bochs): the Phase 2 way, tty1 paused and its frame borrowed
//! (overlay.rs).

use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::{Duration, Instant};

use ui::draw::Canvas;
use ui::kms::{Master, Plane};
use ui::log;
use ui::theme::NIGHT;

use crate::STAGE;

pub const SOCKET: &str = "/run/r36s/display.sock";
/// how long the pop-up stays after the last key
pub const POPUP: Duration = Duration::from_secs(1);

/// A client of the socket; `lessee`: it holds the current lease
struct Conn {
    s: UnixStream,
    buf: Vec<u8>,
    pid: i32,
    lessee: Option<u32>,
}

pub struct Leases {
    pub master: Master,
    listener: UnixListener,
    conns: Vec<Conn>,
    /// listener + connections
    ep: OwnedFd,
    /// `ep` + the command FIFO
    ep_cmds: Option<OwnedFd>,
    /// the pop-up is on the cursor plane until then
    popup_until: Option<Instant>,
    /// the performance overlay (perf.rs): on the cursor plane whenever the
    /// pop-up is not
    hud: Option<(Canvas, i32, i32)>,
    /// the screen between leases (the splash), loaded once
    idle: Canvas,
}

/// Who draws where: see the module notes
pub struct Display {
    pub leases: Option<Leases>,
}

fn epoll() -> io::Result<OwnedFd> {
    // SAFETY: plain syscall; the fd is owned from here on.
    let fd = unsafe { libc::epoll_create1(libc::EPOLL_CLOEXEC) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a new descriptor that nothing else owns.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

fn ep_ctl(ep: &OwnedFd, op: i32, fd: RawFd) {
    let mut ev = libc::epoll_event { events: (libc::EPOLLIN | libc::EPOLLHUP) as u32, u64: fd as u64 };
    // SAFETY: valid epoll fd and event; errors (fd already gone) don't matter.
    unsafe { libc::epoll_ctl(ep.as_raw_fd(), op, fd, &mut ev) };
}

/// The pid at the other end of a unix socket
fn peer_pid(s: &UnixStream) -> i32 {
    // SAFETY: getsockopt into a properly sized ucred.
    unsafe {
        let mut cr: libc::ucred = std::mem::zeroed();
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        if libc::getsockopt(
            s.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            &mut cr as *mut _ as *mut libc::c_void,
            &mut len,
        ) == 0
        {
            cr.pid
        } else {
            -1
        }
    }
}

/// Send one byte `b` with `fd` attached (SCM_RIGHTS)
fn send_fd(s: &UnixStream, b: u8, fd: RawFd) -> io::Result<()> {
    let mut byte = [b];
    let mut iov = libc::iovec { iov_base: byte.as_mut_ptr() as *mut libc::c_void, iov_len: 1 };
    // room for one cmsghdr with one int, u64-aligned
    let mut space = [0u64; 4];
    // SAFETY: msghdr/cmsg built by the libc macros inside `space`, which is
    // large enough for CMSG_SPACE(sizeof(int)).
    unsafe {
        let mut msg: libc::msghdr = std::mem::zeroed();
        msg.msg_iov = &mut iov;
        msg.msg_iovlen = 1;
        msg.msg_control = space.as_mut_ptr() as *mut libc::c_void;
        msg.msg_controllen = libc::CMSG_SPACE(std::mem::size_of::<RawFd>() as u32) as _;
        let cm = libc::CMSG_FIRSTHDR(&msg);
        (*cm).cmsg_level = libc::SOL_SOCKET;
        (*cm).cmsg_type = libc::SCM_RIGHTS;
        (*cm).cmsg_len = libc::CMSG_LEN(std::mem::size_of::<RawFd>() as u32) as _;
        std::ptr::write_unaligned(libc::CMSG_DATA(cm) as *mut RawFd, fd);
        if libc::sendmsg(s.as_raw_fd(), &msg, libc::MSG_NOSIGNAL) < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// The screen between leases: the boot splash (at boot until Home, while a
/// game starts, when going down), NIGHT if it can't be read; with a
/// message under the emblem when going down
fn idle_frame(w: i32, h: i32, msg: Option<&str>) -> Canvas {
    let mut c = Canvas::new(w, h);
    match crate::splash(msg) {
        Some(img) => c.blit_scaled(&img, 0, 0, w, h),
        None => c.clear(NIGHT),
    }
    c
}

impl Leases {
    fn open() -> Result<Leases, String> {
        let master = Master::open().map_err(|e| e.to_string())?;
        let (Some(ov), Some(cur)) = (master.plane_id(Plane::Overlay), master.plane_id(Plane::Cursor)) else {
            // dropping `master` closes the card: no longer master
            return Err(format!(
                "no {} plane for menus and pop-ups",
                if master.plane_id(Plane::Overlay).is_none() { "overlay" } else { "cursor" }
            ));
        };
        let path = std::env::var("AARKOS_DISPLAY_SOCK").unwrap_or_else(|_| SOCKET.to_string());
        if let Some(dir) = std::path::Path::new(&path).parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // a socket left by a previous run (crash) would refuse the bind
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).map_err(|e| format!("{path}: {e}"))?;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("{path}: {e}"))?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let ep = epoll().map_err(|e| e.to_string())?;
        ep_ctl(&ep, libc::EPOLL_CTL_ADD, listener.as_raw_fd());
        log::log(STAGE, &format!("display: lease mode (planes overlay {ov}, cursor {cur})"));
        let mut l = Leases {
            master,
            listener,
            conns: Vec::new(),
            ep,
            ep_cmds: None,
            popup_until: None,
            hud: None,
            idle: Canvas::new(0, 0),
        };
        l.idle = idle_frame(l.master.w, l.master.h, None);
        l.show_idle();
        Ok(l)
    }

    fn show_idle(&mut self) {
        if let Err(e) = self.master.show_frame(&self.idle) {
            log::log(STAGE, &format!("display: cannot show the idle frame: {e}"));
        }
    }

    /// The current lessee, if any
    fn lessee(&self) -> Option<u32> {
        self.conns.iter().find_map(|c| c.lessee)
    }

    fn revoke(&mut self, why: &str) {
        for c in &mut self.conns {
            if let Some(id) = c.lessee.take() {
                let r = self.master.revoke_lease(id);
                let r = revoke_note(r);
                log::log(STAGE, &format!("display: lease {id} of pid {} revoked: {why}{r}", c.pid));
            }
        }
    }

    fn grant(&mut self, i: usize) {
        if self.lessee().is_some() {
            self.revoke("a new lease was asked");
        }
        let pid = self.conns[i].pid;
        match self.master.create_lease() {
            Ok((fd, id)) => match send_fd(&self.conns[i].s, b'L', fd.as_raw_fd()) {
                Ok(()) => {
                    self.conns[i].lessee = Some(id);
                    log::log(STAGE, &format!("display: lease {id} granted to pid {pid}"));
                }
                Err(e) => {
                    log::log(STAGE, &format!("display: cannot send the lease to pid {pid}: {e}"));
                    let _ = self.master.revoke_lease(id);
                }
            },
            Err(e) => {
                log::log(STAGE, &format!("display: cannot create a lease for pid {pid}: {e}"));
                let _ = (&self.conns[i].s).write_all(format!("E{e}\n").as_bytes());
            }
        }
    }

    /// Accept new clients and answer the requests waiting (never blocks)
    fn service(&mut self) {
        while let Ok((s, _)) = self.listener.accept() {
            let _ = s.set_nonblocking(true);
            ep_ctl(&self.ep, libc::EPOLL_CTL_ADD, s.as_raw_fd());
            let pid = peer_pid(&s);
            self.conns.push(Conn { s, buf: Vec::new(), pid, lessee: None });
        }
        let mut i = 0;
        while i < self.conns.len() {
            let mut eof = false;
            let mut tmp = [0u8; 256];
            loop {
                match (&self.conns[i].s).read(&mut tmp) {
                    Ok(0) => {
                        eof = true;
                        break;
                    }
                    Ok(n) => self.conns[i].buf.extend_from_slice(&tmp[..n]),
                    Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => {
                        eof = true;
                        break;
                    }
                }
            }
            while let Some(nl) = self.conns[i].buf.iter().position(|&b| b == b'\n') {
                let line: Vec<u8> = self.conns[i].buf.drain(..=nl).collect();
                match String::from_utf8_lossy(&line).trim() {
                    "lease" => self.grant(i),
                    "" => {}
                    other => {
                        let _ = (&self.conns[i].s).write_all(format!("Eunknown request \"{other}\"\n").as_bytes());
                    }
                }
            }
            if eof {
                let c = self.conns.remove(i);
                ep_ctl(&self.ep, libc::EPOLL_CTL_DEL, c.s.as_raw_fd());
                if let Some(id) = c.lessee {
                    let r = self.master.revoke_lease(id);
                    let r = revoke_note(r);
                    log::log(STAGE, &format!("display: lease {id} of pid {} revoked: client gone{r}", c.pid));
                    self.show_idle();
                }
                continue;
            }
            i += 1;
        }
    }
}

impl Display {
    /// Lease mode if possible, else borrow mode; logs which
    pub fn open() -> Display {
        match Leases::open() {
            Ok(l) => Display { leases: Some(l) },
            Err(why) => {
                log::log(STAGE, &format!("display: borrow mode ({why})"));
                Display { leases: None }
            }
        }
    }

    /// Wake Sys::next for the FIFO `fifo` too (lease mode: one epoll for both)
    pub fn add_fifo(&mut self, fifo: RawFd) {
        if let Some(l) = &mut self.leases {
            if let Ok(ep) = epoll() {
                ep_ctl(&ep, libc::EPOLL_CTL_ADD, fifo);
                ep_ctl(&ep, libc::EPOLL_CTL_ADD, l.ep.as_raw_fd());
                l.ep_cmds = Some(ep);
            }
        }
    }

    /// The fd that wakes the daemon's input wait: the socket's (and the
    /// FIFO's when `cmds`)
    pub fn wake_fd(&self, cmds: bool, fifo: Option<RawFd>) -> Option<RawFd> {
        match &self.leases {
            Some(l) if cmds => l.ep_cmds.as_ref().map(|e| e.as_raw_fd()).or(fifo),
            Some(l) => Some(l.ep.as_raw_fd()),
            None if cmds => fifo,
            None => None,
        }
    }

    /// When `tick` is next due
    pub fn deadline(&self) -> Option<Instant> {
        self.leases.as_ref().and_then(|l| l.popup_until)
    }

    /// Serve the socket, take the pop-up away when its time is up
    pub fn tick(&mut self) {
        let Some(l) = &mut self.leases else { return };
        l.service();
        if l.popup_until.is_some_and(|t| Instant::now() >= t) {
            l.popup_until = None;
            // the performance overlay comes back in its place
            let r = match &l.hud {
                Some((c, x, y)) => l.master.show(Plane::Cursor, c, *x, *y),
                None => l.master.hide(Plane::Cursor),
            };
            if let Err(e) = r {
                log::log(STAGE, &format!("display: after the pop-up: {e}"));
            }
        }
    }

    /// The pid holding the lease (the program on screen), if any
    pub fn lessee_pid(&self) -> Option<i32> {
        let l = self.leases.as_ref()?;
        l.conns.iter().find(|c| c.lessee.is_some()).map(|c| c.pid)
    }

    /// Put the performance overlay on the cursor plane, or take it away
    /// (None); while the pop-up is there it waits for it. Lease mode only.
    pub fn hud(&mut self, hud: Option<(Canvas, i32, i32)>) -> io::Result<()> {
        let Some(l) = &mut self.leases else { return Ok(()) };
        let had = l.hud.is_some();
        l.hud = hud;
        if l.popup_until.is_some() {
            return Ok(());
        }
        match &l.hud {
            Some((c, x, y)) => l.master.show(Plane::Cursor, c, *x, *y),
            None if had => l.master.hide(Plane::Cursor),
            None => Ok(()),
        }
    }

    /// Show `c` on the cursor plane at x,y for POPUP (lease mode only)
    pub fn popup(&mut self, c: &Canvas, x: i32, y: i32) -> io::Result<()> {
        let l = self.leases.as_mut().ok_or_else(|| io::Error::other("borrow mode"))?;
        l.master.show(Plane::Cursor, c, x, y)?;
        l.popup_until = Some(Instant::now() + POPUP);
        Ok(())
    }

    /// Take the pop-up (and the performance overlay) away now (before
    /// sleeping)
    pub fn popup_off(&mut self) {
        if let Some(l) = &mut self.leases {
            let hud = l.hud.take().is_some();
            if l.popup_until.take().is_some() || hud {
                let _ = l.master.hide(Plane::Cursor);
            }
        }
    }

    /// The system goes down: no more leases, the splash on screen. False
    /// in borrow mode.
    /// Cover the screen with the splash on the overlay plane at once, over a
    /// game that is still quitting (it saves its state first). False in
    /// borrow mode.
    pub fn cover(&mut self) -> bool {
        let Some(l) = &mut self.leases else { return false };
        let _ = l.master.hide(Plane::Cursor);
        l.popup_until = None;
        l.hud = None;
        match l.master.show(Plane::Overlay, &l.idle, 0, 0) {
            Ok(()) => true,
            Err(e) => {
                log::log(STAGE, &format!("display: cannot cover the screen: {e}"));
                false
            }
        }
    }

    /// The message of the splash that cover() and splash() show from now
    /// on (lease mode; borrow mode draws its own)
    pub fn message(&mut self, msg: Option<&str>) {
        if let Some(l) = &mut self.leases {
            l.idle = idle_frame(l.master.w, l.master.h, msg);
        }
    }

    pub fn splash(&mut self) -> bool {
        let Some(l) = &mut self.leases else { return false };
        l.revoke("going down");
        let _ = l.master.hide(Plane::Overlay);
        let _ = l.master.hide(Plane::Cursor);
        l.popup_until = None;
        l.hud = None;
        l.show_idle();
        true
    }
}


/// What a revoke result adds to the log line: the kernel ends a lease by
/// itself when the lessee has closed every fd (ENOENT then)
fn revoke_note(r: io::Result<()>) -> String {
    match r {
        Ok(()) => String::new(),
        Err(e) if e.raw_os_error() == Some(libc::ENOENT) => " (already ended)".to_string(),
        Err(e) => format!(" ({e})"),
    }
}
