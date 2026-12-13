use crate::R;
use std::{fs::File, io::Read, path::Path};

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

pub(crate) struct Hash {
    state: [u32; 8],
    buf: [u8; 64],
    buf_len: usize,
    total_len: u64,
}

impl Hash {
    pub(crate) fn new() -> R<Self> {
        Ok(Self {
            state: [
                0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
                0x5be0cd19,
            ],
            buf: [0; 64],
            buf_len: 0,
            total_len: 0,
        })
    }

    fn compress(state: &mut [u32; 8], block: &[u8; 64]) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[4 * i],
                block[4 * i + 1],
                block[4 * i + 2],
                block[4 * i + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (s, v) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
            *s = s.wrapping_add(v);
        }
    }

    pub(crate) fn add(&mut self, mut b: &[u8]) -> R<()> {
        self.total_len = self.total_len.wrapping_add(b.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(b.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&b[..take]);
            self.buf_len += take;
            b = &b[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                Self::compress(&mut self.state, &block);
                self.buf_len = 0;
            }
        }
        while b.len() >= 64 {
            let block: &[u8; 64] = b[..64].try_into().unwrap();
            Self::compress(&mut self.state, block);
            b = &b[64..];
        }
        if !b.is_empty() {
            self.buf[..b.len()].copy_from_slice(b);
            self.buf_len = b.len();
        }
        Ok(())
    }

    // Fingerprint the bytes actually decoded, without reopening the model on a cache miss.
    pub(crate) fn add_source(&mut self, parts: &[&[u8]]) -> R<()> {
        #[cfg(windows)]
        if parts.iter().map(|p| p.len()).sum::<usize>() >= CNG_MIN
            && let Some(mut h) = cng::Sha256::new()
        {
            for part in parts {
                h.add(part)?;
            }
            return self.add(h.finish()?.as_bytes());
        }
        let mut h = Self::new()?;
        for part in parts {
            h.add(part)?;
        }
        self.add(h.finish()?.as_bytes())
    }

    pub(crate) fn finish(mut self) -> R<String> {
        let bits = self.total_len.wrapping_mul(8);
        self.add(&[0x80])?;
        if self.buf_len > 56 {
            let pad = 64 - self.buf_len;
            self.add(&[0u8; 64][..pad])?;
        }
        let zeros = 56 - self.buf_len;
        if zeros > 0 {
            self.add(&[0u8; 56][..zeros])?;
        }
        self.add(&bits.to_be_bytes())?;
        let mut out = String::with_capacity(64);
        for word in self.state {
            for byte in word.to_be_bytes() {
                out.push_str(&format!("{byte:02x}"));
            }
        }
        Ok(out)
    }
}

// For small inputs the first CNG call can cost more than hashing the whole model.
#[cfg(windows)]
const CNG_MIN: usize = 8 << 10;

// CNG dispatches to the host's accelerated SHA-256 implementation. Older
// Windows versions can reject the pseudo-handle and use the portable path.
#[cfg(windows)]
mod cng {
    use crate::R;
    use std::ptr::null_mut;

    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptCreateHash(
            alg: usize,
            hash: *mut usize,
            object: *mut u8,
            object_len: u32,
            secret: *const u8,
            secret_len: u32,
            flags: u32,
        ) -> i32;
        fn BCryptHashData(hash: usize, data: *const u8, len: u32, flags: u32) -> i32;
        fn BCryptFinishHash(hash: usize, out: *mut u8, len: u32, flags: u32) -> i32;
        fn BCryptDestroyHash(hash: usize) -> i32;
    }

    pub(super) struct Sha256(usize);
    impl Sha256 {
        pub fn new() -> Option<Self> {
            const BCRYPT_SHA256_ALG_HANDLE: usize = 0x41;
            let mut h = 0;
            // CNG owns the state buffer until BCryptDestroyHash.
            let status = unsafe {
                BCryptCreateHash(
                    BCRYPT_SHA256_ALG_HANDLE,
                    &mut h,
                    null_mut(),
                    0,
                    std::ptr::null(),
                    0,
                    0,
                )
            };
            if status < 0 { None } else { Some(Self(h)) }
        }
        pub fn add(&mut self, data: &[u8]) -> R<()> {
            let len = u32::try_from(data.len())?;
            let status = unsafe { BCryptHashData(self.0, data.as_ptr(), len, 0) };
            if status < 0 {
                return Err(format!("BCryptHashData failed: {status:#x}").into());
            }
            Ok(())
        }
        pub fn finish(self) -> R<String> {
            let mut out = [0u8; 32];
            let status = unsafe { BCryptFinishHash(self.0, out.as_mut_ptr(), out.len() as u32, 0) };
            if status < 0 {
                return Err(format!("BCryptFinishHash failed: {status:#x}").into());
            }
            use std::fmt::Write;
            let mut hex = String::with_capacity(64);
            for byte in out {
                write!(&mut hex, "{byte:02x}")?;
            }
            Ok(hex)
        }
    }
    impl Drop for Sha256 {
        fn drop(&mut self) {
            unsafe {
                BCryptDestroyHash(self.0);
            }
        }
    }
}

pub(crate) fn stream_digest(mut file: impl Read, len: u64) -> R<String> {
    #[cfg(windows)]
    let mut fast = (len >= CNG_MIN as u64).then(cng::Sha256::new).flatten();
    let mut hash = Hash::new()?;
    let mut buf = vec![0u8; len.clamp(4096, 256 << 10) as usize];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        crate::system::check_canceled()?;
        #[cfg(windows)]
        if let Some(h) = &mut fast {
            h.add(&buf[..n])?;
            continue;
        }
        hash.add(&buf[..n])?
    }
    #[cfg(windows)]
    if let Some(h) = fast {
        return h.finish();
    }
    hash.finish()
}

// Content identity must survive replacements that preserve size and timestamps.
pub(crate) fn hash_file(p: &Path) -> R<String> {
    let file = File::open(p)?;
    let len = file.metadata()?.len();
    stream_digest(file, len)
}

pub(super) fn file_hashes(files: &[std::path::PathBuf]) -> R<Vec<String>> {
    if files.len() <= 2 {
        files.iter().map(|p| hash_file(p)).collect()
    } else {
        crate::parallel::collect(files.len(), 256 << 10, |i| hash_file(&files[i]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_nist_vectors() -> R<()> {
        let empty = Hash::new()?.finish()?;
        assert_eq!(
            empty,
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        let mut h = Hash::new()?;
        h.add(b"abc")?;
        assert_eq!(
            h.finish()?,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        Ok(())
    }

    #[test]
    fn streamed_file_digest_matches_portable_hash() -> R<()> {
        let bytes: Vec<_> = (0..(512 << 10) + 37).map(|i| i as u8).collect();
        for n in [0, 3, 55, 56, 64, 4096, 8191, 8192, 256 << 10, bytes.len()] {
            let data = &bytes[..n];
            let mut hash = Hash::new()?;
            hash.add(data)?;
            let digest = hash.finish()?;
            assert_eq!(stream_digest(data, n as u64)?, digest);
            let mut source = Hash::new()?;
            source.add_source(&[&data[..n / 2], &data[n / 2..]])?;
            let mut expected = Hash::new()?;
            expected.add(digest.as_bytes())?;
            assert_eq!(source.finish()?, expected.finish()?);
        }
        Ok(())
    }
}
