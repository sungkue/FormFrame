//! Optional system acceleration for hashing known-length streams.
use crate::{R, batch::sha256::Hash};

pub(crate) enum Digest {
    Portable(Hash),
    #[cfg(windows)]
    Native(cng::Sha256),
}

impl Digest {
    pub(crate) fn new(_len: u64) -> R<Self> {
        #[cfg(windows)]
        if _len >= CNG_MIN as u64
            && let Some(h) = cng::Sha256::new()
        {
            return Ok(Self::Native(h));
        }
        Ok(Self::Portable(Hash::new()?))
    }
    pub(crate) fn add(&mut self, data: &[u8]) -> R<()> {
        match self {
            Self::Portable(h) => h.add(data),
            #[cfg(windows)]
            Self::Native(h) => h.add(data),
        }
    }
    pub(crate) fn finish(self) -> R<String> {
        match self {
            Self::Portable(h) => h.finish(),
            #[cfg(windows)]
            Self::Native(h) => h.finish(),
        }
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

    pub(crate) struct Sha256(usize);
    impl Sha256 {
        pub fn new() -> Option<Self> {
            const BCRYPT_SHA256_ALG_HANDLE: usize = 0x41;
            let mut h = 0;
            // SAFETY: h is writable, both null buffers have zero length, and CNG
            // owns the allocated state until BCryptDestroyHash.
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
            // SAFETY: the handle is live and exclusively borrowed; data covers len bytes.
            let status = unsafe { BCryptHashData(self.0, data.as_ptr(), len, 0) };
            if status < 0 {
                return Err(format!("BCryptHashData failed: {status:#x}").into());
            }
            Ok(())
        }
        pub fn finish(self) -> R<String> {
            let mut out = [0u8; 32];
            // SAFETY: self owns the live SHA-256 handle, out has exactly 32 writable bytes.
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
            // SAFETY: only successful creation constructs Self, which is never cloned.
            unsafe {
                BCryptDestroyHash(self.0);
            }
        }
    }
}
