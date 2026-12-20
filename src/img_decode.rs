use crate::{R, fail};

pub struct DecodedImage {
    pub w: usize,
    pub h: usize,
    pub rgba: Vec<u8>,
}

const MAX_PIXELS: usize = 8192 * 8192;

pub fn probe_image_header(bytes: &[u8]) -> Option<(&'static str, usize, usize)> {
    if bytes.len() >= 24 && bytes.starts_with(b"\x89PNG\r\n\x1a\n") && &bytes[12..16] == b"IHDR" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]) as usize;
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]) as usize;
        if w > 0 && h > 0 {
            return Some(("image/png", w, h));
        }
    }
    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 {
        let mut i = 2;
        while i + 1 < bytes.len() {
            while i < bytes.len() && bytes[i] != 0xFF {
                i += 1;
            }
            while i < bytes.len() && bytes[i] == 0xFF {
                i += 1;
            }
            if i >= bytes.len() {
                break;
            }
            let marker = bytes[i];
            i += 1;
            if marker == 0x00 || (0xD0..=0xD8).contains(&marker) {
                continue;
            }
            if marker == 0xD9 || marker == 0xDA {
                break;
            }
            if i + 2 > bytes.len() {
                break;
            }
            let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
            if seg_len < 2 || i + seg_len > bytes.len() {
                break;
            }
            if matches!(
                marker,
                0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
            ) && seg_len >= 7
            {
                let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as usize;
                let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as usize;
                if w > 0 && h > 0 {
                    return Some(("image/jpeg", w, h));
                }
            }
            i += seg_len;
        }
    }
    None
}

pub fn decode_image_rgba(bytes: &[u8], limit: usize) -> R<Option<DecodedImage>> {
    let Some(decoded) = decode_image_rgba_budget(bytes, usize::MAX)? else {
        return Ok(None);
    };
    let (w, h, rgba) = downscale_rgba(decoded.w, decoded.h, decoded.rgba, limit);
    Ok(Some(DecodedImage { w, h, rgba }))
}

pub(crate) fn decode_image_rgba_budget(bytes: &[u8], budget: usize) -> R<Option<DecodedImage>> {
    let decoded = if bytes.starts_with(&[0xFF, 0xD8]) {
        decode_jpeg_rgba_budget(bytes, budget)?
    } else if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        decode_png_rgba_budget(bytes, budget)?
    } else {
        return Ok(None);
    };
    Ok(Some(decoded))
}

pub(crate) fn check_working_bytes(w: usize, h: usize, need: usize, budget: usize) -> R<()> {
    if need > budget {
        return fail(&format!(
            "texture {w}x{h} px needs {need} bytes, exceeds working-memory budget of {budget} bytes"
        ));
    }
    Ok(())
}

pub(crate) fn scaled_dimensions(w: usize, h: usize, limit: usize) -> (usize, usize) {
    if limit == 0 || (w <= limit && h <= limit) {
        return (w, h);
    }
    if w >= h {
        (
            limit,
            ((h as f64 * limit as f64) / w as f64).round().max(1.0) as usize,
        )
    } else {
        (
            ((w as f64 * limit as f64) / h as f64).round().max(1.0) as usize,
            limit,
        )
    }
}

