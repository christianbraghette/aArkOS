// SPDX-License-Identifier: GPL-3.0-or-later
//! Where Home finds the games, the systems and its own files. Every path
//! can be moved with an environment variable, for tests and previews on a
//! PC.

use std::path::PathBuf;

pub struct Config {
    /// the games card, one folder per system (AARKOS_ROMS)
    pub roms: PathBuf,
    /// the list of systems (AARKOS_SYSTEMS)
    pub systems: PathBuf,
    /// recents (read) and home.state (read and written) (AARKOS_HOME_DIR)
    pub home_dir: PathBuf,
    /// the launch request (C2) and the system menu's FIFO (C7) (AARKOS_RUN)
    pub run: PathBuf,
}

fn env_path(name: &str, default: &str) -> PathBuf {
    std::env::var_os(name).filter(|v| !v.is_empty()).map_or_else(|| PathBuf::from(default), PathBuf::from)
}

impl Config {
    pub fn from_env() -> Config {
        Config {
            roms: env_path("AARKOS_ROMS", "/roms"),
            systems: env_path("AARKOS_SYSTEMS", "/usr/share/r36s/systems.list"),
            home_dir: env_path("AARKOS_HOME_DIR", "/root/.config/aarkos"),
            run: env_path("AARKOS_RUN", "/run/r36s"),
        }
    }

    /// The recently played games, written by the frontend (contract C2)
    pub fn recents(&self) -> PathBuf {
        self.home_dir.join("recents")
    }

    /// The position in the lists, written at each launch
    pub fn state(&self) -> PathBuf {
        self.home_dir.join("home.state")
    }

    /// The system menu daemon's command FIFO (contract C7)
    pub fn sysmenu_cmd(&self) -> PathBuf {
        self.run.join("sysmenu.cmd")
    }
}
