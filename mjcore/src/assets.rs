// Resource interpretation adapted from MarkovJunior, Copyright (c) 2022 Maxim Gumin (MIT).
use super::*;
use std::{
    io::Read,
    path::{Component, Path, PathBuf},
};

pub struct Assets {
    root: R<PathBuf>,
}
impl Assets {
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.canonicalize().map_err(|e| e.to_string()),
        }
    }

    fn read(&self, path: &str, limit: u64) -> R<Vec<u8>> {
        let rel = Path::new(path);
        if path.contains([':', '\\'])
            || !rel.components().all(|c| matches!(c, Component::Normal(_)))
        {
            return Err(format!("invalid resource path {path}"));
        }
        let err = |e: std::io::Error| format!("{path}: {e}");
        let root = self.root.as_ref().map_err(Clone::clone)?;
        let file = root.join(rel).canonicalize().map_err(err)?;
        if !file.starts_with(root) || !file.is_file() {
            return Err(format!("invalid resource {path}"));
        }
        let mut bytes = Vec::new();
        std::fs::File::open(&file)
            .map_err(err)?
            .take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(err)?;
        if bytes.len() as u64 > limit {
            return Err(format!("resource too large {path}"));
        }
        Ok(bytes)
    }

    pub fn xml(&self, path: &str) -> R<Xml> {
        if !path.ends_with(".xml") {
            return Err("expected XML".into());
        }
        let bytes = self.read(path, 4 << 20)?;
        let s = std::str::from_utf8(&bytes).map_err(|e| e.to_string())?;
        xml::parse(s.trim_start_matches('\u{feff}')).map_err(|e| format!("{path}: {e}"))
    }

    pub fn bitmap(&self, path: &str) -> R<(Vec<i32>, [usize; 3])> {
        let b = self.read(path, 64 << 20)?;
        if path.ends_with(".vox") {
            return vox(&b).map_err(|e| format!("{path}: {e}"));
        }
        if !path.ends_with(".png") {
            return Err("expected VOX or PNG".into());
        }
        let im = png::decode(&b, 256 << 20).map_err(|e| format!("{path}: {e}"))?;
        let colors = im
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .map(|&[r, g, b, a]| i32::from_be_bytes([a, r, g, b]))
            .collect();
        Ok((colors, [im.w, im.h, 1]))
    }
}

fn vox(bytes: &[u8]) -> R<(Vec<i32>, [usize; 3])> {
    let mut rest = bytes
        .get(8..)
        .filter(|_| bytes.starts_with(b"VOX "))
        .ok_or("bad VOX header")?;
    let mut dims = None;
    let mut result = None;
    let le = |s: &[u8]| u32::from_le_bytes([s[0], s[1], s[2], s[3]]) as usize;
    while !rest.is_empty() {
        let header = rest.get(..12).ok_or("truncated VOX chunk")?;
        let n = le(&header[4..]);
        let payload = rest[12..].get(..n).ok_or("truncated VOX data")?;
        rest = &rest[12 + n..];
        match &header[..4] {
            b"SIZE" => {
                if n < 12 {
                    return Err("invalid VOX size".into());
                }
                dims = Some([le(payload), le(&payload[4..]), le(&payload[8..])]);
            }
            b"XYZI" => {
                let dim = dims.take().ok_or("missing VOX size")?;
                if n < 4 || (n - 4) % 4 != 0 || le(payload) != (n - 4) / 4 {
                    return Err("bad VOX voxel count".into());
                }
                // Upstream returns the last frame. Materialize only that frame.
                result = Some((dim, volume(dim)?, payload[4..].as_chunks::<4>().0));
            }
            _ => {}
        }
    }
    let (dim @ [w, h, d], size, voxels) = result.ok_or("missing VOX data")?;
    let mut state = vec![-1; size];
    for &[x, y, z, c] in voxels {
        let [x, y, z] = [x, y, z].map(usize::from);
        if x >= w || y >= h || z >= d {
            return Err("VOX coordinate outside grid".into());
        }
        state[x + w * (y + h * z)] = c as i32;
    }
    Ok((state, dim))
}

