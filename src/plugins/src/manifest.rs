// SPDX-License-Identifier: GPL-3.0-or-later
//! plugin.toml: what a plugin is and what it may do. A small subset of
//! TOML: `key = "string"` and `key = ["a", "b"]` lines, `#` comments.
//!
//! ```toml
//! name = "hello"
//! version = "0.1.0"
//! description = "Says hello"
//! permissions = ["store"]
//! slots = ["settings", "home"]
//! ```

/// What a plugin may ask the host for (the manifest lists them; nothing
/// listed, nothing given)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Permission {
    /// its own key/value file
    Store,
    /// start a program (Request::Run)
    Run,
    /// read the games card (/roms), never write it
    Files,
    /// HTTP(S) GET
    Net,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    /// short, letters, digits, '-' and '_' (the prefix of its item ids)
    pub name: String,
    pub version: String,
    pub description: String,
    pub permissions: Vec<Permission>,
    /// the slots it adds items to (its own pages need not be listed)
    pub slots: Vec<String>,
}

fn unquote(v: &str) -> Option<String> {
    let v = v.trim();
    v.strip_prefix('"')?.strip_suffix('"').map(|s| s.replace("\\\"", "\""))
}

fn list(v: &str) -> Option<Vec<String>> {
    let inner = v.trim().strip_prefix('[')?.strip_suffix(']')?;
    inner.split(',').map(str::trim).filter(|s| !s.is_empty()).map(unquote).collect()
}

impl Manifest {
    pub fn parse(text: &str) -> Result<Manifest, String> {
        let mut m = Manifest {
            name: String::new(),
            version: String::new(),
            description: String::new(),
            permissions: Vec::new(),
            slots: Vec::new(),
        };
        for (n, line) in text.lines().enumerate() {
            let line = line.split(" #").next().unwrap_or("").trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let bad = || format!("line {}: {line}", n + 1);
            let (k, v) = line.split_once('=').ok_or_else(bad)?;
            match k.trim() {
                "name" => m.name = unquote(v).ok_or_else(bad)?,
                "version" => m.version = unquote(v).ok_or_else(bad)?,
                "description" => m.description = unquote(v).ok_or_else(bad)?,
                "slots" => m.slots = list(v).ok_or_else(bad)?,
                "permissions" => {
                    for p in list(v).ok_or_else(bad)? {
                        m.permissions.push(match p.as_str() {
                            "store" => Permission::Store,
                            "run" => Permission::Run,
                            "files" => Permission::Files,
                            "net" => Permission::Net,
                            other => return Err(format!("unknown permission \"{other}\"")),
                        });
                    }
                }
                // unknown keys: newer manifests stay readable
                _ => {}
            }
        }
        let ok = !m.name.is_empty()
            && m.name.len() <= 32
            && m.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !ok {
            return Err(format!("name \"{}\": 1-32 letters, digits, '-' or '_'", m.name));
        }
        Ok(m)
    }

    pub fn may(&self, p: Permission) -> bool {
        self.permissions.contains(&p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_manifest() {
        let m = Manifest::parse(
            "# a plugin\nname = \"hello\"\nversion = \"0.1.0\" # x\npermissions = [\"store\"]\nslots = [\"settings\", \"home\"]\nfuture = 1\n",
        )
        .unwrap();
        assert_eq!(m.name, "hello");
        assert_eq!(m.slots, ["settings", "home"]);
        assert!(m.may(Permission::Store) && !m.may(Permission::Run));
    }

    #[test]
    fn refuses_bad_ones() {
        assert!(Manifest::parse("name = \"a:b\"").is_err());
        assert!(Manifest::parse("name = \"ok\"\npermissions = [\"root\"]").is_err());
        assert!(Manifest::parse("version = \"1\"").is_err());
    }
}
