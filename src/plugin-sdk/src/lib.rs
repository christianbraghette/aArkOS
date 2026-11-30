// SPDX-License-Identifier: GPL-3.0-or-later
//! aarkos-plugin: write an aArkOS plugin in Rust (docs/plan-pocket-ui.md,
//! "Plugins"; an example: plugins/hello).
//!
//! A plugin says what it adds to the UI ([`Plugin::items`]) and answers
//! what happens to it ([`Plugin::event`]); aArkOS draws it. Build it for
//! `wasm32-unknown-unknown` as a `cdylib` and put `plugin.wasm` next to its
//! `plugin.toml` in EASYROMS/plugins/<name>/.
//!
//! ```ignore
//! #[derive(Default)]
//! struct Hello;
//! impl aarkos_plugin::Plugin for Hello {
//!     fn items(&mut self, slot: &str) -> Vec<Item> {
//!         match slot {
//!             "settings" => vec![Item::new("hi", "Hello", Control::Action).icon("tools")],
//!             _ => vec![],
//!         }
//!     }
//!     fn event(&mut self, _slot: &str, _id: &str, _ev: Event) -> Reply {
//!         Reply::Toast("Hello!".into())
//!     }
//! }
//! aarkos_plugin::export!(Hello);
//! ```

use serde::{Deserialize, Serialize};

#[doc(hidden)]
pub use serde_json;

/// What an item shows and what LEFT/RIGHT/A do with it
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Control {
    /// A runs it
    Action,
    /// A runs it, "›" (it opens a page), with an optional value
    Open(Option<String>),
    /// LEFT/RIGHT step through the options
    Choice { options: Vec<String>, index: usize },
    /// a switch
    Toggle(bool),
    /// 0-100 in blocks, LEFT/RIGHT by `step`
    Level { value: i32, step: i32 },
    /// a value only shown
    Info(String),
    /// A runs it; a detail at the right
    Detail(String),
    /// a dot after the label
    Mark,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub: Option<String>,
    /// a built-in icon ("tools", "gba", ...) or one of your icons.txt
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    pub control: Control,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    /// place in the slot (1000 and up: after the built-in items)
    pub order: i32,
}

impl Item {
    pub fn new(id: &str, label: &str, control: Control) -> Item {
        Item { id: id.into(), label: label.into(), sub: None, icon: None, control, help: None, order: 1000 }
    }
    pub fn icon(mut self, name: &str) -> Item {
        self.icon = Some(name.into());
        self
    }
    pub fn sub(mut self, s: &str) -> Item {
        self.sub = Some(s.into());
        self
    }
    pub fn help(mut self, s: &str) -> Item {
        self.help = Some(s.into());
        self
    }
    pub fn order(mut self, o: i32) -> Item {
        self.order = o;
        self
    }
}