#[test]
fn vox_empty_and_bounds() {
    let mut data=b"VOX \x96\0\0\0SIZE\x0c\0\0\0\0\0\0\0\x02\0\0\0\x01\0\0\0\x01\0\0\0XYZI\x08\0\0\0\0\0\0\0\x01\0\0\0\x01\0\0\x03".to_vec();
    assert_eq!(vox(&data).unwrap(), (vec![-1, 3], [2, 1, 1]));
    let i = data.len() - 4;
    data[i] = 2;
    assert!(vox(&data).is_err());
    assert!(Assets::new(Path::new(".")).xml("../x.xml").is_err());
}

// Adapted from FormFrame src/img_decode.rs (AGPL-3.0-or-later).
mod png {
    use super::R;
    fn fail<T>(msg: &str) -> R<T> {
        Err(msg.into())
    }
    pub struct DecodedImage {
        pub w: usize,
        pub h: usize,
        pub rgba: Vec<u8>,
    }

    const MAX_PIXELS: usize = 4096 * 4096;
    pub(crate) fn check_working_bytes(w: usize, h: usize, need: usize, budget: usize) -> R<()> {
        if need > budget {
            return fail(&format!(
                "texture {w}x{h} px needs {need} bytes, exceeds working-memory budget of {budget} bytes"
            ));
        }
        Ok(())
    }
    fn crc32(bytes: &[u8]) -> u32 {
        let mut crc = !0u32;
        for &b in bytes {
            crc ^= u32::from(b);
            for _ in 0..8 {
                crc = (crc >> 1) ^ ((0u32.wrapping_sub(crc & 1)) & 0xedb88320);
            }
        }
        !crc
    }