pub fn downscale_rgba(w: usize, h: usize, rgba: Vec<u8>, limit: usize) -> (usize, usize, Vec<u8>) {
    let (nw, nh) = scaled_dimensions(w, h, limit);
    if (nw, nh) == (w, h) {
        return (w, h, rgba);
    }
    let mut out = vec![0u8; nw * nh * 4];
    for y in 0..nh {
        let sy = (y as f64 + 0.5) * (h as f64 / nh as f64) - 0.5;
        let y0 = (sy.floor().max(0.0) as usize).min(h - 1);
        let y1 = (y0 + 1).min(h - 1);
        let fy = (sy - sy.floor()).clamp(0.0, 1.0);
        for x in 0..nw {
            let sx = (x as f64 + 0.5) * (w as f64 / nw as f64) - 0.5;
            let x0 = (sx.floor().max(0.0) as usize).min(w - 1);
            let x1 = (x0 + 1).min(w - 1);
            let fx = (sx - sx.floor()).clamp(0.0, 1.0);
            let i00 = (y0 * w + x0) * 4;
            let i10 = (y0 * w + x1) * 4;
            let i01 = (y1 * w + x0) * 4;
            let i11 = (y1 * w + x1) * 4;
            let dst = (y * nw + x) * 4;
            for c in 0..4 {
                let top = rgba[i00 + c] as f64 * (1.0 - fx) + rgba[i10 + c] as f64 * fx;
                let bot = rgba[i01 + c] as f64 * (1.0 - fx) + rgba[i11 + c] as f64 * fx;
                out[dst + c] = (top * (1.0 - fy) + bot * fy).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    (nw, nh, out)
}

// ---------------- PNG + DEFLATE ----------------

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

pub(crate) fn inflate_zlib(zlib: &[u8], expected_max: usize) -> R<Vec<u8>> {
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
        3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115,
        131, 163, 195, 227, 258,
    ];
    const LEN_EXTRA: [u8; 29] = [
        0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
    ];
    const DIST_BASE: [u16; 30] = [
        1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
        2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
    ];
    const DIST_EXTRA: [u8; 30] = [
        0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12,
        13, 13,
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
                        let dist = DIST_BASE[di] as usize + r.read_bits(DIST_EXTRA[di])? as usize;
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

pub fn decode_png_rgba(bytes: &[u8]) -> R<DecodedImage> {
    decode_png_rgba_budget(bytes, usize::MAX)
}

fn decode_png_rgba_budget(bytes: &[u8], budget: usize) -> R<DecodedImage> {
    if bytes.len() < 33 || !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return fail("invalid PNG signature");
    }
    let (_, iw, ih) = probe_image_header(bytes).ok_or("invalid PNG dimensions")?;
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
        let len = u32::from_be_bytes(bytes[pos..pos + 4].try_into()?) as usize;
        let kind = &bytes[pos + 4..pos + 8];
        let end = pos + 8 + len;
        if end + 4 > bytes.len() {
            return fail("truncated PNG chunk");
        }
        let payload = &bytes[pos + 8..end];
        let expected_crc = u32::from_be_bytes(bytes[end..end + 4].try_into()?);
        let _ = crc32; // optional validation skipped for fuzz tolerance unless needed
        let _ = expected_crc;
        match kind {
            b"IHDR" => {
                if len != 13 || seen_ihdr {
                    return fail("invalid PNG IHDR");
                }
                w = u32::from_be_bytes(payload[0..4].try_into()?) as usize;
                h = u32::from_be_bytes(payload[4..8].try_into()?) as usize;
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
                    check_working_bytes(iw, ih, idat.capacity().saturating_add(new_cap), budget)?;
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
    if !matches!(bit_depth, 1 | 2 | 4 | 8 | 16) {
        return fail("unsupported PNG bit depth");
    }
    let bits_per_px = channels * bit_depth as usize;
    let bpp = bits_per_px.div_ceil(8);
    let row_bytes = (w * bits_per_px).div_ceil(8);
    let max_raw = h * (row_bytes + 1) + 1024;
    // The inflater can grow its buffer, then scanline reconstruction also holds RGBA output.
    let working = idat
        .capacity()
        .saturating_add(max_raw * 2 + h * row_bytes + w * h * 4);
    check_working_bytes(w, h, working, budget)?;
    let raw = inflate_zlib(&idat, max_raw)?;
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
                    // 16-bit
                    let s = px * channels * 2;
                    match color_type {
                        0 => {
                            let g = row[s];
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
                            out[dst..dst + 4].copy_from_slice(&[row[s], row[s + 2], row[s + 4], a]);
                        }
                        4 => {
                            out[dst..dst + 4].copy_from_slice(&[
                                row[s],
                                row[s],
                                row[s],
                                row[s + 2],
                            ]);
                        }
                        6 => {
                            out[dst..dst + 4].copy_from_slice(&[
                                row[s],
                                row[s + 2],
                                row[s + 4],
                                row[s + 6],
                            ]);
                        }
                        _ => return fail("unsupported 16-bit PNG color type"),
                    }
                }
            }
        }
        Ok(())
    };

    if interlace == 0 {
        decode_pass(&raw, w, h, 0, 0, 1, 1, &mut rgba)?;
    } else {
        const ADAM7: [(usize, usize, usize, usize); 7] = [
            (0, 0, 8, 8),
            (4, 0, 8, 8),
            (0, 4, 4, 8),
            (2, 0, 4, 4),
            (0, 2, 2, 4),
            (1, 0, 2, 2),
            (0, 1, 1, 2),
        ];
        let mut off = 0usize;
        for &(x0, y0, dx, dy) in &ADAM7 {
            let pw = if w > x0 { (w - x0).div_ceil(dx) } else { 0 };
            let ph = if h > y0 { (h - y0).div_ceil(dy) } else { 0 };
            if pw == 0 || ph == 0 {
                continue;
            }
            let bytes_needed = ph * ((pw * bits_per_px).div_ceil(8) + 1);
            let end = off + bytes_needed;
            if end > raw.len() {
                return fail("truncated Adam7 PNG");
            }
            decode_pass(&raw[off..end], pw, ph, x0, y0, dx, dy, &mut rgba)?;
            off = end;
        }
    }
    Ok(DecodedImage { w, h, rgba })
}

// ---------------- JPEG DECODER ----------------

const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

#[derive(Clone, Default)]
struct JpegHuff {
    valid: bool,
    mincode: [i32; 17],
    maxcode: [i32; 17],
    valptr: [i32; 17],
    huffval: Vec<u8>,
}

impl JpegHuff {
    fn build(bits: &[u8; 16], huffval: Vec<u8>) -> Self {
        let mut mincode = [0i32; 17];
        let mut maxcode = [-1i32; 17];
        let mut valptr = [0i32; 17];
        let mut code = 0i32;
        let mut p = 0i32;
        for l in 1..=16 {
            let cnt = bits[l - 1] as i32;
            if cnt == 0 {
                maxcode[l] = -1;
            } else {
                valptr[l] = p;
                mincode[l] = code;
                p += cnt;
                code += cnt - 1;
                maxcode[l] = code;
                code += 1;
            }
            code <<= 1;
        }
        Self {
            valid: true,
            mincode,
            maxcode,
            valptr,
            huffval,
        }
    }
}

struct JpegBitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u32,
    cnt: u8,
    eob_marker: Option<u8>,
}

