// SPDX-License-Identifier: GPL-3.0-or-later
//! Wi-Fi through wpa_supplicant's control socket (rootfs/wifi starts one per
//! USB adapter, /run/wpa_supplicant/<iface>): the state, a scan, the
//! networks found and saved, connecting and forgetting. Every call opens the
//! socket, asks and closes: nothing stays open while the menus are closed.
//!
//! The control protocol: one datagram per command, one per answer, from a
//! socket bound to a path of our own (wpa_supplicant answers to it).

use std::io;
use std::os::unix::net::UnixDatagram;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

const CTRL_DIR: &str = "/run/wpa_supplicant";
const LOCAL_DIR: &str = "/run/r36s";
const NET: &str = "/sys/class/net";

/// The Wi-Fi interfaces there now (a USB adapter each), sorted
pub fn adapters() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(NET)
        .map(|d| {
            d.flatten()
                .filter(|e| e.path().join("wireless").is_dir() || e.path().join("phy80211").is_dir())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

/// The first adapter whose wpa_supplicant runs
pub fn iface() -> Option<String> {
    adapters().into_iter().find(|i| std::path::Path::new(CTRL_DIR).join(i).exists())
}

/// A connection to one wpa_supplicant
pub struct Ctrl {
    sock: UnixDatagram,
    local: PathBuf,
}

impl Ctrl {
    pub fn open(iface: &str) -> io::Result<Ctrl> {
        static N: AtomicU32 = AtomicU32::new(0);
        std::fs::create_dir_all(LOCAL_DIR)?;
        let local = PathBuf::from(format!(
            "{LOCAL_DIR}/wpa-ctrl-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_file(&local);
        let sock = UnixDatagram::bind(&local)?;
        let c = Ctrl { sock, local };
        c.sock.connect(PathBuf::from(CTRL_DIR).join(iface))?;
        c.sock.set_read_timeout(Some(Duration::from_secs(2)))?;
        Ok(c)
    }

    /// Send one command, its answer ("FAIL": an error)
    pub fn cmd(&self, c: &str) -> io::Result<String> {
        self.sock.send(c.as_bytes())?;
        let mut buf = vec![0u8; 16384];
        loop {
            let n = self.sock.recv(&mut buf)?;
            let r = String::from_utf8_lossy(&buf[..n]).into_owned();
            // "<3>CTRL-EVENT-...": an event, only sent after ATTACH
            if r.starts_with('<') {
                continue;
            }
            if r.starts_with("FAIL") || r.starts_with("UNKNOWN COMMAND") {
                return Err(io::Error::other(format!("{c}: {}", r.trim())));
            }
            return Ok(r);
        }
    }

    fn ok(&self, c: &str) -> io::Result<()> {
        self.cmd(c).map(|_| ())
    }
}

impl Drop for Ctrl {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.local);
    }
}

/// What the adapter is doing
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// wpa_state: COMPLETED, SCANNING, ASSOCIATING, DISCONNECTED...
    pub state: String,
    pub ssid: Option<String>,
    pub ip: Option<String>,
}

impl Status {
    pub fn connected(&self) -> bool {
        self.state == "COMPLETED"
    }
}

pub fn status(c: &Ctrl) -> io::Result<Status> {
    Ok(parse_status(&c.cmd("STATUS")?))
}

fn parse_status(t: &str) -> Status {
    let mut s = Status::default();
    for l in t.lines() {
        match l.split_once('=') {
            Some(("wpa_state", v)) => s.state = v.into(),
            Some(("ssid", v)) => s.ssid = Some(unescape(v)),
            Some(("ip_address", v)) => s.ip = Some(v.into()),
            _ => {}
        }
    }
    s
}

/// A network found by a scan (the strongest of its access points)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub ssid: String,
    /// dBm
    pub signal: i32,
    /// a password is needed (WPA, WPA2, WPA3)
    pub secure: bool,
    /// WEP or enterprise (802.1X): not offered
    pub unsupported: bool,
}

impl Found {
    /// 0-100 from dBm: -100 or less 0, -50 or more 100
    pub fn quality(&self) -> i32 {
        (2 * (self.signal + 100)).clamp(0, 100)
    }
}

/// Start a scan (the results come a few seconds later)
pub fn scan(c: &Ctrl) -> io::Result<()> {
    match c.ok("SCAN") {
        // FAIL-BUSY: one is running
        Err(e) if e.to_string().contains("BUSY") => Ok(()),
        r => r,
    }
}

