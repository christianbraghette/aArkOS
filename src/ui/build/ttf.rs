// SPDX-License-Identifier: GPL-3.0-or-later
//! The pixel font as TrueType fonts (for build.rs): each glyph's ink, a
//! rectangle per run of "#" in a row, a font pixel 100 units square in a
//! 1000-unit em. At 10 points one font pixel is one point: in egui at two
//! pixels per point, and in QML at font.pixelSize 20, it is 2x2 screen
//! pixels, as the pocket kit draws. The ascent is the baseline row, so the
//! top of a line is the top of the glyph rows (art::text draws from there).
//!
//! The tables are the few a TrueType font needs (head, hhea, maxp, OS/2,
//! hmtx, cmap, loca, glyf, name, post), written by hand: no font library
//! at build time, and no tool outside cargo.

const UNIT: i32 = 100;

/// One glyph: its character, its advance (pixels, the space after it
/// included) and its ink rows from the top
pub struct Glyph {
    pub ch: char,
    pub advance: i32,
    pub rows: Vec<u32>,
}

struct Out(Vec<u8>);

impl Out {
    fn u8(&mut self, v: u8) {
        self.0.push(v);
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn i16(&mut self, v: i16) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn i64(&mut self, v: i64) {
        self.0.extend_from_slice(&v.to_be_bytes());
    }
    fn pad4(&mut self) {
        while self.0.len() % 4 != 0 {
            self.0.push(0);
        }
    }
}

fn checksum(b: &[u8]) -> u32 {
    let mut sum = 0u32;
    for c in b.chunks(4) {
        let mut w = [0u8; 4];
        w[..c.len()].copy_from_slice(c);
        sum = sum.wrapping_add(u32::from_be_bytes(w));
    }
    sum
}

/// The rectangles of a glyph's ink, in font units: (x0, y0, x1, y1), y up
fn rects(rows: &[u32], baseline: i32) -> Vec<(i32, i32, i32, i32)> {
    let mut out = Vec::new();
    for (r, bits) in rows.iter().enumerate() {
        let (top, bottom) = ((baseline - r as i32) * UNIT, (baseline - r as i32 - 1) * UNIT);
        let mut x = 0;
        while x < 32 {
            if bits & 1 << x == 0 {
                x += 1;
                continue;
            }
            let x0 = x;
            while x < 32 && bits & 1 << x != 0 {
                x += 1;
            }
            out.push((x0 * UNIT, bottom, x * UNIT, top));
        }
    }
    out
}

/// A TrueType font of `glyphs` (rows high, baseline the row the letters
/// sit on), family `family`, bold or not
pub fn font(family: &str, bold: bool, rows: i32, baseline: i32, glyphs: &[Glyph]) -> Vec<u8> {
    let mut glyphs: Vec<&Glyph> = glyphs.iter().collect();
    glyphs.sort_by_key(|g| g.ch);
    glyphs.dedup_by_key(|g| g.ch);
    let ascent = baseline * UNIT;
    let descent = (rows - baseline) * UNIT;
    let n = glyphs.len() + 1; // .notdef first

    // glyf, loca, hmtx
    let mut glyf = Out(Vec::new());
    let mut loca = vec![0u32];
    let mut hmtx = Out(Vec::new());
    hmtx.u16(3 * UNIT as u16);
    hmtx.i16(0);
    loca.push(0);
    let (mut max_pts, mut max_contours) = (0usize, 0usize);
    let (mut bx0, mut by0, mut bx1, mut by1) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
    let (mut adv_max, mut min_lsb, mut min_rsb, mut max_ext) = (0i32, i32::MAX, i32::MAX, 0i32);
    let mut adv_sum = 0i64;
    for g in &glyphs {
        let rs = rects(&g.rows, baseline);
        let adv = g.advance * UNIT;
        adv_max = adv_max.max(adv);
        adv_sum += adv as i64;
        if rs.is_empty() {
            hmtx.u16(adv as u16);
            hmtx.i16(0);
            loca.push(glyf.0.len() as u32);
            continue;
        }
        let x0 = rs.iter().map(|r| r.0).min().unwrap();
        let y0 = rs.iter().map(|r| r.1).min().unwrap();
        let x1 = rs.iter().map(|r| r.2).max().unwrap();
        let y1 = rs.iter().map(|r| r.3).max().unwrap();
        (bx0, by0, bx1, by1) = (bx0.min(x0), by0.min(y0), bx1.max(x1), by1.max(y1));
        min_lsb = min_lsb.min(x0);
        min_rsb = min_rsb.min(adv - x1);
        max_ext = max_ext.max(x1);
        max_pts = max_pts.max(rs.len() * 4);
        max_contours = max_contours.max(rs.len());
        hmtx.u16(adv as u16);
        hmtx.i16(x0 as i16);
        glyf.i16(rs.len() as i16);
        for v in [x0, y0, x1, y1] {
            glyf.i16(v as i16);
        }
        for k in 0..rs.len() {
            glyf.u16((k * 4 + 3) as u16);
        }
        glyf.u16(0); // no instructions
        for _ in 0..rs.len() * 4 {
            glyf.u8(1); // on the curve, coordinates as 16-bit deltas
        }
        // clockwise from the top left: the outer contour of a TrueType glyph
        let pts: Vec<(i32, i32)> =
            rs.iter().flat_map(|&(x0, y0, x1, y1)| [(x0, y1), (x1, y1), (x1, y0), (x0, y0)]).collect();
        let mut last = 0;
        for &(x, _) in &pts {
            glyf.i16((x - last) as i16);
            last = x;
        }
        last = 0;
        for &(_, y) in &pts {
            glyf.i16((y - last) as i16);
            last = y;
        }
        glyf.pad4();
        loca.push(glyf.0.len() as u32);
    }
    if bx0 == i32::MAX {
        (bx0, by0, bx1, by1, min_lsb, min_rsb) = (0, 0, 0, 0, 0, 0);
    }
    let mut loca_t = Out(Vec::new());
    for o in &loca {
        loca_t.u32(*o);
    }

    // head (its checksum adjustment is set at the end)
    let mut head = Out(Vec::new());
    head.u32(0x0001_0000);
    head.u32(0x0001_0000);
    head.u32(0);
    head.u32(0x5F0F_3CF5);
    head.u16(0x000B); // baseline at 0, lsb at 0, integer scaling
    head.u16(1000);
    head.i64(0);
    head.i64(0);
    for v in [bx0, by0, bx1, by1] {
        head.i16(v as i16);
    }
    head.u16(if bold { 1 } else { 0 });
    head.u16(8);
    head.i16(2);
    head.i16(1); // long loca
    head.i16(0);

    let mut hhea = Out(Vec::new());
    hhea.u32(0x0001_0000);
    hhea.i16(ascent as i16);
    hhea.i16(-descent as i16);
    hhea.i16(0);
    hhea.u16(adv_max as u16);
    hhea.i16(min_lsb as i16);
    hhea.i16(min_rsb as i16);
    hhea.i16(max_ext as i16);
    hhea.i16(1);
    hhea.i16(0);
    hhea.i16(0);
    for _ in 0..4 {
        hhea.i16(0);
    }
    hhea.i16(0);
    hhea.u16(n as u16);

    let mut maxp = Out(Vec::new());
    maxp.u32(0x0001_0000);
    maxp.u16(n as u16);
    maxp.u16(max_pts as u16);
    maxp.u16(max_contours as u16);
    maxp.u16(0);
    maxp.u16(0);
    maxp.u16(2);
    for _ in 0..8 {
        maxp.u16(0);
    }

    let first = glyphs.first().map_or(32, |g| (g.ch as u32).min(0xffff)) as u16;
    let last = glyphs.last().map_or(32, |g| (g.ch as u32).min(0xffff)) as u16;
    let mut os2 = Out(Vec::new());
    os2.u16(4);
    os2.i16((adv_sum / glyphs.len().max(1) as i64) as i16);
    os2.u16(if bold { 700 } else { 400 });
    os2.u16(5);
    os2.u16(0);
    // subscript and superscript sizes and offsets, strikeout
    for v in [650, 600, 0, 75, 650, 600, 0, 350, 50, 250] {
        os2.i16(v);
    }
    os2.i16(0);
    for _ in 0..10 {
        os2.u8(0);
    }
    os2.u32(1); // Basic Latin
    os2.u32(0);
    os2.u32(0);
    os2.u32(0);
    os2.0.extend_from_slice(b"AARK");
    os2.u16(if bold { 0x20 | 0x80 } else { 0x40 | 0x80 }); // BOLD or REGULAR, USE_TYPO_METRICS
    os2.u16(first);
    os2.u16(last);
    os2.i16(ascent as i16);
    os2.i16(-descent as i16);
    os2.i16(0);
    os2.u16(ascent as u16);
    os2.u16(descent as u16);
    os2.u32(1);
    os2.u32(0);
    os2.i16((baseline - 2).max(1) as i16 * UNIT as i16);
    os2.i16(baseline as i16 * UNIT as i16);
    os2.u16(0);
    os2.u16(32);
    os2.u16(0);

    // cmap: format 4, one segment per character, then the end segment
    let bmp: Vec<(u16, u16)> = glyphs
        .iter()
        .enumerate()
        .filter(|(_, g)| (g.ch as u32) < 0xffff)
        .map(|(i, g)| (g.ch as u16, (i + 1) as u16))
        .collect();
    let seg = bmp.len() + 1;
    let mut sub = Out(Vec::new());
    let p2 = (1u16 << (15 - (seg as u16).leading_zeros())) as u16;
    sub.u16(4);
    sub.u16((16 + 8 * seg) as u16);
    sub.u16(0);
    sub.u16((seg * 2) as u16);
    sub.u16(p2 * 2);
    sub.u16(p2.trailing_zeros() as u16);
    sub.u16((seg as u16 - p2) * 2);
    for (c, _) in &bmp {
        sub.u16(*c);
    }
    sub.u16(0xffff);
    sub.u16(0);
    for (c, _) in &bmp {
        sub.u16(*c);
    }
    sub.u16(0xffff);
    for (c, g) in &bmp {
        sub.u16(g.wrapping_sub(*c));
    }
    sub.u16(1);
    for _ in 0..seg {
        sub.u16(0);
    }
    let mut cmap = Out(Vec::new());
    cmap.u16(0);
    cmap.u16(1);
    cmap.u16(3);
    cmap.u16(1);
    cmap.u32(12);
    cmap.0.extend_from_slice(&sub.0);

    // name: family, style, unique id, full name, PostScript name
    let style = "Regular";
    let ps: String = family.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>() + "-Regular";
    let names = [
        (1u16, family.to_string()),
        (2, style.to_string()),
        (3, format!("{family} {style}")),
        (4, family.to_string()),
        (6, ps),
    ];
    let mut strings = Vec::new();
    let mut name = Out(Vec::new());
    name.u16(0);
    name.u16(names.len() as u16);
    name.u16((6 + 12 * names.len()) as u16);
    for (id, s) in &names {
        let utf16: Vec<u8> = s.encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
        name.u16(3);
        name.u16(1);
        name.u16(0x409);
        name.u16(*id);
        name.u16(utf16.len() as u16);
        name.u16(strings.len() as u16);
        strings.extend_from_slice(&utf16);
    }
    name.0.extend_from_slice(&strings);

    let mut post = Out(Vec::new());
    post.u32(0x0003_0000);
    post.u32(0);
    post.i16(-UNIT as i16);
    post.i16(UNIT as i16 / 2);
    for _ in 0..5 {
        post.u32(0);
    }

    // the file: the table directory, then the tables in tag order
    let mut tables: Vec<(&[u8; 4], Vec<u8>)> = vec![
        (b"OS/2", os2.0),
        (b"cmap", cmap.0),
        (b"glyf", glyf.0),
        (b"head", head.0),
        (b"hhea", hhea.0),
        (b"hmtx", hmtx.0),
        (b"loca", loca_t.0),
        (b"maxp", maxp.0),
        (b"name", name.0),
        (b"post", post.0),
    ];
    tables.sort_by_key(|t| *t.0);
    let nt = tables.len() as u16;
    let p2 = 1u16 << (15 - nt.leading_zeros());
    let mut f = Out(Vec::new());
    f.u32(0x0001_0000);
    f.u16(nt);
    f.u16(p2 * 16);
    f.u16(p2.trailing_zeros() as u16);
    f.u16(nt * 16 - p2 * 16);
    let mut offset = 12 + 16 * tables.len();
    let mut head_at = 0;
    for (tag, data) in &tables {
        f.0.extend_from_slice(*tag);
        f.u32(checksum(data));
        f.u32(offset as u32);
        f.u32(data.len() as u32);
        if *tag == b"head" {
            head_at = offset;
        }
        offset += data.len().div_ceil(4) * 4;
    }
    for (_, data) in &tables {
        f.0.extend_from_slice(data);
        f.pad4();
    }
    let adj = 0xB1B0_AFBAu32.wrapping_sub(checksum(&f.0));
    f.0[head_at + 8..head_at + 12].copy_from_slice(&adj.to_be_bytes());
    f.0
}
