// SPDX-License-Identifier: GPL-3.0-or-later
//! aarkos-lease-run <command> [args...]: run a command on a DRM lease from
//! r36s-sysmenu (contracts C10 and C11, docs/plan-phase3.md).
//!
//! 1. connect to /run/r36s/display.sock, send `lease\n`;
//! 2. the reply is `L` + the lease fd (SCM_RIGHTS), or `E<message>\n`;
//! 3. clear FD_CLOEXEC on the lease fd and on the socket: the command
//!    inherits both. The daemon revokes the lease when the socket closes,
//!    i.e. when the command (and anything that inherited it) exits;
//! 4. AARKOS_DRM_LEASE_FD=<fd> (static programs: ui::lease::card_from_env)
//!    and libaarkos-lease.so first in LD_PRELOAD (dynamic programs that
//!    open /dev/dri/card0 themselves, i.e. RetroArch);
//! 5. exec the command.
//!
//! Any failure (no daemon, error reply, no answer in 2 s) is logged and the
//! command runs unchanged: it then opens card0 itself, as in Phase 2.

use std::ffi::{OsStr, OsString};
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{exit, Command};
use std::time::Duration;

use ui::log::log;

const SOCKET: &str = "/run/r36s/display.sock";
const SHIM: &str = "/usr/lib/libaarkos-lease.so";
const TIMEOUT: Duration = Duration::from_secs(2);

fn main() {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    if args.is_empty() || args[0].is_empty() {
        eprintln!("usage: aarkos-lease-run <command> [args...]");
        exit(2);
    }
    let name = Path::new(&args[0]).file_name().unwrap_or(&args[0]).to_string_lossy().into_owned();
    let mut cmd = Command::new(&args[0]);
    cmd.args(&args[1..]);
    match request(Path::new(SOCKET)) {
        Ok((sock, lease)) => {
            // Both must survive exec; the fds are leaked on purpose
            let (sock, lease) = (sock.into_raw_fd(), lease.into_raw_fd());
            match clear_cloexec(sock).and_then(|_| clear_cloexec(lease)) {
                Ok(()) => {
                    cmd.env(ui::lease::ENV, lease.to_string());
                    if Path::new(SHIM).exists() {
                        cmd.env("LD_PRELOAD", preload(std::env::var_os("LD_PRELOAD").as_deref()));
                    }
                }
                Err(e) => log("lease", &format!("{name} without a lease: fcntl: {e}")),
            }
        }
        Err(e) => log("lease", &format!("{name} without a lease: {e}")),
    }
    // exec only returns on failure
    let e = cmd.exec();
    log("lease", &format!("cannot run {name}: {e}"));
    eprintln!("aarkos-lease-run: {}: {e}", args[0].to_string_lossy());
    exit(127);
}

/// LD_PRELOAD with the shim first (once)
fn preload(old: Option<&OsStr>) -> OsString {
    let mut v = OsString::from(SHIM);
    if let Some(old) = old {
        let rest: Vec<&[u8]> = old
            .as_bytes()
            .split(|&b| b == b':' || b == b' ')
            .filter(|p| !p.is_empty() && *p != SHIM.as_bytes())
            .collect();
        for p in rest {
            v.push(":");
            v.push(OsStr::from_bytes(p));
        }
    }
    v
}

