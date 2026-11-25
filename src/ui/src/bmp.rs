// SPDX-License-Identifier: GPL-3.0-or-later
//! Screenshots as 24-bit BMP files (readable everywhere, no compression
//! library needed).

use std::io;

use crate::draw::Canvas;

pub fn write(c: &Canvas, path: &str) -> io::Result<()> {
    let rowlen = (c.w as usize * 3 + 3) & !3;
    let data = rowlen * c.h as usize;
    let mut out = Vec::with_capacity(54 + data);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + data as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes()); // pixel data offset
    out.extend_from_slice(&40u32.to_le_bytes()); // BITMAPINFOHEADER
    out.extend_from_slice(&c.w.to_le_bytes());
    out.extend_from_slice(&c.h.to_le_bytes()); // positive: bottom-up rows
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // no compression
    out.extend_from_slice(&(data as u32).to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    for y in (0..c.h as usize).rev() {
        let start = out.len();
        for &p in &c.px[y * c.w as usize..][..c.w as usize] {
            out.extend_from_slice(&[p as u8, (p >> 8) as u8, (p >> 16) as u8]);
        }
        out.resize(start + rowlen, 0);
    }
    std::fs::write(path, out)
}