impl<'a> JpegBitReader<'a> {
    fn new(data: &'a [u8], pos: usize) -> Self {
        Self {
            data,
            pos,
            buf: 0,
            cnt: 0,
            eob_marker: None,
        }
    }
    #[inline]
    fn fill(&mut self) -> R<()> {
        while self.cnt <= 24 {
            let b = if self.eob_marker.is_some() || self.pos >= self.data.len() {
                0
            } else {
                let b = self.data[self.pos];
                self.pos += 1;
                if b == 0xFF {
                    while self.pos < self.data.len() && self.data[self.pos] == 0xFF {
                        self.pos += 1;
                    }
                    if self.pos < self.data.len() {
                        let next = self.data[self.pos];
                        if next == 0x00 {
                            self.pos += 1;
                            0xFF
                        } else {
                            self.eob_marker = Some(next);
                            self.pos += 1;
                            0
                        }
                    } else {
                        0
                    }
                } else {
                    b
                }
            };
            self.buf = (self.buf << 8) | u32::from(b);
            self.cnt += 8;
        }
        Ok(())
    }
    #[inline]
    fn get_bits(&mut self, n: u8) -> R<u32> {
        if n == 0 {
            return Ok(0);
        }
        if self.cnt < n {
            self.fill()?;
        }
        let shift = self.cnt - n;
        let val = (self.buf >> shift) & ((1u32 << n) - 1);
        self.cnt -= n;
        self.buf &= (1u32 << self.cnt).wrapping_sub(1);
        Ok(val)
    }
    #[inline]
    fn decode_huff(&mut self, h: &JpegHuff) -> R<u8> {
        if !h.valid {
            return fail("missing JPEG Huffman table");
        }
        let mut code = self.get_bits(1)? as i32;
        for l in 1..=16 {
            if h.maxcode[l] >= 0 && code <= h.maxcode[l] {
                let idx = (h.valptr[l] + (code - h.mincode[l])) as usize;
                return h
                    .huffval
                    .get(idx)
                    .copied()
                    .ok_or_else(|| "bad JPEG huff index".into());
            }
            code = (code << 1) | (self.get_bits(1)? as i32);
        }
        fail("invalid JPEG Huffman symbol")
    }
    #[inline]
    fn receive_extend(&mut self, nbits: u8) -> R<i32> {
        if nbits == 0 {
            return Ok(0);
        }
        let v = self.get_bits(nbits)? as i32;
        let vt = 1i32 << (nbits - 1);
        Ok(if v < vt { v + (-1 << nbits) + 1 } else { v })
    }
    fn reset_restart(&mut self) {
        self.buf = 0;
        self.cnt = 0;
        self.eob_marker = None;
    }
    fn consume_rst_if_needed(&mut self) -> R<()> {
        self.reset_restart();
        if self.pos + 1 < self.data.len()
            && self.data[self.pos] == 0xFF
            && (0xD0..=0xD7).contains(&self.data[self.pos + 1])
        {
            self.pos += 2;
        }
        Ok(())
    }
}

#[derive(Clone, Default)]
struct JpegComp {
    id: u8,
    h: usize,
    v: usize,
    tq: usize,
    dc_pred: i32,
    blocks_w: usize,
    blocks_h: usize,
    coeffs: Vec<[i32; 64]>,
}

#[inline]
fn idct_8x8(block: &[i32; 64], qt: &[u16; 64], out: &mut [u8; 64]) {
    let mut ws = [0f32; 64];
    const C1: f32 = 0.98078528;
    const C2: f32 = 0.923_879_5;
    const C3: f32 = 0.831_469_6;
    const C4: f32 = std::f32::consts::FRAC_1_SQRT_2;
    const C5: f32 = 0.55557023;
    const C6: f32 = 0.38268343;
    const C7: f32 = 0.19509032;

    // 1D IDCT on rows then columns using standard orthonormal DCT-II matrix
    for row in 0..8 {
        let off = row * 8;
        let s0 = block[off] as f32 * qt[off] as f32;
        let s1 = block[off + 1] as f32 * qt[off + 1] as f32;
        let s2 = block[off + 2] as f32 * qt[off + 2] as f32;
        let s3 = block[off + 3] as f32 * qt[off + 3] as f32;
        let s4 = block[off + 4] as f32 * qt[off + 4] as f32;
        let s5 = block[off + 5] as f32 * qt[off + 5] as f32;
        let s6 = block[off + 6] as f32 * qt[off + 6] as f32;
        let s7 = block[off + 7] as f32 * qt[off + 7] as f32;

        let t0 = s0 * C4;
        let t4 = s4 * C4;
        let x0 = t0 + t4;
        let x1 = t0 - t4;
        let x2 = s2 * C6 - s6 * C2;
        let x3 = s2 * C2 + s6 * C6;
        let e0 = x0 + x3;
        let e1 = x1 + x2;
        let e2 = x1 - x2;
        let e3 = x0 - x3;

        let o0 = s1 * C1 + s3 * C3 + s5 * C5 + s7 * C7;
        let o1 = s1 * C3 - s3 * C7 - s5 * C1 - s7 * C5;
        let o2 = s1 * C5 - s3 * C1 + s5 * C7 + s7 * C3;
        let o3 = s1 * C7 - s3 * C5 + s5 * C3 - s7 * C1;

        ws[off] = e0 + o0;
        ws[off + 1] = e1 + o1;
        ws[off + 2] = e2 + o2;
        ws[off + 3] = e3 + o3;
        ws[off + 4] = e3 - o3;
        ws[off + 5] = e2 - o2;
        ws[off + 6] = e1 - o1;
        ws[off + 7] = e0 - o0;
    }

    for col in 0..8 {
        let s0 = ws[col];
        let s1 = ws[col + 8];
        let s2 = ws[col + 16];
        let s3 = ws[col + 24];
        let s4 = ws[col + 32];
        let s5 = ws[col + 40];
        let s6 = ws[col + 48];
        let s7 = ws[col + 56];

        let t0 = s0 * C4;
        let t4 = s4 * C4;
        let x0 = t0 + t4;
        let x1 = t0 - t4;
        let x2 = s2 * C6 - s6 * C2;
        let x3 = s2 * C2 + s6 * C6;
        let e0 = x0 + x3;
        let e1 = x1 + x2;
        let e2 = x1 - x2;
        let e3 = x0 - x3;

        let o0 = s1 * C1 + s3 * C3 + s5 * C5 + s7 * C7;
        let o1 = s1 * C3 - s3 * C7 - s5 * C1 - s7 * C5;
        let o2 = s1 * C5 - s3 * C1 + s5 * C7 + s7 * C3;
        let o3 = s1 * C7 - s3 * C5 + s5 * C3 - s7 * C1;

        let scale = 0.25f32;
        let clamp_u8 = |v: f32| (v * scale + 128.5).clamp(0.0, 255.0) as u8;
        out[col] = clamp_u8(e0 + o0);
        out[col + 8] = clamp_u8(e1 + o1);
        out[col + 16] = clamp_u8(e2 + o2);
        out[col + 24] = clamp_u8(e3 + o3);
        out[col + 32] = clamp_u8(e3 - o3);
        out[col + 40] = clamp_u8(e2 - o2);
        out[col + 48] = clamp_u8(e1 - o1);
        out[col + 56] = clamp_u8(e0 - o0);
    }
}

