// SPDX-License-Identifier: GPL-3.0-or-later
//! Stand-in for agent G's lease.rs (contract C11) so that kms.rs builds on
//! the F branch. Delete at merge: G's src/ui/src/lease.rs replaces it.

use std::fs::File;
use std::os::fd::FromRawFd;

/// The lease fd named by AARKOS_DRM_LEASE_FD, already open
pub fn card_from_env() -> Option<File> {
    let n: i32 = std::env::var("AARKOS_DRM_LEASE_FD").ok()?.trim().parse().ok()?;
    if n < 0 {
        return None;
    }
    // SAFETY: the variable names an fd inherited for this purpose.
    Some(unsafe { File::from_raw_fd(n) })
}
