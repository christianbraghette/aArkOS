// SPDX-License-Identifier: GPL-3.0-or-later
//! One plugin module running in wasmi (an interpreter: small, no JIT, fine
//! for the little a plugin does per event).
//!
//! The module exports `memory`, `alloc(len) -> ptr`, `call(ptr, len) ->
//! i64` (the reply: `ptr << 32 | len`) and optionally `dealloc(ptr, len)`.
//! The host gives it (module "env"):
//!
//!   log(ptr, len)                          a line in the system log
//!   now() -> i64                           seconds since 1970
//!   store_get(kptr, klen, out, cap) -> i32 its value for the key: the
//!                                          length (written if it fits in
//!                                          cap), -1 none or not allowed
//!   store_set(kptr, klen, vptr, vlen) -> i32  0, -1 not allowed
//!
//! Bigger answers wait in the host: the call returns their length (-1:
//! none, not allowed or failed), `result` copies them out.
//!
//!   files_list(pptr, plen) -> i32          "files": a folder of /roms (a
//!                                          relative path, "" the top),
//!                                          one name per line, folders
//!                                          with a "/" after
//!   files_read(pptr, plen, off: i64, max) -> i32
//!                                          "files": up to `max` bytes (at
//!                                          most MAX_DATA) of a file of
//!                                          /roms from `off`
//!   http_get(uptr, ulen) -> i32            "net": the body of an http://
//!                                          or https:// URL (busybox wget,
//!                                          NET_TIMEOUT, at most MAX_DATA);
//!                                          the menu waits meanwhile
//!   result(out, cap) -> i32                the last answer: its length,
//!                                          written if it fits in cap
//!
//! Every call runs with FUEL units of fuel and its memory is capped at
//! MEMORY: a plugin that loops or grows without end traps instead of
//! freezing the menu.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};

use wasmi::{Caller, Config, Engine, Extern, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder, TypedFunc};

/// Fuel for one call (roughly instructions)
pub const FUEL: u64 = 20_000_000;
/// Linear memory a plugin may have
pub const MEMORY: usize = 16 << 20;
/// Longest message either way
const MAX_MSG: usize = 1 << 20;
/// Longest file read or HTTP body
pub const MAX_DATA: usize = 1 << 20;
/// Seconds an HTTP request may stall (wget -T)
pub const NET_TIMEOUT: u32 = 10;

/// What the host functions work with; the permissions are the fields that
/// are set
pub struct Host {
    pub name: String,
    /// its key/value file ("store")
    pub store: Option<PathBuf>,
    /// the games card, read only ("files")
    pub files: Option<PathBuf>,
    /// HTTP GET ("net")
    pub net: bool,
    /// the last answer, for `result`
    last: Vec<u8>,
    limits: StoreLimits,
}

impl Host {
    /// A host that allows nothing yet
    pub fn new(name: &str) -> Host {
        Host {
            name: name.into(),
            store: None,
            files: None,
            net: false,
            last: Vec::new(),
            limits: StoreLimitsBuilder::new().memory_size(MEMORY).instances(1).build(),
        }
    }

    /// Keep `data` for `result`; its length
    fn answer(&mut self, data: Option<Vec<u8>>) -> i32 {
        match data {
            Some(d) => {
                let n = d.len() as i32;
                self.last = d;
                n
            }
            None => {
                self.last.clear();
                -1
            }
        }
    }
}

/// `rel` under `root` on the real path (no "..", no link out of it)
fn inside(root: &Path, rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel);
    if !p.components().all(|c| matches!(c, Component::Normal(_))) {
        return None;
    }
    let root = root.canonicalize().ok()?;
    let full = root.join(p).canonicalize().ok()?;
    full.starts_with(&root).then_some(full)
}

/// A folder's entries, sorted, folders with a "/" after
fn list_dir(dir: &Path) -> Option<Vec<u8>> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| {
            let e = e.ok()?;
            let name = e.file_name().into_string().ok()?;
            Some(if e.path().is_dir() { format!("{name}/") } else { name })
        })
        .collect();
    names.sort();
    Some(names.join("\n").into_bytes())
}