pub fn decode_jpeg_rgba(bytes: &[u8]) -> R<DecodedImage> {
    decode_jpeg_rgba_budget(bytes, usize::MAX)
}

fn decode_jpeg_rgba_budget(bytes: &[u8], budget: usize) -> R<DecodedImage> {
    if bytes.len() < 4 || bytes[0] != 0xFF || bytes[1] != 0xD8 {
        return fail("invalid JPEG SOI");
    }
    let mut qtables = [[16u16; 64]; 4];
    let mut dc_huff = [
        JpegHuff::default(),
        JpegHuff::default(),
        JpegHuff::default(),
        JpegHuff::default(),
    ];
    let mut ac_huff = [
        JpegHuff::default(),
        JpegHuff::default(),
        JpegHuff::default(),
        JpegHuff::default(),
    ];
    let mut restart_interval = 0usize;
    let mut adobe_transform: Option<u8> = None;

    let mut w = 0usize;
    let mut h = 0usize;
    let mut progressive = false;
    let mut comps: Vec<JpegComp> = Vec::new();
    let mut max_h = 1usize;
    let mut max_v = 1usize;

    let mut pos = 2usize;
    while pos < bytes.len() {
        while pos < bytes.len() && bytes[pos] != 0xFF {
            pos += 1;
        }
        while pos < bytes.len() && bytes[pos] == 0xFF {
            pos += 1;
        }
        if pos >= bytes.len() {
            break;
        }
        let marker = bytes[pos];
        pos += 1;
        if marker == 0x00 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        if marker == 0xD9 {
            break;
        }
        if pos + 2 > bytes.len() {
            return fail("truncated JPEG marker");
        }
        let seg_len = u16::from_be_bytes([bytes[pos], bytes[pos + 1]]) as usize;
        if seg_len < 2 || pos + seg_len > bytes.len() {
            return fail("invalid JPEG marker segment length");
        }
        let seg = &bytes[pos + 2..pos + seg_len];
        pos += seg_len;

        match marker {
            0xDB => {
                // DQT
                let mut q = 0usize;
                while q < seg.len() {
                    let info = seg[q];
                    q += 1;
                    let prec = info >> 4;
                    let tid = (info & 0x0F) as usize;
                    if tid >= 4 || prec > 1 {
                        return fail("invalid JPEG DQT");
                    }
                    let needed = if prec == 0 { 64 } else { 128 };
                    if q + needed > seg.len() {
                        return fail("truncated JPEG DQT");
                    }
                    for i in 0..64 {
                        let val = if prec == 0 {
                            u16::from(seg[q + i])
                        } else {
                            u16::from_be_bytes([seg[q + 2 * i], seg[q + 2 * i + 1]])
                        };
                        qtables[tid][ZIGZAG[i]] = val;
                    }
                    q += needed;
                }
            }
            0xC4 => {
                // DHT
                let mut p = 0usize;
                while p < seg.len() {
                    let info = seg[p];
                    p += 1;
                    let class = info >> 4;
                    let tid = (info & 0x0F) as usize;
                    if tid >= 4 || class > 1 || p + 16 > seg.len() {
                        return fail("invalid JPEG DHT");
                    }
                    let bits: [u8; 16] = seg[p..p + 16].try_into()?;
                    p += 16;
                    let total: usize = bits.iter().map(|&b| b as usize).sum();
                    if p + total > seg.len() {
                        return fail("truncated JPEG DHT values");
                    }
                    let huff = JpegHuff::build(&bits, seg[p..p + total].to_vec());
                    p += total;
                    if class == 0 {
                        dc_huff[tid] = huff;
                    } else {
                        ac_huff[tid] = huff;
                    }
                }
            }
            0xDD => {
                // DRI
                if seg.len() >= 2 {
                    restart_interval = u16::from_be_bytes([seg[0], seg[1]]) as usize;
                }
            }
            0xEE => {
                // APP14 Adobe
                if seg.len() >= 12 && &seg[..5] == b"Adobe" {
                    adobe_transform = Some(seg[11]);
                }
            }
            0xC0..=0xC2 => {
                // SOF0 / SOF1 / SOF2
                if seg.len() < 6 {
                    return fail("truncated JPEG SOF");
                }
                progressive = marker == 0xC2;
                let prec = seg[0];
                if prec != 8 {
                    return fail("only 8-bit JPEG supported");
                }
                h = u16::from_be_bytes([seg[1], seg[2]]) as usize;
                w = u16::from_be_bytes([seg[3], seg[4]]) as usize;
                let nc = seg[5] as usize;
                if w == 0 || h == 0 || w.saturating_mul(h) > MAX_PIXELS || !matches!(nc, 1 | 3 | 4)
                {
                    return fail("unsupported JPEG dimensions or components");
                }
                if seg.len() < 6 + nc * 3 {
                    return fail("truncated JPEG SOF components");
                }
                comps.clear();
                max_h = 1;
                max_v = 1;
                for c in 0..nc {
                    let id = seg[6 + c * 3];
                    let hv = seg[6 + c * 3 + 1];
                    let ch = (hv >> 4) as usize;
                    let cv = (hv & 0x0F) as usize;
                    let tq = seg[6 + c * 3 + 2] as usize;
                    if ch == 0 || cv == 0 || ch > 4 || cv > 4 || tq >= 4 {
                        return fail("invalid JPEG sampling factors");
                    }
                    max_h = max_h.max(ch);
                    max_v = max_v.max(cv);
                    comps.push(JpegComp {
                        id,
                        h: ch,
                        v: cv,
                        tq,
                        ..Default::default()
                    });
                }
                let mcu_w = w.div_ceil(max_h * 8);
                let mcu_h = h.div_ceil(max_v * 8);
                // Coefficients (64 i32s) and the reconstructed plane (64 bytes) share the peak.
                let blocks: usize = comps.iter().map(|c| mcu_w * c.h * mcu_h * c.v).sum();
                let working = blocks.saturating_mul(320).saturating_add(w * h * 4);
                check_working_bytes(w, h, working, budget)?;
                for c in &mut comps {
                    c.blocks_w = mcu_w * c.h;
                    c.blocks_h = mcu_h * c.v;
                    c.coeffs = vec![[0i32; 64]; c.blocks_w * c.blocks_h];
                }
            }
            0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF => {
                return fail("unsupported lossless/arithmetic JPEG mode");
            }
            0xDA => {
                // SOS
                if comps.is_empty() || seg.is_empty() {
                    return fail("JPEG SOS before SOF");
                }
                let ns = seg[0] as usize;
                if seg.len() < 4 + ns * 2 {
                    return fail("truncated JPEG SOS");
                }
                let mut scan_comps = Vec::with_capacity(ns);
                for k in 0..ns {
                    let cid = seg[1 + k * 2];
                    let td_ta = seg[1 + k * 2 + 1];
                    let td = (td_ta >> 4) as usize;
                    let ta = (td_ta & 0x0F) as usize;
                    let cidx = comps
                        .iter()
                        .position(|c| c.id == cid)
                        .ok_or("unknown JPEG scan component")?;
                    scan_comps.push((cidx, td.min(3), ta.min(3)));
                }
                let ss = seg[1 + ns * 2] as usize;
                let se = seg[2 + ns * 2] as usize;
                let ah_al = seg[3 + ns * 2];
                let ah = ah_al >> 4;
                let al = ah_al & 0x0F;
                let mut br = JpegBitReader::new(bytes, pos);
                for c in &mut comps {
                    c.dc_pred = 0;
                }

                if !progressive {
                    let mcu_w = w.div_ceil(max_h * 8);
                    let mcu_h = h.div_ceil(max_v * 8);
                    let mut mcu_idx = 0usize;
                    for my in 0..mcu_h {
                        for mx in 0..mcu_w {
                            if restart_interval > 0
                                && mcu_idx > 0
                                && mcu_idx.is_multiple_of(restart_interval)
                            {
                                br.consume_rst_if_needed()?;
                                for c in &mut comps {
                                    c.dc_pred = 0;
                                }
                            }
                            for &(cidx, td, ta) in &scan_comps {
                                let ch = comps[cidx].h;
                                let cv = comps[cidx].v;
                                let bw = comps[cidx].blocks_w;
                                for vy in 0..cv {
                                    for hx in 0..ch {
                                        let bx = mx * ch + hx;
                                        let by = my * cv + vy;
                                        let bi = by * bw + bx;
                                        let s = br.decode_huff(&dc_huff[td])?;
                                        let diff = br.receive_extend(s & 0x0F)?;
                                        comps[cidx].dc_pred += diff;
                                        comps[cidx].coeffs[bi][0] = comps[cidx].dc_pred;
                                        let mut k = 1usize;
                                        while k < 64 {
                                            let rs = br.decode_huff(&ac_huff[ta])?;
                                            let r = (rs >> 4) as usize;
                                            let sz = rs & 0x0F;
                                            if sz == 0 {
                                                if r == 15 {
                                                    k += 16;
                                                } else {
                                                    break;
                                                }
                                            } else {
                                                k += r;
                                                if k >= 64 {
                                                    break;
                                                }
                                                let val = br.receive_extend(sz)?;
                                                comps[cidx].coeffs[bi][ZIGZAG[k]] = val;
                                                k += 1;
                                            }
                                        }
                                    }
                                }
                            }
                            mcu_idx += 1;
                        }
                    }
                } else if ss == 0 && se == 0 {
                    // Progressive DC scan
                    let mcu_w = w.div_ceil(max_h * 8);
                    let mcu_h = h.div_ceil(max_v * 8);
                    let mut mcu_idx = 0usize;
                    for my in 0..mcu_h {
                        for mx in 0..mcu_w {
                            if restart_interval > 0
                                && mcu_idx > 0
                                && mcu_idx.is_multiple_of(restart_interval)
                            {
                                br.consume_rst_if_needed()?;
                                for c in &mut comps {
                                    c.dc_pred = 0;
                                }
                            }
                            for &(cidx, td, _) in &scan_comps {
                                let ch = comps[cidx].h;
                                let cv = comps[cidx].v;
                                let bw = comps[cidx].blocks_w;
                                for vy in 0..cv {
                                    for hx in 0..ch {
                                        let bi = (my * cv + vy) * bw + (mx * ch + hx);
                                        if ah == 0 {
                                            let s = br.decode_huff(&dc_huff[td])?;
                                            let diff = br.receive_extend(s & 0x0F)?;
                                            comps[cidx].dc_pred += diff;
                                            comps[cidx].coeffs[bi][0] = comps[cidx].dc_pred << al;
                                        } else if br.get_bits(1)? != 0 {
                                            comps[cidx].coeffs[bi][0] |= 1i32 << al;
                                        }
                                    }
                                }
                            }
                            mcu_idx += 1;
                        }
                    }
                } else {
                    // Progressive AC scan (single component)
                    let (cidx, _, ta) = scan_comps[0];
                    let blocks_x = if ns == 1 {
                        w.div_ceil((max_h / comps[cidx].h).max(1) * 8)
                    } else {
                        comps[cidx].blocks_w
                    };
                    let blocks_y = if ns == 1 {
                        h.div_ceil((max_v / comps[cidx].v).max(1) * 8)
                    } else {
                        comps[cidx].blocks_h
                    };
                    let bw = comps[cidx].blocks_w;
                    let mut eobrun = 0usize;
                    let mut b_cnt = 0usize;
                    let p1 = 1i32 << al;
                    let m1 = (-1i32) << al;
                    for by in 0..blocks_y {
                        for bx in 0..blocks_x {
                            if restart_interval > 0
                                && b_cnt > 0
                                && b_cnt.is_multiple_of(restart_interval)
                            {
                                br.consume_rst_if_needed()?;
                                eobrun = 0;
                            }
                            let bi = by * bw + bx;
                            let blk = &mut comps[cidx].coeffs[bi];
                            if ah == 0 {
                                if eobrun > 0 {
                                    eobrun -= 1;
                                } else {
                                    let mut k = ss;
                                    while k <= se && k < 64 {
                                        let rs = br.decode_huff(&ac_huff[ta])?;
                                        let r = (rs >> 4) as usize;
                                        let sz = rs & 0x0F;
                                        if sz == 0 {
                                            if r == 15 {
                                                k += 16;
                                            } else {
                                                eobrun = (1usize << r)
                                                    + br.get_bits(r as u8)? as usize
                                                    - 1;
                                                break;
                                            }
                                        } else {
                                            k += r;
                                            if k > se || k >= 64 {
                                                break;
                                            }
                                            blk[ZIGZAG[k]] = br.receive_extend(sz)? << al;
                                            k += 1;
                                        }
                                    }
                                }
                            } else {
                                // AC successive approximation
                                let mut k = ss;
                                if eobrun == 0 {
                                    while k <= se && k < 64 {
                                        let rs = br.decode_huff(&ac_huff[ta])?;
                                        let mut r = (rs >> 4) as usize;
                                        let sz = rs & 0x0F;
                                        let mut new_val = 0i32;
                                        if sz == 0 {
                                            if r != 15 {
                                                eobrun =
                                                    (1usize << r) + br.get_bits(r as u8)? as usize;
                                                break;
                                            }
                                        } else {
                                            new_val = if br.get_bits(1)? != 0 { p1 } else { m1 };
                                        }
                                        loop {
                                            let zi = ZIGZAG[k];
                                            if blk[zi] != 0 {
                                                if br.get_bits(1)? != 0 && (blk[zi] & p1) == 0 {
                                                    blk[zi] += if blk[zi] >= 0 { p1 } else { m1 };
                                                }
                                            } else if r == 0 {
                                                if sz != 0 {
                                                    blk[zi] = new_val;
                                                }
                                                k += 1;
                                                break;
                                            } else {
                                                r -= 1;
                                            }
                                            k += 1;
                                            if k > se || k >= 64 {
                                                break;
                                            }
                                        }
                                    }
                                }
                                if eobrun > 0 {
                                    while k <= se && k < 64 {
                                        let zi = ZIGZAG[k];
                                        if blk[zi] != 0
                                            && br.get_bits(1)? != 0
                                            && (blk[zi] & p1) == 0
                                        {
                                            blk[zi] += if blk[zi] >= 0 { p1 } else { m1 };
                                        }
                                        k += 1;
                                    }
                                    eobrun -= 1;
                                }
                            }
                            b_cnt += 1;
                        }
                    }
                }
                pos = if let Some(m) = br.eob_marker {
                    // br already consumed 0xFF and marker byte
                    if m == 0xD9 {
                        break;
                    }
                    // Step back 2 bytes so outer loop processes marker if it wasn't EOI
                    br.pos.saturating_sub(2)
                } else {
                    br.pos
                };
            }
            _ => {}
        }
    }

    if w == 0 || h == 0 || comps.is_empty() {
        return fail("incomplete JPEG frame");
    }

    // Reconstruct spatial component planes
    let mut planes = Vec::with_capacity(comps.len());
    for c in &comps {
        let pw = c.blocks_w * 8;
        let ph = c.blocks_h * 8;
        let mut plane = vec![0u8; pw * ph];
        let qt = &qtables[c.tq];
        let mut block_out = [0u8; 64];
        for by in 0..c.blocks_h {
            for bx in 0..c.blocks_w {
                idct_8x8(&c.coeffs[by * c.blocks_w + bx], qt, &mut block_out);
                for py in 0..8 {
                    let row_off = (by * 8 + py) * pw + bx * 8;
                    plane[row_off..row_off + 8].copy_from_slice(&block_out[py * 8..py * 8 + 8]);
                }
            }
        }
        planes.push((plane, pw, c.h, c.v));
    }

    let sample_comp = |idx: usize, x: usize, y: usize| -> i32 {
        let (ref plane, pw, ch, cv) = planes[idx];
        let sx = (x * ch) / max_h;
        let sy = (y * cv) / max_v;
        i32::from(plane[sy * pw + sx])
    };

    let mut rgba = vec![255u8; w * h * 4];
    let nc = comps.len();
    let is_rgb = nc == 3
        && (adobe_transform == Some(0)
            || (comps[0].id == b'R' && comps[1].id == b'G' && comps[2].id == b'B'));
    for y in 0..h {
        for x in 0..w {
            let dst = (y * w + x) * 4;
            match nc {
                1 => {
                    let g = sample_comp(0, x, y) as u8;
                    rgba[dst] = g;
                    rgba[dst + 1] = g;
                    rgba[dst + 2] = g;
                }
                3 => {
                    let c0 = sample_comp(0, x, y);
                    let c1 = sample_comp(1, x, y);
                    let c2 = sample_comp(2, x, y);
                    if is_rgb {
                        rgba[dst] = c0 as u8;
                        rgba[dst + 1] = c1 as u8;
                        rgba[dst + 2] = c2 as u8;
                    } else {
                        let yv = c0 as f32;
                        let cb = (c1 - 128) as f32;
                        let cr = (c2 - 128) as f32;
                        rgba[dst] = (yv + 1.402 * cr).round().clamp(0.0, 255.0) as u8;
                        rgba[dst + 1] = (yv - 0.344136 * cb - 0.714136 * cr)
                            .round()
                            .clamp(0.0, 255.0) as u8;
                        rgba[dst + 2] = (yv + 1.772 * cb).round().clamp(0.0, 255.0) as u8;
                    }
                }
                4 => {
                    let c0 = sample_comp(0, x, y);
                    let c1 = sample_comp(1, x, y);
                    let c2 = sample_comp(2, x, y);
                    let c3 = sample_comp(3, x, y);
                    if adobe_transform.unwrap_or(2) == 2 {
                        let yv = c0 as f32;
                        let cb = (c1 - 128) as f32;
                        let cr = (c2 - 128) as f32;
                        let r = (yv + 1.402 * cr).clamp(0.0, 255.0);
                        let g = (yv - 0.344136 * cb - 0.714136 * cr).clamp(0.0, 255.0);
                        let b = (yv + 1.772 * cb).clamp(0.0, 255.0);
                        let k = c3 as f32 / 255.0;
                        rgba[dst] = ((255.0 - r) * k).round().clamp(0.0, 255.0) as u8;
                        rgba[dst + 1] = ((255.0 - g) * k).round().clamp(0.0, 255.0) as u8;
                        rgba[dst + 2] = ((255.0 - b) * k).round().clamp(0.0, 255.0) as u8;
                    } else {
                        let k = c3 as f32 / 255.0;
                        rgba[dst] = (c0 as f32 * k).round().clamp(0.0, 255.0) as u8;
                        rgba[dst + 1] = (c1 as f32 * k).round().clamp(0.0, 255.0) as u8;
                        rgba[dst + 2] = (c2 as f32 * k).round().clamp(0.0, 255.0) as u8;
                    }
                }
                _ => unreachable!(),
            }
        }
    }
    Ok(DecodedImage { w, h, rgba })
}