pub fn found(c: &Ctrl) -> io::Result<Vec<Found>> {
    Ok(parse_scan(&c.cmd("SCAN_RESULTS")?))
}

/// "bssid / frequency / signal level / flags / ssid" lines; hidden
/// networks (no name) left out, one entry a name, strongest first
fn parse_scan(t: &str) -> Vec<Found> {
    let mut v: Vec<Found> = Vec::new();
    for l in t.lines().skip(1) {
        let f: Vec<&str> = l.splitn(5, '\t').collect();
        if f.len() < 5 {
            continue;
        }
        let ssid = unescape(f[4]);
        if ssid.is_empty() || ssid.chars().all(|c| c == '\0') {
            continue;
        }
        let flags = f[3];
        let signal = f[2].parse().unwrap_or(-100);
        let n = Found {
            ssid,
            signal,
            secure: flags.contains("WPA") || flags.contains("RSN") || flags.contains("WEP") || flags.contains("SAE"),
            unsupported: flags.contains("WEP") || (flags.contains("EAP") && !flags.contains("PSK") && !flags.contains("SAE")),
        };
        match v.iter_mut().find(|o| o.ssid == n.ssid) {
            Some(o) if o.signal < n.signal => *o = n,
            Some(_) => {}
            None => v.push(n),
        }
    }
    v.sort_by(|a, b| b.signal.cmp(&a.signal).then(a.ssid.cmp(&b.ssid)));
    v
}

/// A network in the file
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saved {
    pub id: u32,
    pub ssid: String,
    pub current: bool,
    /// held back after failed tries (a wrong password, mostly)
    pub blocked: bool,
}

pub fn saved(c: &Ctrl) -> io::Result<Vec<Saved>> {
    Ok(parse_saved(&c.cmd("LIST_NETWORKS")?))
}

/// "network id / ssid / bssid / flags" lines
fn parse_saved(t: &str) -> Vec<Saved> {
    t.lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.splitn(4, '\t').collect();
            Some(Saved {
                id: f.first()?.parse().ok()?,
                ssid: unescape(f.get(1)?),
                current: f.get(3).is_some_and(|fl| fl.contains("[CURRENT]")),
                blocked: f.get(3).is_some_and(|fl| fl.contains("TEMP-DISABLED")),
            })
        })
        .collect()
}