fn read_part(file: &Path, off: i64, max: i32) -> Option<Vec<u8>> {
    use std::io::{Seek, SeekFrom};
    if off < 0 || max < 0 {
        return None;
    }
    let mut f = std::fs::File::open(file).ok()?;
    if !f.metadata().ok()?.is_file() {
        return None;
    }
    f.seek(SeekFrom::Start(off as u64)).ok()?;
    let mut buf = Vec::new();
    f.take((max as usize).min(MAX_DATA) as u64).read_to_end(&mut buf).ok()?;
    Some(buf)
}

/// The body at `url` (http or https), through busybox wget
fn http_get(url: &str) -> Option<Vec<u8>> {
    fetch("wget", url)
}

/// `wget`: the program (another one in tests)
fn fetch(wget: &str, url: &str) -> Option<Vec<u8>> {
    let ok_url = (url.starts_with("http://") || url.starts_with("https://"))
        && !url.chars().any(|c| c.is_whitespace() || c.is_control());
    if !ok_url {
        return None;
    }
    let mut child = Command::new(wget)
        .args(["-q", "-T", &NET_TIMEOUT.to_string(), "-U", "aArkOS", "-O", "-", url])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut body = Vec::new();
    let read = child.stdout.take()?.take(MAX_DATA as u64 + 1).read_to_end(&mut body);
    if read.is_err() || body.len() > MAX_DATA {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    }
    child.wait().ok()?.success().then_some(body)
}

/// key=value lines (values without newlines)
fn read_store(p: &PathBuf) -> BTreeMap<String, String> {
    std::fs::read_to_string(p)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.split_once('=').map(|(k, v)| (k.to_string(), v.to_string())))
        .collect()
}

fn write_store(p: &PathBuf, m: &BTreeMap<String, String>) -> std::io::Result<()> {
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d)?;
    }
    let text: String = m.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
    let tmp = p.with_extension("new");
    std::fs::write(&tmp, text)?;
    std::fs::rename(tmp, p)
}

fn memory(caller: &Caller<'_, Host>) -> Option<Memory> {
    caller.get_export("memory").and_then(Extern::into_memory)
}

/// `len` bytes at `ptr` of the caller's memory (None: out of bounds)
fn bytes(caller: &Caller<'_, Host>, ptr: i32, len: i32) -> Option<Vec<u8>> {
    if ptr < 0 || len < 0 || len as usize > MAX_MSG {
        return None;
    }
    let m = memory(caller)?;
    let mut buf = vec![0; len as usize];
    m.read(caller, ptr as usize, &mut buf).ok()?;
    Some(buf)
}

fn text(caller: &Caller<'_, Host>, ptr: i32, len: i32) -> Option<String> {
    String::from_utf8(bytes(caller, ptr, len)?).ok()
}

pub struct Runtime {
    store: Store<Host>,
    memory: Memory,
    alloc: TypedFunc<i32, i32>,
    call: TypedFunc<(i32, i32), i64>,
    dealloc: Option<TypedFunc<(i32, i32), ()>>,
}