fn clear_cloexec(fd: RawFd) -> io::Result<()> {
    // SAFETY: plain fcntl on an fd we own.
    let fl = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    if fl < 0 || unsafe { libc::fcntl(fd, libc::F_SETFD, fl & !libc::FD_CLOEXEC) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Ask the lease server at `path`: (the connection, the lease fd)
fn request(path: &Path) -> io::Result<(OwnedFd, OwnedFd)> {
    let mut sock = connect(path)?;
    sock.write_all(b"lease\n")?;
    let (code, fd) = recv_reply(sock.as_raw_fd())?;
    match (code, fd) {
        (b'L', Some(fd)) => Ok((sock.into(), fd)),
        (b'L', None) => Err(io::Error::other("reply L without an fd")),
        (b'E', _) => {
            let mut msg = Vec::new();
            let mut b = [0u8; 1];
            // the message up to '\n'; a short one, so byte by byte is fine
            while msg.len() < 256 && sock.read(&mut b)? == 1 && b[0] != b'\n' {
                msg.push(b[0]);
            }
            Err(io::Error::other(format!("refused: {}", String::from_utf8_lossy(&msg))))
        }
        (c, _) => Err(io::Error::other(format!("unexpected reply byte 0x{c:02x}"))),
    }
}

/// A connected unix stream socket, with TIMEOUT on connect, send and receive
fn connect(path: &Path) -> io::Result<UnixStream> {
    let p = path.as_os_str().as_bytes();
    // SAFETY: sockaddr_un is plain data, all zeroes is valid.
    let mut addr: libc::sockaddr_un = unsafe { std::mem::zeroed() };
    if p.len() >= addr.sun_path.len() {
        return Err(io::Error::other("socket path too long"));
    }
    addr.sun_family = libc::AF_UNIX as libc::sa_family_t;
    for (d, s) in addr.sun_path.iter_mut().zip(p) {
        *d = *s as libc::c_char;
    }
    // SAFETY: socket returns a new fd or -1.
    let fd = unsafe { libc::socket(libc::AF_UNIX, libc::SOCK_STREAM | libc::SOCK_CLOEXEC, 0) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: fd is new and ours.
    let sock = unsafe { UnixStream::from_raw_fd(fd) };
    // Set before connect: on Linux SO_SNDTIMEO also bounds a unix connect
    sock.set_write_timeout(Some(TIMEOUT))?;
    sock.set_read_timeout(Some(TIMEOUT))?;
    // SAFETY: addr is a valid sockaddr_un of the given size.
    let r = unsafe {
        libc::connect(
            fd,
            &addr as *const libc::sockaddr_un as *const libc::sockaddr,
            std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t,
        )
    };
    if r < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(sock)
}

/// One byte and, with it, at most one fd (SCM_RIGHTS; extra fds are closed)
fn recv_reply(sock: RawFd) -> io::Result<(u8, Option<OwnedFd>)> {
    let mut byte = 0u8;
    let mut iov = libc::iovec { iov_base: &mut byte as *mut u8 as *mut libc::c_void, iov_len: 1 };
    let mut cbuf = [0u64; 16]; // u64: cmsghdr alignment; room for a few fds
    // SAFETY: msghdr is plain data; the pointers set below outlive recvmsg.
    let mut msg: libc::msghdr = unsafe { std::mem::zeroed() };
    msg.msg_iov = &mut iov;
    msg.msg_iovlen = 1;
    msg.msg_control = cbuf.as_mut_ptr() as *mut libc::c_void;
    msg.msg_controllen = std::mem::size_of_val(&cbuf) as _;
    let n = loop {
        // SAFETY: msg points to valid buffers. CLOEXEC until we decide to
        // pass the fd on.
        let n = unsafe { libc::recvmsg(sock, &mut msg, libc::MSG_CMSG_CLOEXEC) };
        if n < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
            continue;
        }
        break n;
    };
    if n < 0 {
        let e = io::Error::last_os_error();
        return Err(match e.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut => {
                io::Error::new(io::ErrorKind::TimedOut, "no reply in 2 s")
            }
            _ => e,
        });
    }
    let mut fds: Vec<OwnedFd> = Vec::new();
    // SAFETY: the CMSG_* macros walk the control buffer recvmsg filled in;
    // each SCM_RIGHTS fd is new in this process and owned here.
    unsafe {
        let mut c = libc::CMSG_FIRSTHDR(&msg);
        while !c.is_null() {
            if (*c).cmsg_level == libc::SOL_SOCKET && (*c).cmsg_type == libc::SCM_RIGHTS {
                let len = (*c).cmsg_len as usize - libc::CMSG_LEN(0) as usize;
                let data = libc::CMSG_DATA(c) as *const RawFd;
                for i in 0..len / std::mem::size_of::<RawFd>() {
                    fds.push(OwnedFd::from_raw_fd(std::ptr::read_unaligned(data.add(i))));
                }
            }
            c = libc::CMSG_NXTHDR(&msg, c);
        }
    }
    if n == 0 {
        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "connection closed"));
    }
    let fd = if fds.is_empty() { None } else { Some(fds.swap_remove(0)) };
    Ok((byte, fd))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    fn send_with_fd(s: &UnixStream, byte: u8, fd: RawFd) {
        let mut b = byte;
        let mut iov = libc::iovec { iov_base: &mut b as *mut u8 as *mut libc::c_void, iov_len: 1 };
        let mut cbuf = [0u64; 4];
        unsafe {
            let mut msg: libc::msghdr = std::mem::zeroed();
            msg.msg_iov = &mut iov;
            msg.msg_iovlen = 1;
            msg.msg_control = cbuf.as_mut_ptr() as *mut libc::c_void;
            msg.msg_controllen = libc::CMSG_SPACE(4) as _;
            let c = libc::CMSG_FIRSTHDR(&msg);
            (*c).cmsg_level = libc::SOL_SOCKET;
            (*c).cmsg_type = libc::SCM_RIGHTS;
            (*c).cmsg_len = libc::CMSG_LEN(4) as _;
            std::ptr::write_unaligned(libc::CMSG_DATA(c) as *mut RawFd, fd);
            assert_eq!(libc::sendmsg(s.as_raw_fd(), &msg, 0), 1);
        }
    }

    /// A one-shot server at a fresh path; `reply` answers the request
    fn server(tag: &str, reply: impl FnOnce(UnixStream) + Send + 'static) -> std::path::PathBuf {
        let path = std::env::temp_dir().join(format!("aarkos-lease-run-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let l = UnixListener::bind(&path).unwrap();
        std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut req = [0u8; 6];
            s.read_exact(&mut req).unwrap();
            assert_eq!(&req, b"lease\n");
            reply(s);
        });
        path
    }

    #[test]
    fn lease_ok() {
        let p = server("ok", |s| {
            let f = std::fs::File::open("/dev/null").unwrap();
            send_with_fd(&s, b'L', f.as_raw_fd());
            std::thread::sleep(Duration::from_millis(100));
        });
        let (_sock, fd) = request(&p).unwrap();
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        assert_eq!(unsafe { libc::fstat(fd.as_raw_fd(), &mut st) }, 0);
        assert_eq!(st.st_mode & libc::S_IFMT, libc::S_IFCHR);
        // received CLOEXEC; main() clears it
        assert_ne!(unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFD) } & libc::FD_CLOEXEC, 0);
        clear_cloexec(fd.as_raw_fd()).unwrap();
        assert_eq!(unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_GETFD) } & libc::FD_CLOEXEC, 0);
    }

    #[test]
    fn lease_refused() {
        let p = server("err", |mut s| s.write_all(b"Eno display\n").unwrap());
        let e = request(&p).unwrap_err().to_string();
        assert_eq!(e, "refused: no display");
    }

    #[test]
    fn lease_without_fd() {
        let p = server("nofd", |mut s| s.write_all(b"L").unwrap());
        assert!(request(&p).is_err());
    }

    #[test]
    fn closed() {
        let p = server("closed", drop);
        assert!(request(&p).is_err());
    }

    #[test]
    fn timeout() {
        let p = server("slow", |_s| std::thread::sleep(Duration::from_secs(4)));
        let t = std::time::Instant::now();
        assert_eq!(request(&p).unwrap_err().kind(), io::ErrorKind::TimedOut);
        assert!(t.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn no_socket() {
        assert!(request(Path::new("/nonexistent/display.sock")).is_err());
    }

    #[test]
    fn ld_preload() {
        assert_eq!(preload(None), OsString::from(SHIM));
        assert_eq!(preload(Some(OsStr::new(""))), OsString::from(SHIM));
        assert_eq!(preload(Some(OsStr::new("/a.so b.so"))), OsString::from(format!("{SHIM}:/a.so:b.so")));
        assert_eq!(preload(Some(OsStr::new(SHIM))), OsString::from(SHIM));
    }
}
