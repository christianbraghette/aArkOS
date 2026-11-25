// SPDX-License-Identifier: GPL-3.0-or-later
//! System status for headers and footers: battery, clock, memory, zram,
//! temperature.

use crate::sys::{read_num, read_trim};

pub struct Battery {
    /// 0-100
    pub percent: i32,
    /// charging or full on the charger
    pub charging: bool,
}

/// The first power supply of type "Battery", if any
pub fn battery() -> Option<Battery> {
    let mut entries: Vec<_> = std::fs::read_dir("/sys/class/power_supply").ok()?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let dir = e.path();
        let dir = dir.to_string_lossy();
        if read_trim(&format!("{dir}/type")).as_deref() != Some("Battery") {
            continue;
        }
        let percent = read_num(&format!("{dir}/capacity"))?;
        let status = read_trim(&format!("{dir}/status")).unwrap_or_default();
        return Some(Battery { percent, charging: status == "Charging" || status == "Full" });
    }
    None
}

/// Local time as "HH:MM"
pub fn clock() -> String {
    // SAFETY: time() and localtime_r() with valid pointers.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        format!("{:02}:{:02}", tm.tm_hour, tm.tm_min)
    }
}

/// Local time as "YYYYmmdd-HHMMSS" (file names)
pub fn timestamp() -> String {
    // SAFETY: as in clock().
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}",
            tm.tm_year + 1900,
            tm.tm_mon + 1,
            tm.tm_mday,
            tm.tm_hour,
            tm.tm_min,
            tm.tm_sec
        )
    }
}

/// "RAM 312/981 MB   zram 40 MB   CPU 52 C"
pub fn line() -> String {
    let (mut total, mut avail) = (0u64, 0u64);
    if let Ok(m) = std::fs::read_to_string("/proc/meminfo") {
        for l in m.lines() {
            let mut it = l.split_whitespace();
            match (it.next(), it.next().and_then(|v| v.parse().ok())) {
                (Some("MemTotal:"), Some(v)) => total = v,
                (Some("MemAvailable:"), Some(v)) => avail = v,
                _ => {}
            }
        }
    }
    let mut s = format!("RAM {}/{} MB", (total - avail.min(total)) / 1024, total / 1024);
    // mm_stat: orig_data_size compr_data_size mem_used_total ...
    if let Some(used) = read_trim("/sys/block/zram0/mm_stat")
        .and_then(|l| l.split_whitespace().nth(2).and_then(|v| v.parse::<u64>().ok()))
    {
        s += &format!("   zram {} MB", used >> 20);
    }
    if let Some(t) = read_num::<i64>("/sys/class/thermal/thermal_zone0/temp").filter(|&t| t > 0) {
        s += &format!("   CPU {} C", t / 1000);
    }
    s
}