/// The information panel of an item (None from [`Plugin::info`]: its
/// label, icon and help)
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Info {
    pub kicker: String,
    pub title: String,
    /// one line in gold under the title
    pub line: String,
    pub body: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layout {
    List,
    Grid,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Event {
    Activate,
    /// the control has this new value
    Changed(Control),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Open {
    /// your page's slot is "<plugin name>/<id>"
    pub id: String,
    pub title: String,
    pub layout: Layout,
}

/// Your answer to an event
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Reply {
    None,
    /// your items changed: aArkOS asks again
    Refresh,
    Toast(String),
    Error(String),
    /// open one of your pages
    Open(Open),
    Close,
    /// start one of your own programs (needs the "run" permission): a path
    /// relative to your folder ("bin/scan"), then its arguments, none empty
    /// or with a tab or a newline. Home closes, the program gets the
    /// screen, Home comes back when it exits. Not during a game.
    Run(Vec<String>),
}

#[doc(hidden)]
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "lowercase")]
pub enum Msg {
    Items { slot: String },
    Info { slot: String, id: String },
    Event { slot: String, id: String, event: Event },
}

pub trait Plugin: Default {
    /// What you add to `slot` ("settings", "home", "game-menu", "tools",
    /// "about", or one of your pages "<name>/<page>")
    fn items(&mut self, slot: &str) -> Vec<Item>;
    fn info(&mut self, _slot: &str, _id: &str) -> Option<Info> {
        None
    }
    fn event(&mut self, slot: &str, id: &str, ev: Event) -> Reply;
}

/// What aArkOS gives a plugin
pub mod host {
    #[link(wasm_import_module = "env")]
    extern "C" {
        #[link_name = "log"]
        fn host_log(ptr: *const u8, len: i32);
        #[link_name = "now"]
        fn host_now() -> i64;
        #[link_name = "store_get"]
        fn host_store_get(kp: *const u8, kl: i32, out: *mut u8, cap: i32) -> i32;
        #[link_name = "store_set"]
        fn host_store_set(kp: *const u8, kl: i32, vp: *const u8, vl: i32) -> i32;
        #[link_name = "files_list"]
        fn host_files_list(pp: *const u8, pl: i32) -> i32;
        #[link_name = "files_read"]
        fn host_files_read(pp: *const u8, pl: i32, off: i64, max: i32) -> i32;
        #[link_name = "http_get"]
        fn host_http_get(up: *const u8, ul: i32) -> i32;
        #[link_name = "result"]
        fn host_result(out: *mut u8, cap: i32) -> i32;
    }

    /// The answer the host keeps after a call that returned `n`
    fn take(n: i32) -> Option<Vec<u8>> {
        if n < 0 {
            return None;
        }
        let mut buf = vec![0u8; n as usize];
        // SAFETY: `buf.len()` writable bytes
        let got = unsafe { host_result(buf.as_mut_ptr(), buf.len() as i32) };
        (got == n).then_some(buf)
    }

    /// The entries of a folder of the games card ("files" permission):
    /// `path` relative to EASYROMS ("" the top, "gba"), folders end in "/"
    pub fn list(path: &str) -> Option<Vec<String>> {
        // SAFETY: a valid buffer for the call
        let n = unsafe { host_files_list(path.as_ptr(), path.len() as i32) };
        let text = String::from_utf8(take(n)?).ok()?;
        Some(text.lines().map(str::to_string).collect())
    }

    /// Up to `max` bytes (at most 1 MB) of a file of the games card from
    /// `offset` ("files" permission)
    pub fn read(path: &str, offset: u64, max: usize) -> Option<Vec<u8>> {
        // SAFETY: a valid buffer for the call
        let n = unsafe { host_files_read(path.as_ptr(), path.len() as i32, offset as i64, max.min(1 << 20) as i32) };
        take(n)
    }

    /// The body of an http:// or https:// URL, at most 1 MB ("net"
    /// permission). The menu waits meanwhile (10 s at most without data):
    /// ask only when the user presses a button.
    pub fn http_get(url: &str) -> Option<Vec<u8>> {
        // SAFETY: a valid buffer for the call
        let n = unsafe { host_http_get(url.as_ptr(), url.len() as i32) };
        take(n)
    }

    /// A line in the system log
    pub fn log(s: &str) {
        // SAFETY: a valid buffer for the call
        unsafe { host_log(s.as_ptr(), s.len() as i32) }
    }

    /// Seconds since 1970
    pub fn now() -> i64 {
        // SAFETY: no arguments
        unsafe { host_now() }
    }

    /// Your saved value for `key` (the "store" permission)
    pub fn get(key: &str) -> Option<String> {
        let mut buf = vec![0u8; 256];
        loop {
            // SAFETY: valid buffers, `buf.len()` writable bytes
            let n = unsafe { host_store_get(key.as_ptr(), key.len() as i32, buf.as_mut_ptr(), buf.len() as i32) };
            if n < 0 {
                return None;
            }
            if n as usize <= buf.len() {
                buf.truncate(n as usize);
                return String::from_utf8(buf).ok();
            }
            buf = vec![0; n as usize];
        }
    }

    /// Save `value` for `key`; false: not allowed or failed
    pub fn set(key: &str, value: &str) -> bool {
        // SAFETY: valid buffers for the call
        unsafe { host_store_set(key.as_ptr(), key.len() as i32, value.as_ptr(), value.len() as i32) == 0 }
    }
}

#[doc(hidden)]
pub fn dispatch<P: Plugin>(p: &mut P, ptr: *mut u8, len: i32) -> i64 {
    // SAFETY: ptr/len come from our alloc() (a Vec of that capacity)
    let input = unsafe { Vec::from_raw_parts(ptr, len as usize, len as usize) };
    let reply = match serde_json::from_slice::<Msg>(&input) {
        Ok(Msg::Items { slot }) => serde_json::to_vec(&p.items(&slot)),
        Ok(Msg::Info { slot, id }) => serde_json::to_vec(&p.info(&slot, &id)),
        Ok(Msg::Event { slot, id, event }) => serde_json::to_vec(&p.event(&slot, &id, event)),
        Err(_) => serde_json::to_vec(&Reply::None),
    }
    .unwrap_or_else(|_| b"\"none\"".to_vec());
    let out = reply.into_boxed_slice();
    let n = out.len();
    let rp = Box::into_raw(out) as *mut u8;
    ((rp as u32 as i64) << 32) | n as i64
}

#[doc(hidden)]
pub fn alloc(len: i32) -> *mut u8 {
    let mut v: Vec<u8> = Vec::with_capacity(len.max(0) as usize);
    let p = v.as_mut_ptr();
    std::mem::forget(v);
    p
}

#[doc(hidden)]
pub fn dealloc(ptr: *mut u8, len: i32) {
    if len > 0 {
        // SAFETY: a reply of dispatch(): a Box<[u8]> of `len` bytes
        unsafe { drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(ptr, len as usize))) }
    }
}

/// Make `$t` (a [`Plugin`]) the plugin of this module
#[macro_export]
macro_rules! export {
    ($t:ty) => {
        thread_local! {
            static PLUGIN: ::std::cell::RefCell<$t> = ::std::cell::RefCell::new(<$t>::default());
        }
        #[no_mangle]
        pub extern "C" fn alloc(len: i32) -> *mut u8 {
            $crate::alloc(len)
        }
        #[no_mangle]
        pub extern "C" fn dealloc(ptr: *mut u8, len: i32) {
            $crate::dealloc(ptr, len)
        }
        #[no_mangle]
        pub extern "C" fn call(ptr: *mut u8, len: i32) -> i64 {
            PLUGIN.with(|p| $crate::dispatch(&mut *p.borrow_mut(), ptr, len))
        }
    };
}