impl Runtime {
    pub fn load(wasm: &[u8], host: Host) -> Result<Runtime, String> {
        let mut config = Config::default();
        config.consume_fuel(true);
        let engine = Engine::new(&config);
        let module = Module::new(&engine, wasm).map_err(|e| format!("not a module: {e}"))?;
        let mut store = Store::new(&engine, host);
        store.limiter(|h| &mut h.limits);
        store.set_fuel(FUEL).map_err(|e| e.to_string())?;
        let mut linker: Linker<Host> = Linker::new(&engine);
        linker
            .func_wrap("env", "log", |caller: Caller<'_, Host>, ptr: i32, len: i32| {
                if let Some(t) = text(&caller, ptr, len) {
                    ui::log::log("plugin", &format!("{}: {t}", caller.data().name));
                }
            })
            .and_then(|l| {
                l.func_wrap("env", "now", || -> i64 {
                    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
                })
            })
            .and_then(|l| {
                l.func_wrap("env", "store_get", |caller: Caller<'_, Host>, kp: i32, kl: i32, out: i32, cap: i32| -> i32 {
                    let Some(file) = caller.data().store.clone() else { return -1 };
                    let Some(k) = text(&caller, kp, kl) else { return -1 };
                    let Some(v) = read_store(&file).remove(&k) else { return -1 };
                    let v = v.into_bytes();
                    if v.len() <= cap.max(0) as usize {
                        if let Some(m) = memory(&caller) {
                            let mut caller = caller;
                            if m.write(&mut caller, out.max(0) as usize, &v).is_err() {
                                return -1;
                            }
                        }
                    }
                    v.len() as i32
                })
            })
            .and_then(|l| {
                l.func_wrap("env", "store_set", |caller: Caller<'_, Host>, kp: i32, kl: i32, vp: i32, vl: i32| -> i32 {
                    let Some(file) = caller.data().store.clone() else { return -1 };
                    let (Some(k), Some(v)) = (text(&caller, kp, kl), text(&caller, vp, vl)) else { return -1 };
                    if k.contains(['=', '\n']) || k.is_empty() {
                        return -1;
                    }
                    let mut m = read_store(&file);
                    m.insert(k, v.replace('\n', " "));
                    if write_store(&file, &m).is_err() {
                        return -1;
                    }
                    0
                })
            })
            .and_then(|l| {
                l.func_wrap("env", "files_list", |mut caller: Caller<'_, Host>, pp: i32, pl: i32| -> i32 {
                    let data = match (caller.data().files.clone(), text(&caller, pp, pl)) {
                        (Some(root), Some(rel)) => inside(&root, &rel).and_then(|d| list_dir(&d)),
                        _ => None,
                    };
                    caller.data_mut().answer(data)
                })
            })
            .and_then(|l| {
                l.func_wrap(
                    "env",
                    "files_read",
                    |mut caller: Caller<'_, Host>, pp: i32, pl: i32, off: i64, max: i32| -> i32 {
                        let data = match (caller.data().files.clone(), text(&caller, pp, pl)) {
                            (Some(root), Some(rel)) => inside(&root, &rel).and_then(|f| read_part(&f, off, max)),
                            _ => None,
                        };
                        caller.data_mut().answer(data)
                    },
                )
            })
            .and_then(|l| {
                l.func_wrap("env", "http_get", |mut caller: Caller<'_, Host>, up: i32, ul: i32| -> i32 {
                    let data = match text(&caller, up, ul) {
                        Some(url) if caller.data().net => {
                            let body = http_get(&url);
                            if body.is_none() {
                                ui::log::log("plugin", &format!("{}: GET {url} failed", caller.data().name));
                            }
                            body
                        }
                        _ => None,
                    };
                    caller.data_mut().answer(data)
                })
            })
            .and_then(|l| {
                l.func_wrap("env", "result", |mut caller: Caller<'_, Host>, out: i32, cap: i32| -> i32 {
                    let data = std::mem::take(&mut caller.data_mut().last);
                    let n = data.len() as i32;
                    if data.len() <= cap.max(0) as usize {
                        let ok = memory(&caller).is_some_and(|m| m.write(&mut caller, out.max(0) as usize, &data).is_ok());
                        if !ok {
                            return -1;
                        }
                    } else {
                        // too small: kept for a second try with more room
                        caller.data_mut().last = data;
                    }
                    n
                })
            })
            .map_err(|e| e.to_string())?;
        let instance = linker.instantiate_and_start(&mut store, &module).map_err(|e| format!("cannot start: {e}"))?;
        let memory = instance.get_memory(&store, "memory").ok_or("no exported memory")?;
        let alloc = instance.get_typed_func::<i32, i32>(&store, "alloc").map_err(|e| format!("alloc: {e}"))?;
        let call = instance.get_typed_func::<(i32, i32), i64>(&store, "call").map_err(|e| format!("call: {e}"))?;
        let dealloc = instance.get_typed_func::<(i32, i32), ()>(&store, "dealloc").ok();
        Ok(Runtime { store, memory, alloc, call, dealloc })
    }

    /// Send a message, get the reply (an Err: the plugin trapped, ran out
    /// of fuel or answered nonsense)
    pub fn call(&mut self, msg: &str) -> Result<String, String> {
        self.store.set_fuel(FUEL).map_err(|e| e.to_string())?;
        let data = msg.as_bytes();
        let ptr = self.alloc.call(&mut self.store, data.len() as i32).map_err(|e| format!("alloc: {e}"))?;
        self.memory.write(&mut self.store, ptr as usize, data).map_err(|e| format!("message: {e}"))?;
        let packed = self.call.call(&mut self.store, (ptr, data.len() as i32)).map_err(|e| format!("call: {e}"))?;
        let (rp, rl) = ((packed as u64 >> 32) as usize, (packed as u64 & 0xffff_ffff) as usize);
        if rl > MAX_MSG {
            return Err(format!("a reply of {rl} bytes"));
        }
        let mut buf = vec![0; rl];
        self.memory.read(&self.store, rp, &mut buf).map_err(|e| format!("reply: {e}"))?;
        if let Some(d) = &self.dealloc {
            let _ = d.call(&mut self.store, (rp as i32, rl as i32));
        }
        String::from_utf8(buf).map_err(|_| "a reply that is not UTF-8".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("aarkos-rt-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn files_stay_inside_the_card() {
        let d = tmp("files");
        let roms = d.join("roms");
        std::fs::create_dir_all(roms.join("gba")).unwrap();
        std::fs::write(roms.join("gba/A.gba"), b"0123456789").unwrap();
        std::fs::write(d.join("secret"), b"x").unwrap();
        std::os::unix::fs::symlink(d.join("secret"), roms.join("out")).unwrap();
        assert_eq!(list_dir(&inside(&roms, "").unwrap()).unwrap(), b"gba/\nout");
        assert_eq!(read_part(&inside(&roms, "gba/A.gba").unwrap(), 2, 3).unwrap(), b"234");
        assert!(read_part(&inside(&roms, "gba").unwrap(), 0, 3).is_none(), "a folder");
        for bad in ["../secret", "/etc/passwd", "out", "gba/../../secret", "none"] {
            assert!(inside(&roms, bad).is_none(), "{bad}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn http_through_wget() {
        let d = tmp("net");
        let fake = d.join("wget");
        // prints its arguments; fails for "bad" URLs
        std::fs::write(&fake, "#!/bin/sh\ncase \"$*\" in *bad*) exit 1;; esac\necho \"$*\"\n").unwrap();
        std::process::Command::new("chmod").arg("755").arg(&fake).status().unwrap();
        let w = fake.to_str().unwrap();
        let body = fetch(w, "https://example.org/a?b=1").unwrap();
        assert_eq!(String::from_utf8(body).unwrap(), "-q -T 10 -U aArkOS -O - https://example.org/a?b=1\n");
        assert!(fetch(w, "https://example.org/bad").is_none());
        for url in ["ftp://x", "-O/etc/x", "https://a b", "file:///etc/passwd"] {
            assert!(fetch(w, url).is_none(), "{url}");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    /// A module whose reply is files_list("") through result()
    const LISTER: &str = r#"
(module
  (import "env" "files_list" (func $list (param i32 i32) (result i32)))
  (import "env" "result" (func $result (param i32 i32) (result i32)))
  (memory (export "memory") 1)
  (func (export "alloc") (param i32) (result i32) (i32.const 8192))
  (func (export "call") (param i32 i32) (result i64)
    (local $n i32)
    (local.set $n (call $list (i32.const 0) (i32.const 0)))
    (drop (call $result (i32.const 1024) (i32.const 4096)))
    (i64.or (i64.shl (i64.const 1024) (i64.const 32)) (i64.extend_i32_u (local.get $n)))))
"#;

    #[test]
    fn files_only_with_the_permission() {
        let d = tmp("perm");
        std::fs::create_dir_all(d.join("gba")).unwrap();
        let wasm = wat::parse_str(LISTER).unwrap();
        let mut host = Host::new("t");
        host.files = Some(d.clone());
        assert_eq!(Runtime::load(&wasm, host).unwrap().call("{}").unwrap(), "gba/");
        // without it: -1, a reply length no module can have
        assert!(Runtime::load(&wasm, Host::new("t")).unwrap().call("{}").is_err());
        let _ = std::fs::remove_dir_all(&d);
    }
}