/// A Wi-Fi password wpa_supplicant takes: 8-63 printable ASCII characters
/// (a passphrase) or 64 hex digits (the key itself)
pub fn valid_password(p: &str) -> bool {
    let printable = p.chars().all(|c| (' '..='~').contains(&c));
    (printable && (8..=63).contains(&p.len())) || (p.len() == 64 && p.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Connect to `ssid`: a saved network with its password (a new one when
/// given), else a new network (open when no password). Saved in the file.
pub fn connect(c: &Ctrl, ssid: &str, password: Option<&str>) -> io::Result<()> {
    let id = match saved(c)?.into_iter().find(|s| s.ssid == ssid) {
        Some(s) => s.id,
        None => {
            let id: u32 = c
                .cmd("ADD_NETWORK")?
                .trim()
                .parse()
                .map_err(|_| io::Error::other("ADD_NETWORK: no id"))?;
            c.ok(&format!("SET_NETWORK {id} ssid {}", hex(ssid)))?;
            if password.is_none() {
                c.ok(&format!("SET_NETWORK {id} key_mgmt NONE"))?;
            }
            id
        }
    };
    if let Some(p) = password {
        if !valid_password(p) {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a Wi-Fi password"));
        }
        // a quoted passphrase is taken up to its last quote: any character
        let v = if p.len() == 64 { p.to_string() } else { format!("\"{p}\"") };
        c.ok(&format!("SET_NETWORK {id} psk {v}"))?;
    }
    // this one now; the others stay saved and enabled (SELECT_NETWORK
    // disables them)
    c.ok(&format!("SELECT_NETWORK {id}"))?;
    c.ok("ENABLE_NETWORK all")?;
    c.ok("SAVE_CONFIG")
}

pub fn forget(c: &Ctrl, ssid: &str) -> io::Result<()> {
    for s in saved(c)?.into_iter().filter(|s| s.ssid == ssid) {
        c.ok(&format!("REMOVE_NETWORK {}", s.id))?;
    }
    c.ok("SAVE_CONFIG")
}

/// "MyNet" -> "4d794e6574": an SSID unquoted, any byte
pub fn hex(s: &str) -> String {
    s.bytes().map(|b| format!("{b:02x}")).collect()
}

/// [`hex`] undone
pub fn unhex(h: &str) -> Option<String> {
    let b = h.as_bytes();
    if b.len() % 2 != 0 {
        return None;
    }
    let bytes: Option<Vec<u8>> = b
        .chunks(2)
        .map(|p| std::str::from_utf8(p).ok().and_then(|s| u8::from_str_radix(s, 16).ok()))
        .collect();
    Some(String::from_utf8_lossy(&bytes?).into_owned())
}

/// wpa_supplicant's printf_encode undone: \\ \" \e \n \r \t \xNN
pub fn unescape(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'\\' && i + 1 < b.len() {
            i += 1;
            match b[i] {
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b't' => out.push(b'\t'),
                b'e' => out.push(0x1b),
                b'x' => {
                    let v = b
                        .get(i + 1..i + 3)
                        .and_then(|h| std::str::from_utf8(h).ok())
                        .and_then(|h| u8::from_str_radix(h, 16).ok());
                    match v {
                        Some(v) => {
                            out.push(v);
                            i += 2;
                        }
                        None => out.push(b'x'),
                    }
                }
                c => out.push(c),
            }
        } else {
            out.push(b[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes() {
        assert_eq!(unescape(r#"Caf\xc3\xa9 \"Bar\"\\"#), "Café \"Bar\"\\");
        assert_eq!(unescape("plain"), "plain");
        assert_eq!(unescape(r"end\x4"), "endx4");
        assert_eq!(hex("Ab "), "416220");
        assert_eq!(unhex(&hex("Café 5G")).as_deref(), Some("Café 5G"));
        assert_eq!(unhex("4"), None);
    }

    #[test]
    fn scan_results() {
        let t = "bssid / frequency / signal level / flags / ssid\n\
                 aa:bb:cc:dd:ee:01\t2412\t-71\t[WPA2-PSK-CCMP][ESS]\tHome\n\
                 aa:bb:cc:dd:ee:02\t5180\t-55\t[WPA2-PSK-CCMP][ESS]\tHome\n\
                 aa:bb:cc:dd:ee:03\t2437\t-80\t[ESS]\tCafe\n\
                 aa:bb:cc:dd:ee:04\t2437\t-60\t[ESS]\t\n\
                 aa:bb:cc:dd:ee:05\t2462\t-65\t[WPA2-EAP-CCMP][ESS]\tOffice\n\
                 aa:bb:cc:dd:ee:06\t2462\t-90\t[WEP][ESS]\tOld\n";
        let v = parse_scan(t);
        let names: Vec<&str> = v.iter().map(|f| f.ssid.as_str()).collect();
        assert_eq!(names, ["Home", "Office", "Cafe", "Old"]);
        assert_eq!(v[0].signal, -55);
        assert_eq!(v[0].quality(), 90);
        assert!(v[0].secure && !v[0].unsupported);
        assert!(v[1].unsupported);
        assert!(!v[2].secure);
        assert!(v[3].unsupported);
    }

    #[test]
    fn saved_and_status() {
        let t = "network id / ssid / bssid / flags\n0\tHome\tany\t[CURRENT]\n1\tCafe\tany\t[TEMP-DISABLED]\n";
        assert_eq!(
            parse_saved(t),
            [
                Saved { id: 0, ssid: "Home".into(), current: true, blocked: false },
                Saved { id: 1, ssid: "Cafe".into(), current: false, blocked: true }
            ]
        );
        let s = parse_status("bssid=aa\nssid=Home\nwpa_state=COMPLETED\nip_address=192.168.1.20\n");
        assert!(s.connected());
        assert_eq!((s.ssid.as_deref(), s.ip.as_deref()), (Some("Home"), Some("192.168.1.20")));
    }

    #[test]
    fn passwords() {
        assert!(valid_password("12345678"));
        assert!(valid_password("with \"quotes\" and spaces"));
        assert!(!valid_password("short"));
        assert!(!valid_password(&"g".repeat(64)));
        assert!(valid_password(&"ab".repeat(32)));
        assert!(!valid_password("caffè1234"));
    }
}
