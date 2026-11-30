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
//! Every call runs with FUEL units of fuel and its memory is capped at
//! MEMORY: a plugin that loops or grows without end traps instead of
//! freezing the menu.

use std::collections::BTreeMap;
use std::path::PathBuf;

use wasmi::{Caller, Config, Engine, Extern, Linker, Memory, Module, Store, StoreLimits, StoreLimitsBuilder, TypedFunc};

/// Fuel for one call (roughly instructions)
pub const FUEL: u64 = 20_000_000;
/// Linear memory a plugin may have
pub const MEMORY: usize = 16 << 20;
/// Longest message either way
const MAX_MSG: usize = 1 << 20;

/// What the host functions work with
pub struct Host {
    pub name: String,
    /// its key/value file; None: no "store" permission
    pub store: Option<PathBuf>,
    limits: StoreLimits,
}

impl Host {
    pub fn new(name: &str, store: Option<PathBuf>) -> Host {
        Host { name: name.into(), store, limits: StoreLimitsBuilder::new().memory_size(MEMORY).instances(1).build() }
    }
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
