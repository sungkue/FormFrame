use crate::{Output, R};
use std::{io::Write, path::Path, sync::OnceLock};
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub rgb: Vec<u8>,
}
impl Image {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            rgb: [42, 48, 57].repeat(w * h),
        }
    }
    pub fn put(&mut self, x: i32, y: i32, c: [u8; 3]) {
        if x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h {
            let n = 3 * (self.w * y as usize + x as usize);
            self.rgb[n..n + 3].copy_from_slice(&c)
        }
    }
    pub fn line(&mut self, a: (f64, f64), b: (f64, f64), c: [u8; 3]) {
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let (mut lo, mut hi) = (0f64, 1f64);
        for (p, q) in [
            (-dx, a.0),
            (dx, self.w as f64 - 1. - a.0),
            (-dy, a.1),
            (dy, self.h as f64 - 1. - a.1),
        ] {
            if p == 0. {
                if q < 0. {
                    return;
                }
            } else if p < 0. {
                lo = lo.max(q / p)
            } else {
                hi = hi.min(q / p)
            }
        }
        if lo > hi {
            return;
        }
        let steps = ((hi - lo) * dx.abs().max(dy.abs())).ceil() as usize;
        for n in 0..=steps {
            let u = lo + (hi - lo) * n as f64 / steps.max(1) as f64;
            self.put(
                (a.0 + u * dx).round() as i32,
                (a.1 + u * dy).round() as i32,
                c,
            )
        }
    }
    pub fn paste(&mut self, x: usize, y: usize, b: &Image) {
        for r in 0..b.h {
            let i = ((y + r) * self.w + x) * 3;
            self.rgb[i..i + b.w * 3].copy_from_slice(&b.rgb[r * b.w * 3..(r + 1) * b.w * 3])
        }
    }
    pub fn staged(&self, p: &Path, alpha: Option<&Self>) -> R<Output> {
        let Some(alpha) = alpha else {
            let mut out = Png::new(p, self.w, self.h)?;
            out.rows(self)?;
            return out.staged();
        };
        let mut png = Png::with_color(p, self.w, self.h, 6)?;
        for (row, mask) in self
            .rgb
            .chunks_exact(self.w * 3)
            .zip(alpha.rgb.chunks_exact(self.w * 3))
        {
            png.pending.push(0);
            for (c, a) in row
                .as_chunks::<3>()
                .0
                .iter()
                .zip(mask.as_chunks::<3>().0.iter())
            {
                for &v in c {
                    png.pending.push(if a[0] == 0 {
                        0
                    } else {
                        ((v as u32 * 255) / a[0] as u32).min(255) as u8
                    })
                }
                png.pending.push(a[0])
            }
            png.end_row()?;
        }
        png.staged()
    }
    pub fn save(&self, p: &Path) -> R<()> {
        self.staged(p, None)?.finish()
    }
}
pub struct Png {
    pending: Vec<u8>,
    encoded: Vec<u8>,
    out: Output,
    a: u32,
    b: u32,
    w: usize,
    remaining: usize,
}
fn chunk(f: &mut impl Write, kind: &[u8; 4], data: &[u8]) -> R<()> {
    f.write_all(&(data.len() as u32).to_be_bytes())?;
    f.write_all(kind)?;
    f.write_all(data)?;
    f.write_all(&crc(kind.iter().chain(data)).to_be_bytes())?;
    Ok(())
}
fn crc<'a>(bytes: impl Iterator<Item = &'a u8>) -> u32 {
    static TABLE: OnceLock<[u32; 256]> = OnceLock::new();
    let table = TABLE.get_or_init(|| {
        std::array::from_fn(|i| {
            let mut x = i as u32;
            for _ in 0..8 {
                x = (x >> 1) ^ if x & 1 != 0 { 0xedb88320 } else { 0 }
            }
            x
        })
    });
    let mut crc = !0u32;
    for &b in bytes {
        crc = table[((crc as u8) ^ b) as usize] ^ (crc >> 8)
    }
    !crc
}
impl Png {
    pub fn new(p: &Path, w: usize, h: usize) -> R<Self> {
        Self::with_color(p, w, h, 2)
    }
    fn with_color(p: &Path, w: usize, h: usize, kind: u8) -> R<Self> {
        let out = Output::new(p)?;
        let mut encoded = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut hdr = vec![];
        hdr.extend((w as u32).to_be_bytes());
        hdr.extend((h as u32).to_be_bytes());
        hdr.extend([8, kind, 0, 0, 0]);
        chunk(&mut encoded, b"IHDR", &hdr)?;

        Ok(Self {
            out,
            a: 1,
            b: 0,
            w,
            remaining: h,
            pending: Vec::new(),
            encoded,
        })
    }
    pub fn rows(&mut self, img: &Image) -> R<()> {
        if img.w != self.w || img.h > self.remaining {
            return crate::fail("PNG dimensions mismatch");
        }
        for row in img.rgb.chunks_exact(self.w * 3) {
            self.pending.push(0);
            self.pending.extend_from_slice(row);
            self.end_row()?;
        }
        Ok(())
    }
    fn end_row(&mut self) -> R<()> {
        self.remaining -= 1;
        if self.remaining != 0 && self.pending.len() < 1 << 20 {
            return Ok(());
        }
        for group in self.pending.chunks(5552) {
            for &x in group {
                self.a += x as u32;
                self.b += self.a;
            }
            self.a %= 65521;
            self.b %= 65521;
        }
        // Keep the signature and IHDR with the first IDAT, and IEND with the last.
        let idat = self.encoded.len();
        self.encoded.extend([0, 0, 0, 0, b'I', b'D', b'A', b'T']);
        if idat != 0 {
            self.encoded.extend([0x78, 1]);
        }
        let mut blocks = self.pending.chunks(u16::MAX as usize).peekable();
        while let Some(block) = blocks.next() {
            self.encoded
                .push(u8::from(self.remaining == 0 && blocks.peek().is_none()));
            let n = block.len() as u16;
            self.encoded.extend(n.to_le_bytes());
            self.encoded.extend((!n).to_le_bytes());
            self.encoded.extend_from_slice(block);
        }
        if self.remaining == 0 {
            self.encoded.extend(((self.b << 16) | self.a).to_be_bytes());
        }
        let data = &mut self.encoded[idat..];
        let len = (data.len() - 8) as u32;
        data[..4].copy_from_slice(&len.to_be_bytes());
        let checksum = crc(data[4..].iter());
        self.encoded.extend(checksum.to_be_bytes());
        if self.remaining != 0 {
            self.out.file.write_all(&self.encoded)?;
            self.encoded.clear();
        }
        self.pending.clear();
        Ok(())
    }
    pub fn finish(self) -> R<()> {
        self.staged()?.finish()
    }
    pub(crate) fn staged(mut self) -> R<Output> {
        if self.remaining != 0 {
            return crate::fail("incomplete PNG");
        }
        chunk(&mut self.encoded, b"IEND", &[])?;
        self.out.file.write_all(&self.encoded)?;
        self.out.file.flush()?;
        Ok(self.out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stored_png_roundtrips_rgb_and_rgba() {
        for width in [3, 16, 22001] {
            let height = 17;
            let mut image = Image::new(width, height);
            let mut mask = Image::new(width, height);
            for (i, value) in image.rgb.iter_mut().enumerate() {
                *value = i as u8;
            }
            for (i, pixel) in mask.rgb.as_chunks_mut::<3>().0.iter_mut().enumerate() {
                pixel[0] = i as u8;
            }
            for rgba in [false, true] {
                let path = std::env::temp_dir().join(format!(
                    "formframe-png-test-{}-{width}-{rgba}.png",
                    std::process::id()
                ));
                let out = image.staged(&path, rgba.then_some(&mask)).unwrap();
                let data = std::fs::read(&out.tmp).unwrap();
                assert_eq!(&data[..8], b"\x89PNG\r\n\x1a\n");
                let mut chunks = &data[8..];
                let mut stream = Vec::new();
                let mut kinds = Vec::new();
                while !chunks.is_empty() {
                    let n = u32::from_be_bytes(chunks[..4].try_into().unwrap()) as usize;
                    let kind = &chunks[4..8];
                    let payload = &chunks[8..8 + n];
                    let mut crc = !0u32;
                    for &v in &chunks[4..8 + n] {
                        crc ^= v as u32;
                        for _ in 0..8 {
                            crc = (crc >> 1) ^ ((0u32.wrapping_sub(crc & 1)) & 0xedb88320);
                        }
                    }
                    assert_eq!(chunks[8 + n..12 + n], (!crc).to_be_bytes());
                    match kind {
                        b"IHDR" => {
                            assert_eq!(payload[..4], (width as u32).to_be_bytes());
                            assert_eq!(payload[4..8], (height as u32).to_be_bytes());
                            assert_eq!(payload[8..], [8, if rgba { 6 } else { 2 }, 0, 0, 0]);
                        }
                        b"IDAT" => stream.extend_from_slice(payload),
                        b"IEND" => assert!(payload.is_empty()),
                        _ => panic!("unexpected chunk"),
                    }
                    kinds.push(kind);
                    chunks = &chunks[12 + n..];
                }
                assert_eq!(kinds[0], b"IHDR");
                assert_eq!(kinds.last().unwrap(), b"IEND");
                assert!(kinds[1..kinds.len() - 1].iter().all(|k| *k == b"IDAT"));
                assert_eq!(stream[..2], [0x78, 1]);
                let mut blocks = &stream[2..];
                let mut raw = Vec::new();
                loop {
                    let flag = blocks[0];
                    assert!(flag <= 1);
                    let n = u16::from_le_bytes(blocks[1..3].try_into().unwrap());
                    assert_eq!(blocks[3..5], (!n).to_le_bytes());
                    raw.extend_from_slice(&blocks[5..5 + n as usize]);
                    blocks = &blocks[5 + n as usize..];
                    if flag == 1 {
                        break;
                    }
                }
                let (mut a, mut b) = (1u32, 0u32);
                for &v in &raw {
                    a = (a + v as u32) % 65521;
                    b = (b + a) % 65521;
                }
                assert_eq!(blocks, ((b << 16) | a).to_be_bytes());
                let mut expected = Vec::new();
                for i in 0..width * height {
                    if i % width == 0 {
                        expected.push(0);
                    }
                    let alpha = mask.rgb[i * 3] as u32;
                    for &v in &image.rgb[i * 3..i * 3 + 3] {
                        expected.push(if rgba {
                            ((v as u32 * 255).checked_div(alpha).unwrap_or(0)).min(255) as u8
                        } else {
                            v
                        });
                    }
                    if rgba {
                        expected.push(alpha as u8);
                    }
                }
                assert_eq!(raw, expected);
            }
        }
    }
}
