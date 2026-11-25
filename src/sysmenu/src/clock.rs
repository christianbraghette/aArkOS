// SPDX-License-Identifier: GPL-3.0-or-later
//! Setting the date and time (Settings › System › Date and time): the system
//! clock from a local time, then the RTC (`hwclock -w`), so the time
//! survives a power off.

use std::io;
use std::process::{Command, Stdio};

/// The years the date page offers (the RTC keeps two digits)
pub const YEAR_MIN: i32 = 2000;
pub const YEAR_MAX: i32 = 2099;

pub const MONTHS: [&str; 12] =
    ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

pub fn is_leap(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

/// Days in `month` (1-12) of `year`; 0 for a month out of range
pub fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// A date and time that exists (and that the RTC can hold)
pub fn valid(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> bool {
    (YEAR_MIN..=YEAR_MAX).contains(&year)
        && (1..=12).contains(&month)
        && day >= 1
        && day <= days_in_month(year, month)
        && hour < 24
        && minute < 60
}

/// The local time now: [year, month, day, hour, minute]
pub fn now_local() -> [i32; 5] {
    // SAFETY: time() and localtime_r() with valid pointers.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&now, &mut tm);
        [tm.tm_year + 1900, tm.tm_mon + 1, tm.tm_mday, tm.tm_hour, tm.tm_min]
    }
}

/// Set the system clock to this local time (seconds = 0), then write it to
/// the RTC
pub fn set_local(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> io::Result<()> {
    if !valid(year, month, day, hour, minute) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "no such date"));
    }
    // SAFETY: mktime and clock_settime with valid, initialised structs.
    unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        tm.tm_year = year - 1900;
        tm.tm_mon = month as i32 - 1;
        tm.tm_mday = day as i32;
        tm.tm_hour = hour as i32;
        tm.tm_min = minute as i32;
        // let the time zone rules decide summer time
        tm.tm_isdst = -1;
        let t = libc::mktime(&mut tm);
        if t == -1 {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "no such local time"));
        }
        // zeroed: musl's timespec has padding on some targets
        let mut ts: libc::timespec = std::mem::zeroed();
        ts.tv_sec = t;
        if libc::clock_settime(libc::CLOCK_REALTIME, &ts) != 0 {
            return Err(io::Error::last_os_error());
        }
    }
    let st = Command::new("hwclock")
        .arg("-w")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;
    if !st.success() {
        return Err(io::Error::other("hwclock -w failed"));
    }
    ui::log::log(
        "sysmenu",
        &format!("clock set to {year:04}-{month:02}-{day:02} {hour:02}:{minute:02}"),
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leap_years() {
        assert!(is_leap(2024));
        assert!(is_leap(2000));
        assert!(!is_leap(2100));
        assert!(!is_leap(2026));
    }

    #[test]
    fn month_lengths() {
        assert_eq!(days_in_month(2026, 1), 31);
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2028, 2), 29);
        assert_eq!(days_in_month(2026, 4), 30);
        assert_eq!(days_in_month(2026, 12), 31);
        assert_eq!(days_in_month(2026, 0), 0);
        assert_eq!(days_in_month(2026, 13), 0);
    }

    #[test]
    fn validation() {
        assert!(valid(2026, 11, 25, 21, 47));
        assert!(valid(2028, 2, 29, 0, 0));
        assert!(!valid(2026, 2, 29, 0, 0));
        assert!(!valid(2026, 4, 31, 0, 0));
        assert!(!valid(2026, 6, 0, 0, 0));
        assert!(!valid(2026, 13, 1, 0, 0));
        assert!(!valid(2026, 1, 1, 24, 0));
        assert!(!valid(2026, 1, 1, 23, 60));
        assert!(!valid(1999, 12, 31, 23, 59));
        assert!(!valid(2100, 1, 1, 0, 0));
        assert!(valid(2099, 12, 31, 23, 59));
    }

    #[test]
    fn bad_date_is_refused_before_touching_the_clock() {
        let e = set_local(2026, 2, 30, 12, 0).unwrap_err();
        assert_eq!(e.kind(), io::ErrorKind::InvalidInput);
    }
}