/// Minimal valid baseline 4:4:4 JPEG encoder for solid/block colors (used by unit & integration tests).
#[cfg(test)]
pub fn encode_test_jpeg_blocks(
    blocks_w: usize,
    blocks_h: usize,
    block_rgb: impl Fn(usize, usize) -> [u8; 3],
) -> Vec<u8> {
    let w = blocks_w * 8;
    let h = blocks_h * 8;
    let mut out = Vec::new();
    // SOI
    out.extend_from_slice(&[0xFF, 0xD8]);
    // APP0 JFIF
    out.extend_from_slice(&[
        0xFF, 0xE0, 0x00, 0x10, b'J', b'F', b'I', b'F', 0x00, 1, 1, 0, 0, 1, 0, 1, 0, 0,
    ]);
    // DQT: table 0 & 1 all 1s for crisp solid blocks
    for tid in [0u8, 1] {
        out.extend_from_slice(&[0xFF, 0xDB, 0x00, 67, tid]);
        out.extend_from_slice(&[1u8; 64]);
    }
    // SOF0
    out.extend_from_slice(&[0xFF, 0xC0, 0x00, 17, 8]);
    out.extend_from_slice(&(h as u16).to_be_bytes());
    out.extend_from_slice(&(w as u16).to_be_bytes());
    out.extend_from_slice(&[3, 1, 0x11, 0, 2, 0x11, 1, 3, 0x11, 1]);

    // Standard JPEG DC luminance table (class 0, id 0) and chrominance (class 0, id 1), AC EOB-only
    // Table 0 DC: bits=[0,1,5,1,1,1,1,1,1,0..], vals=[0..11]
    // Simpler universal DC table: codes of length 4 for categories 0..11 (12 codes of length 4)
    let dc_bits: [u8; 16] = [0, 0, 0, 12, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let dc_vals: [u8; 12] = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11];
    // AC table: length-1 code '0' -> EOB (0x00)
    let ac_bits: [u8; 16] = [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let ac_vals: [u8; 1] = [0x00];

    for tid in [0u8, 1] {
        out.extend_from_slice(&[0xFF, 0xC4]);
        out.extend_from_slice(&((2 + 1 + 16 + dc_vals.len()) as u16).to_be_bytes());
        out.push(tid);
        out.extend_from_slice(&dc_bits);
        out.extend_from_slice(&dc_vals);

        out.extend_from_slice(&[0xFF, 0xC4]);
        out.extend_from_slice(&((2 + 1 + 16 + ac_vals.len()) as u16).to_be_bytes());
        out.push(0x10 | tid);
        out.extend_from_slice(&ac_bits);
        out.extend_from_slice(&ac_vals);
    }
    // SOS
    out.extend_from_slice(&[0xFF, 0xDA, 0x00, 12, 3, 1, 0x00, 2, 0x11, 3, 0x11, 0, 63, 0]);

    let mut bit_buf = 0u32;
    let mut bit_cnt = 0u8;
    let mut put_bits = |out: &mut Vec<u8>, val: u32, n: u8| {
        bit_buf = (bit_buf << n) | (val & ((1u32 << n) - 1));
        bit_cnt += n;
        while bit_cnt >= 8 {
            bit_cnt -= 8;
            let byte = ((bit_buf >> bit_cnt) & 0xFF) as u8;
            out.push(byte);
            if byte == 0xFF {
                out.push(0x00);
            }
        }
    };

    let mut prev_dc = [0i32; 3];
    for by in 0..blocks_h {
        for bx in 0..blocks_w {
            let [r, g, b] = block_rgb(bx, by);
            let rf = f32::from(r);
            let gf = f32::from(g);
            let bf = f32::from(b);
            let yv = (0.299 * rf + 0.587 * gf + 0.114 * bf).round() as i32;
            let cb = (-0.168736 * rf - 0.331264 * gf + 0.5 * bf + 128.0).round() as i32;
            let cr = (0.5 * rf - 0.418688 * gf - 0.081312 * bf + 128.0).round() as i32;
            let ycc = [yv, cb, cr];
            for c in 0..3 {
                // DC coeff for flat block is (val - 128) * 8
                let dc = (ycc[c] - 128) * 8;
                let diff = dc - prev_dc[c];
                prev_dc[c] = dc;
                let abs_d = diff.unsigned_abs();
                let cat = if abs_d == 0 {
                    0u8
                } else {
                    (32 - abs_d.leading_zeros()) as u8
                };
                // code for category `cat` is just `cat` in 4 bits
                put_bits(&mut out, u32::from(cat), 4);
                if cat > 0 {
                    let bits = if diff < 0 {
                        (diff - 1) as u32 & ((1u32 << cat) - 1)
                    } else {
                        diff as u32
                    };
                    put_bits(&mut out, bits, cat);
                }
                // AC EOB = 0 (1 bit)
                put_bits(&mut out, 0, 1);
            }
        }
    }
    if bit_cnt > 0 {
        let pad = 8 - bit_cnt;
        let mask = (1u32 << pad) - 1;
        bit_buf = (bit_buf << pad) | mask;
        out.push((bit_buf & 0xFF) as u8);
    }
    out.extend_from_slice(&[0xFF, 0xD9]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::image::Image;

    #[test]
    fn jpeg_encode_decode_and_header_probe_roundtrips() {
        let jpg = encode_test_jpeg_blocks(2, 2, |bx, by| match (bx, by) {
            (0, 0) => [220, 30, 30],
            (1, 0) => [30, 210, 40],
            (0, 1) => [30, 60, 225],
            _ => [230, 210, 20],
        });
        assert_eq!(probe_image_header(&jpg), Some(("image/jpeg", 16, 16)));
        let dec = decode_image_rgba(&jpg, 512).unwrap().unwrap();
        assert_eq!((dec.w, dec.h), (16, 16));
        let px = |x: usize, y: usize| -> [u8; 4] {
            let i = (y * dec.w + x) * 4;
            [
                dec.rgba[i],
                dec.rgba[i + 1],
                dec.rgba[i + 2],
                dec.rgba[i + 3],
            ]
        };
        let tl = px(4, 4);
        assert!(tl[0] > 200 && tl[1] < 60 && tl[2] < 60, "tl={tl:?}");
        let tr = px(12, 4);
        assert!(tr[1] > 190 && tr[0] < 60, "tr={tr:?}");
        let bl = px(4, 12);
        assert!(bl[2] > 200 && bl[0] < 60, "bl={bl:?}");
    }

    #[test]
    fn png_decode_and_header_probe_roundtrips() {
        let mut img = Image::new(4, 3);
        img.put(0, 0, [10, 20, 30]);
        img.put(3, 2, [200, 100, 50]);
        let path = std::env::temp_dir().join(format!("ff-img-dec-{}.png", std::process::id()));
        img.save(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(probe_image_header(&bytes), Some(("image/png", 4, 3)));
        let dec = decode_image_rgba(&bytes, 512).unwrap().unwrap();
        assert_eq!((dec.w, dec.h), (4, 3));
        assert_eq!(&dec.rgba[0..4], &[10, 20, 30, 255]);
        let last = (2 * 4 + 3) * 4;
        assert_eq!(&dec.rgba[last..last + 4], &[200, 100, 50, 255]);
    }
}