    struct BitReaderLsb<'a> {
        data: &'a [u8],
        byte_pos: usize,
        bit_buf: u64,
        bit_count: u8,
    }

    impl<'a> BitReaderLsb<'a> {
        fn new(data: &'a [u8]) -> Self {
            Self {
                data,
                byte_pos: 0,
                bit_buf: 0,
                bit_count: 0,
            }
        }
        #[inline]
        fn ensure(&mut self, n: u8) -> R<()> {
            while self.bit_count < n {
                if self.byte_pos >= self.data.len() {
                    return fail("unexpected EOF in deflate stream");
                }
                self.bit_buf |= u64::from(self.data[self.byte_pos]) << self.bit_count;
                self.byte_pos += 1;
                self.bit_count += 8;
            }
            Ok(())
        }
        #[inline]
        fn read_bits(&mut self, n: u8) -> R<u32> {
            if n == 0 {
                return Ok(0);
            }
            self.ensure(n)?;
            let val = (self.bit_buf & ((1u64 << n) - 1)) as u32;
            self.bit_buf >>= n;
            self.bit_count -= n;
            Ok(val)
        }
        fn align_byte(&mut self) {
            let drop = self.bit_count % 8;
            self.bit_buf >>= drop;
            self.bit_count -= drop;
        }
        fn read_aligned_bytes(&mut self, len: usize) -> R<&'a [u8]> {
            self.align_byte();
            let buffered_bytes = (self.bit_count / 8) as usize;
            self.byte_pos -= buffered_bytes;
            self.bit_buf = 0;
            self.bit_count = 0;
            let end = self.byte_pos.checked_add(len).ok_or("deflate overflow")?;
            let slice = self
                .data
                .get(self.byte_pos..end)
                .ok_or("truncated deflate stored block")?;
            self.byte_pos = end;
            Ok(slice)
        }
    }

    struct DeflateHuff {
        counts: [u16; 16],
        symbols: Vec<u16>,
    }

    impl DeflateHuff {
        fn from_lengths(lengths: &[u8]) -> R<Self> {
            let mut counts = [0u16; 16];
            for &l in lengths {
                if (l as usize) >= 16 {
                    return fail("invalid deflate code length");
                }
                if l > 0 {
                    counts[l as usize] += 1;
                }
            }
            let mut offsets = [0u16; 16];
            let mut sum = 0u16;
            for bits in 1..16 {
                offsets[bits] = sum;
                sum = sum.saturating_add(counts[bits]);
            }
            let mut symbols = vec![0u16; sum as usize];
            for (sym, &l) in lengths.iter().enumerate() {
                if l > 0 {
                    let idx = offsets[l as usize] as usize;
                    symbols[idx] = sym as u16;
                    offsets[l as usize] += 1;
                }
            }
            Ok(Self { counts, symbols })
        }
        #[inline]
        fn decode(&self, r: &mut BitReaderLsb<'_>) -> R<u16> {
            let mut code = 0i32;
            let mut first = 0i32;
            let mut index = 0i32;
            for len in 1..=15 {
                code |= r.read_bits(1)? as i32;
                let count = self.counts[len] as i32;
                if code - count < first {
                    return Ok(self.symbols[(index + (code - first)) as usize]);
                }
                index += count;
                first += count;
                first <<= 1;
                code <<= 1;
            }
            fail("invalid deflate huffman code")
        }
    }

    fn inflate_zlib(zlib: &[u8], expected_max: usize) -> R<Vec<u8>> {
        if zlib.len() < 6 {
            return fail("zlib stream too short");
        }
        let cmf = zlib[0];
        let flg = zlib[1];
        if (cmf & 0x0F) != 8 || (((u16::from(cmf) << 8) | u16::from(flg)) % 31) != 0 {
            return fail("invalid zlib header");
        }
        let mut start = 2;
        if (flg & 0x20) != 0 {
            start += 4;
        }
        if start >= zlib.len() {
            return fail("truncated zlib payload");
        }
        let mut r = BitReaderLsb::new(&zlib[start..]);
        let mut out = Vec::with_capacity(expected_max.min(4 << 20));
        const LEN_BASE: [u16; 29] = [
            3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99,
            115, 131, 163, 195, 227, 258,
        ];
        const LEN_EXTRA: [u8; 29] = [
            0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
        ];
        const DIST_BASE: [u16; 30] = [
            1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025,
            1537, 2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
        ];
        const DIST_EXTRA: [u8; 30] = [
            0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12,
            12, 13, 13,
        ];
        const CL_ORDER: [usize; 19] = [
            16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
        ];
        loop {
            let bfinal = r.read_bits(1)?;
            let btype = r.read_bits(2)?;
            match btype {
                0 => {
                    let hdr = r.read_aligned_bytes(4)?;
                    let len = u16::from_le_bytes([hdr[0], hdr[1]]);
                    let nlen = u16::from_le_bytes([hdr[2], hdr[3]]);
                    if len != !nlen {
                        return fail("deflate stored length mismatch");
                    }
                    let raw = r.read_aligned_bytes(len as usize)?;
                    if out.len() + raw.len() > expected_max {
                        return fail("decompressed PNG exceeds memory cap");
                    }
                    out.extend_from_slice(raw);
                }
                1 | 2 => {
                    let (lit_huff, dist_huff) = if btype == 1 {
                        let mut ll = [0u8; 288];
                        ll[..144].fill(8);
                        ll[144..256].fill(9);
                        ll[256..280].fill(7);
                        ll[280..288].fill(8);
                        let dl = [5u8; 32];
                        (
                            DeflateHuff::from_lengths(&ll)?,
                            DeflateHuff::from_lengths(&dl)?,
                        )
                    } else {
                        let hlit = r.read_bits(5)? as usize + 257;
                        let hdist = r.read_bits(5)? as usize + 1;
                        let hclen = r.read_bits(4)? as usize + 4;
                        let mut cl_lens = [0u8; 19];
                        for &idx in CL_ORDER.iter().take(hclen) {
                            cl_lens[idx] = r.read_bits(3)? as u8;
                        }
                        let cl_huff = DeflateHuff::from_lengths(&cl_lens)?;
                        let total = hlit + hdist;
                        let mut lens = Vec::with_capacity(total);
                        while lens.len() < total {
                            let sym = cl_huff.decode(&mut r)?;
                            match sym {
                                0..=15 => lens.push(sym as u8),
                                16 => {
                                    let prev = *lens.last().ok_or("bad deflate repeat")?;
                                    let rep = r.read_bits(2)? as usize + 3;
                                    lens.resize((lens.len() + rep).min(total), prev);
                                }
                                17 => {
                                    let rep = r.read_bits(3)? as usize + 3;
                                    lens.resize((lens.len() + rep).min(total), 0);
                                }
                                18 => {
                                    let rep = r.read_bits(7)? as usize + 11;
                                    lens.resize((lens.len() + rep).min(total), 0);
                                }
                                _ => return fail("bad deflate code length symbol"),
                            }
                        }
                        if lens.len() != total {
                            return fail("deflate code length count mismatch");
                        }
                        (
                            DeflateHuff::from_lengths(&lens[..hlit])?,
                            DeflateHuff::from_lengths(&lens[hlit..])?,
                        )
                    };
                    loop {
                        let sym = lit_huff.decode(&mut r)?;
                        if sym < 256 {
                            if out.len() >= expected_max {
                                return fail("decompressed PNG exceeds memory cap");
                            }
                            out.push(sym as u8);
                        } else if sym == 256 {
                            break;
                        } else {
                            let li = (sym as usize).checked_sub(257).ok_or("bad deflate len")?;
                            if li >= LEN_BASE.len() {
                                return fail("bad deflate length code");
                            }
                            let len = LEN_BASE[li] as usize + r.read_bits(LEN_EXTRA[li])? as usize;
                            let di = dist_huff.decode(&mut r)? as usize;
                            if di >= DIST_BASE.len() {
                                return fail("bad deflate distance code");
                            }
                            let dist =
                                DIST_BASE[di] as usize + r.read_bits(DIST_EXTRA[di])? as usize;
                            if dist == 0 || dist > out.len() {
                                return fail("invalid deflate back-reference");
                            }
                            if out.len() + len > expected_max {
                                return fail("decompressed PNG exceeds memory cap");
                            }
                            for _ in 0..len {
                                let b = out[out.len() - dist];
                                out.push(b);
                            }
                        }
                    }
                }
                _ => return fail("unsupported deflate block type"),
            }
            if bfinal != 0 {
                break;
            }
        }
        Ok(out)
    }

    fn paeth(a: u8, b: u8, c: u8) -> u8 {
        let a = i32::from(a);
        let b = i32::from(b);
        let c = i32::from(c);
        let p = a + b - c;
        let pa = (p - a).abs();
        let pb = (p - b).abs();
        let pc = (p - c).abs();
        if pa <= pb && pa <= pc {
            a as u8
        } else if pb <= pc {
            b as u8
        } else {
            c as u8
        }
    }

    fn unfilter_png(raw: &[u8], row_bytes: usize, h: usize, bpp: usize) -> R<Vec<u8>> {
        let stride = row_bytes + 1;
        if raw.len() < h * stride {
            return fail("truncated PNG scanlines");
        }
        let mut out = vec![0u8; h * row_bytes];
        for y in 0..h {
            let src = &raw[y * stride..(y + 1) * stride];
            let filter = src[0];
            let line = &src[1..];
            let cur_start = y * row_bytes;
            for x in 0..row_bytes {
                let a = if x >= bpp {
                    out[cur_start + x - bpp]
                } else {
                    0
                };
                let b = if y > 0 {
                    out[(y - 1) * row_bytes + x]
                } else {
                    0
                };
                let c = if x >= bpp && y > 0 {
                    out[(y - 1) * row_bytes + x - bpp]
                } else {
                    0
                };
                let v = match filter {
                    0 => line[x],
                    1 => line[x].wrapping_add(a),
                    2 => line[x].wrapping_add(b),
                    3 => line[x].wrapping_add(((u16::from(a) + u16::from(b)) >> 1) as u8),
                    4 => line[x].wrapping_add(paeth(a, b, c)),
                    _ => return fail("unsupported PNG scanline filter"),
                };
                out[cur_start + x] = v;
            }
        }
        Ok(out)
    }

    pub(super) fn decode(bytes: &[u8], budget: usize) -> R<DecodedImage> {
        if bytes.len() < 33 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
            return fail("invalid PNG signature");
        }

        let mut pos = 8usize;
        let mut w = 0usize;
        let mut h = 0usize;
        let mut bit_depth = 0u8;
        let mut color_type = 0u8;
        let mut interlace = 0u8;
        let mut plte: Vec<[u8; 3]> = Vec::new();
        let mut trns: Vec<u8> = Vec::new();
        let mut idat = Vec::new();
        let mut seen_ihdr = false;
        while pos + 12 <= bytes.len() {
            let len = u32::from_be_bytes(
                bytes[pos..pos + 4]
                    .try_into()
                    .map_err(|_| "truncated PNG")?,
            ) as usize;
            let kind = &bytes[pos + 4..pos + 8];
            let end = (pos + 8).saturating_add(len);
            if end > bytes.len() - 4 {
                return fail("truncated PNG chunk");
            }
            let payload = &bytes[pos + 8..end];
            let expected_crc = u32::from_be_bytes(
                bytes[end..end + 4]
                    .try_into()
                    .map_err(|_| "truncated PNG")?,
            );
            if kind[0].is_ascii_uppercase() && crc32(&bytes[pos + 4..end]) != expected_crc {
                return fail("PNG checksum mismatch");
            }
            match kind {
                b"IHDR" => {
                    if len != 13 || seen_ihdr {
                        return fail("invalid PNG IHDR");
                    }
                    w = u32::from_be_bytes(payload[0..4].try_into().map_err(|_| "truncated PNG")?)
                        as usize;
                    h = u32::from_be_bytes(payload[4..8].try_into().map_err(|_| "truncated PNG")?)
                        as usize;
                    bit_depth = payload[8];
                    color_type = payload[9];
                    interlace = payload[12];
                    if payload[10] != 0 || payload[11] != 0 || interlace > 1 {
                        return fail("unsupported PNG compression/filter/interlace");
                    }
                    seen_ihdr = true;
                }
                b"PLTE" => {
                    let (colors, remainder) = payload.as_chunks::<3>();
                    if !remainder.is_empty() || colors.len() > 256 {
                        return fail("invalid PNG PLTE");
                    }
                    plte = colors.to_vec();
                }
                b"tRNS" => {
                    if payload.len() > 256 {
                        return fail("invalid PNG tRNS");
                    }
                    trns = payload.to_vec();
                }
                b"IDAT" => {
                    let new_len = idat.len().saturating_add(payload.len());
                    if new_len > idat.capacity() {
                        let new_cap = new_len.max(idat.capacity().saturating_mul(2)).max(8);
                        check_working_bytes(w, h, idat.capacity().saturating_add(new_cap), budget)?;
                    }
                    idat.extend_from_slice(payload);
                }
                b"IEND" => break,
                _ => {}
            }
            pos = end + 4;
        }
        if !seen_ihdr || w == 0 || h == 0 || w.saturating_mul(h) > MAX_PIXELS {
            return fail("invalid PNG dimensions");
        }
        let channels = match color_type {
            0 => 1usize,
            2 => 3,
            3 => 1,
            4 => 2,
            6 => 4,
            _ => return fail("unsupported PNG color type"),
        };
        if !matches!(
            (color_type, bit_depth),
            (0 | 3, 1 | 2 | 4 | 8) | (0 | 2 | 4 | 6, 8 | 16)
        ) {
            return fail("unsupported PNG bit depth");
        }
        let bits_per_px = channels * bit_depth as usize;
        let bpp = bits_per_px.div_ceil(8);
        let row_bytes = (w * bits_per_px).div_ceil(8);
        const ADAM7: [(usize, usize, usize, usize); 7] = [
            (0, 0, 8, 8),
            (4, 0, 8, 8),
            (0, 4, 4, 8),
            (2, 0, 4, 4),
            (0, 2, 2, 4),
            (1, 0, 2, 2),
            (0, 1, 1, 2),
        ];
        let passes: &[_] = if interlace == 0 {
            &[(0, 0, 1, 1)]
        } else {
            &ADAM7
        };
        let layout = |x0, y0, dx, dy| {
            let pw = w.saturating_sub(x0).div_ceil(dx);
            let ph = h.saturating_sub(y0).div_ceil(dy);
            let len = if pw == 0 {
                0
            } else {
                ph * ((pw * bits_per_px).div_ceil(8) + 1)
            };
            (pw, ph, len)
        };
        let max_raw: usize = passes
            .iter()
            .map(|&(x, y, dx, dy)| layout(x, y, dx, dy).2)
            .sum();
        // The inflater can grow its buffer, then scanline reconstruction also holds RGBA output.
        let working = idat
            .capacity()
            .saturating_add(max_raw * 2 + h * row_bytes + w * h * 4);
        check_working_bytes(w, h, working, budget)?;
        let raw = inflate_zlib(&idat, max_raw)?;
        if raw.len() != max_raw {
            return fail("truncated PNG scanlines");
        }
        let mut rgba = vec![255u8; w * h * 4];

        let decode_pass = |pass_data: &[u8],
                           pw: usize,
                           ph: usize,
                           x0: usize,
                           y0: usize,
                           dx: usize,
                           dy: usize,
                           out: &mut [u8]|
         -> R<()> {
            if pw == 0 || ph == 0 {
                return Ok(());
            }
            let row_bytes = (pw * bits_per_px).div_ceil(8);
            let unfilt = unfilter_png(pass_data, row_bytes, ph, bpp)?;
            let scale_sub = |v: u8| -> u8 {
                match bit_depth {
                    1 => {
                        if v != 0 {
                            255
                        } else {
                            0
                        }
                    }
                    2 => v * 85,
                    4 => v * 17,
                    _ => v,
                }
            };
            for py in 0..ph {
                let row = &unfilt[py * row_bytes..(py + 1) * row_bytes];
                let oy = y0 + py * dy;
                for px in 0..pw {
                    let ox = x0 + px * dx;
                    let dst = (oy * w + ox) * 4;
                    if bit_depth < 8 {
                        let bit_off = px * bit_depth as usize;
                        let byte = row[bit_off / 8];
                        let shift = 8 - bit_depth as usize - (bit_off % 8);
                        let mask = (1u8 << bit_depth) - 1;
                        let idx = (byte >> shift) & mask;
                        match color_type {
                            0 => {
                                let g = scale_sub(idx);
                                let a = if trns.len() >= 2
                                    && u16::from(idx) == u16::from_be_bytes([trns[0], trns[1]])
                                {
                                    0
                                } else {
                                    255
                                };
                                out[dst..dst + 4].copy_from_slice(&[g, g, g, a]);
                            }
                            3 => {
                                let c = *plte.get(idx as usize).ok_or("PNG palette OOB")?;
                                let a = *trns.get(idx as usize).unwrap_or(&255);
                                out[dst..dst + 4].copy_from_slice(&[c[0], c[1], c[2], a]);
                            }
                            _ => return fail("invalid sub-8bit PNG color type"),
                        }
                    } else if bit_depth == 8 {
                        let s = px * channels;
                        match color_type {
                            0 => {
                                let g = row[s];
                                let a = if trns.len() >= 2
                                    && u16::from(g) == u16::from_be_bytes([trns[0], trns[1]])
                                {
                                    0
                                } else {
                                    255
                                };
                                out[dst..dst + 4].copy_from_slice(&[g, g, g, a]);
                            }
                            2 => {
                                let (r, g, b) = (row[s], row[s + 1], row[s + 2]);
                                let a = if trns.len() >= 6
                                    && u16::from(r) == u16::from_be_bytes([trns[0], trns[1]])
                                    && u16::from(g) == u16::from_be_bytes([trns[2], trns[3]])
                                    && u16::from(b) == u16::from_be_bytes([trns[4], trns[5]])
                                {
                                    0
                                } else {
                                    255
                                };
                                out[dst..dst + 4].copy_from_slice(&[r, g, b, a]);
                            }
                            3 => {
                                let idx = row[s] as usize;
                                let c = *plte.get(idx).ok_or("PNG palette OOB")?;
                                let a = *trns.get(idx).unwrap_or(&255);
                                out[dst..dst + 4].copy_from_slice(&[c[0], c[1], c[2], a]);
                            }
                            4 => {
                                let g = row[s];
                                out[dst..dst + 4].copy_from_slice(&[g, g, g, row[s + 1]]);
                            }
                            6 => {
                                out[dst..dst + 4].copy_from_slice(&row[s..s + 4]);
                            }
                            _ => unreachable!(),
                        }
                    } else {
                        // ImageSharp rounds each full 16-bit channel, including alpha.
                        let sample = |i: usize| {
                            let v = u16::from_be_bytes([row[i], row[i + 1]]) as u32;
                            ((v * 255 + 32895) >> 16) as u8
                        };
                        let s = px * channels * 2;
                        match color_type {
                            0 => {
                                let g = sample(s);
                                let a = if trns.len() >= 2 && row[s..s + 2] == trns[0..2] {
                                    0
                                } else {
                                    255
                                };
                                out[dst..dst + 4].copy_from_slice(&[g, g, g, a]);
                            }
                            2 => {
                                let a = if trns.len() >= 6 && row[s..s + 6] == trns[0..6] {
                                    0
                                } else {
                                    255
                                };
                                out[dst..dst + 4].copy_from_slice(&[
                                    sample(s),
                                    sample(s + 2),
                                    sample(s + 4),
                                    a,
                                ]);
                            }
                            4 => {
                                out[dst..dst + 4].copy_from_slice(&[
                                    sample(s),
                                    sample(s),
                                    sample(s),
                                    sample(s + 2),
                                ]);
                            }
                            6 => {
                                out[dst..dst + 4].copy_from_slice(&[
                                    sample(s),
                                    sample(s + 2),
                                    sample(s + 4),
                                    sample(s + 6),
                                ]);
                            }
                            _ => return fail("unsupported 16-bit PNG color type"),
                        }
                    }
                }
            }
            Ok(())
        };

        let mut off = 0;
        for &(x0, y0, dx, dy) in passes {
            let (pw, ph, len) = layout(x0, y0, dx, dy);
            if len == 0 {
                continue;
            }
            decode_pass(&raw[off..off + len], pw, ph, x0, y0, dx, dy, &mut rgba)?;
            off += len;
        }
        Ok(DecodedImage { w, h, rgba })
    }
    #[test]
    fn png_compatibility() {
        // Two 16-bit greys, 0x00ff and 0xff00, with a noncritical tEXt checksum error.
        let png=b"\x89\x50\x4e\x47\x0d\x0a\x1a\x0a\x00\x00\x00\x0d\x49\x48\x44\x52\x00\x00\x00\x02\x00\x00\x00\x01\x10\x00\x00\x00\x00\x81\xd9\xfc\x15\x00\x00\x00\x03\x74\x45\x58\x74\x6b\x00\x76\xcb\x04\xf3\x91\x00\x00\x00\x0d\x49\x44\x41\x54\x78\x9c\x63\x60\xf8\xff\x9f\x01\x00\x05\x00\x01\xff\x09\x7a\x46\x2d\x00\x00\x00\x00\x49\x45\x4e\x44\xae\x42\x60\x82";
        assert_eq!(
            decode(png, 1 << 20).unwrap().rgba,
            [1, 1, 1, 255, 254, 254, 254, 255]
        );
        // Tall 8x2048 Adam7 greyscale with a filter byte per pass row.
        let tall=b"\x89\x50\x4e\x47\x0d\x0a\x1a\x0a\x00\x00\x00\x0d\x49\x48\x44\x52\x00\x00\x00\x08\x00\x00\x08\x00\x08\x00\x00\x00\x01\x49\xdf\x1d\xcb\x00\x00\x00\x2a\x49\x44\x41\x54\x78\x9c\xed\xc1\x31\x01\x00\x00\x00\xc2\xa0\xf5\x4f\x6d\x0a\x3f\xa0\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\xe0\x6f\x4f\x00\x00\x01\x03\x8c\x42\x2b\x00\x00\x00\x00\x49\x45\x4e\x44\xae\x42\x60\x82";
        assert_eq!(decode(tall, 1 << 20).unwrap().rgba.len(), 8 * 2048 * 4);
    }
}
