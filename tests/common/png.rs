use std::{fs, path::Path, process::Command};

pub fn decode_stored_png_rgb(path: &Path) -> (usize, usize, Vec<[u8; 3]>) {
    let data = fs::read(path).unwrap();
    assert_eq!(&data[..8], b"\x89PNG\r\n\x1a\n");
    let mut chunks = &data[8..];
    let (mut w, mut h, mut channels) = (0usize, 0usize, 3usize);
    let mut stream = Vec::new();
    while !chunks.is_empty() {
        let n = u32::from_be_bytes(chunks[..4].try_into().unwrap()) as usize;
        let kind = &chunks[4..8];
        let payload = &chunks[8..8 + n];
        match kind {
            b"IHDR" => {
                w = u32::from_be_bytes(payload[..4].try_into().unwrap()) as usize;
                h = u32::from_be_bytes(payload[4..8].try_into().unwrap()) as usize;
                channels = if payload[9] == 6 { 4 } else { 3 };
            }
            b"IDAT" => stream.extend_from_slice(payload),
            b"IEND" => break,
            _ => {}
        }
        chunks = &chunks[12 + n..];
    }
    assert_eq!(stream[..2], [0x78, 1]);
    let mut blocks = &stream[2..];
    let mut raw = Vec::new();
    loop {
        let flag = blocks[0];
        let n = u16::from_le_bytes(blocks[1..3].try_into().unwrap()) as usize;
        raw.extend_from_slice(&blocks[5..5 + n]);
        blocks = &blocks[5 + n..];
        if flag == 1 {
            break;
        }
    }
    let stride = 1 + w * channels;
    assert_eq!(
        raw.len(),
        h * stride,
        "only stored (uncompressed) PNG supported"
    );
    let mut px = Vec::with_capacity(w * h);
    for y in 0..h {
        for p in raw[y * stride + 1..(y + 1) * stride].chunks_exact(channels) {
            px.push([p[0], p[1], p[2]]);
        }
    }
    (w, h, px)
}
pub fn decode_png_rgb24(path: &Path) -> Vec<u8> {
    let out = Command::new("ffmpeg")
        .args(["-nostdin", "-v", "error", "-i"])
        .arg(path)
        .args(["-f", "rawvideo", "-pix_fmt", "rgb24", "pipe:1"])
        .output()
        .unwrap();
    assert!(out.status.success(), "ffmpeg decode failed for {:?}", path);
    out.stdout
}

pub fn write_png_rgba(path: &Path, w: u32, h: u32, rgba: &[u8]) {
    assert_eq!(rgba.len(), (w * h * 4) as usize);
    let mut raw = Vec::with_capacity((w as usize * 4 + 1) * h as usize);
    for y in 0..h as usize {
        raw.push(0);
        let row = y * w as usize * 4;
        raw.extend_from_slice(&rgba[row..row + w as usize * 4]);
    }
    let mut zlib = Vec::with_capacity(raw.len() + 16);
    zlib.extend_from_slice(&[0x78, 0x01]);
    let mut pos = 0;
    while pos < raw.len() {
        let len = (raw.len() - pos).min(65535);
        let final_blk = u8::from(pos + len == raw.len());
        zlib.push(final_blk);
        zlib.extend_from_slice(&(len as u16).to_le_bytes());
        zlib.extend_from_slice(&(!(len as u16)).to_le_bytes());
        zlib.extend_from_slice(&raw[pos..pos + len]);
        pos += len;
    }
    let (mut s1, mut s2) = (1u32, 0u32);
    for &b in &raw {
        s1 = (s1 + u32::from(b)) % 65521;
        s2 = (s2 + s1) % 65521;
    }
    zlib.extend_from_slice(&((s2 << 16) | s1).to_be_bytes());

    fn crc32(data: &[u8]) -> u32 {
        let mut c = 0xffff_ffffu32;
        for &b in data {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = if c & 1 != 0 {
                    (c >> 1) ^ 0xedb8_8320
                } else {
                    c >> 1
                };
            }
        }
        !c
    }
    fn push_chunk(out: &mut Vec<u8>, tag: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(tag);
        out.extend_from_slice(data);
        let crc = crc32(&out[start..]);
        out.extend_from_slice(&crc.to_be_bytes());
    }

    let mut png = Vec::new();
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    push_chunk(&mut png, b"IHDR", &ihdr);
    push_chunk(&mut png, b"IDAT", &zlib);
    push_chunk(&mut png, b"IEND", &[]);
    fs::write(path, png).unwrap();
}
