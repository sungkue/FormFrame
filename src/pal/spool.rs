//! Replay files are private and removed on close (Windows) or unlinked at open (Unix).
use crate::R;
use std::{
    fs::{File, OpenOptions},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn open() -> R<File> {
    let path = std::env::temp_dir().join(format!(
        "formframe-replay-{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut opts = OpenOptions::new();
    opts.read(true).write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x04000000 | 0x08000000); // DELETE_ON_CLOSE | SEQUENTIAL_SCAN
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts.open(&path)?;
    #[cfg(unix)]
    std::fs::remove_file(&path)?;
    Ok(file)
}

pub(crate) use platform::Codec;

#[cfg(windows)]
mod platform {
    use crate::R;
    use crate::fail;
    use std::ffi::c_void;
    type H = *mut c_void;
    #[link(name = "cabinet")]
    unsafe extern "system" {
        fn CreateCompressor(algorithm: u32, alloc: H, handle: *mut H) -> i32;
        fn CreateDecompressor(algorithm: u32, alloc: H, handle: *mut H) -> i32;
        fn Compress(
            h: H,
            input: *const u8,
            n: usize,
            output: *mut u8,
            cap: usize,
            written: *mut usize,
        ) -> i32;
        fn Decompress(
            h: H,
            input: *const u8,
            n: usize,
            output: *mut u8,
            cap: usize,
            written: *mut usize,
        ) -> i32;
        fn CloseCompressor(h: H) -> i32;
        fn CloseDecompressor(h: H) -> i32;
    }

    pub(crate) struct Codec {
        enc: H,
        dec: H,
    }
    impl Codec {
        pub(crate) fn new() -> R<Self> {
            let mut s = Self {
                enc: std::ptr::null_mut(),
                dec: std::ptr::null_mut(),
            };
            // SAFETY: null selects default allocation, both handle slots are writable.
            unsafe {
                if CreateCompressor(3, std::ptr::null_mut(), &mut s.enc) == 0
                    || CreateDecompressor(3, std::ptr::null_mut(), &mut s.dec) == 0
                {
                    return Err(std::io::Error::last_os_error().into());
                }
            }
            Ok(s)
        }
        pub(crate) fn compress(&mut self, frame: &[u8], buf: &mut Vec<u8>) -> usize {
            buf.resize(frame.len(), 0);
            let mut n = 0;
            // SAFETY: enc is live and exclusive, the slices are disjoint and cover
            // the given lengths, and n remains writable throughout the call.
            let ok = unsafe {
                Compress(
                    self.enc,
                    frame.as_ptr(),
                    frame.len(),
                    buf.as_mut_ptr(),
                    buf.len(),
                    &mut n,
                )
            };
            if ok != 0 && n < frame.len() && u32::try_from(n).is_ok() {
                n
            } else {
                0
            }
        }
        pub(crate) fn decompress(&mut self, buf: &[u8], frame: &mut [u8]) -> R<()> {
            let mut written = 0;
            // SAFETY: dec is live and exclusive, the input cannot alias the writable
            // output, and both slice lengths and the output count pointer are valid.
            let ok = unsafe {
                Decompress(
                    self.dec,
                    buf.as_ptr(),
                    buf.len(),
                    frame.as_mut_ptr(),
                    frame.len(),
                    &mut written,
                )
            };
            if ok == 0 || written != frame.len() {
                return fail("replay decompression failed");
            }
            Ok(())
        }
    }
    impl Drop for Codec {
        fn drop(&mut self) {
            // SAFETY: each non-null handle belongs to this non-cloneable Codec,
            // including when only the compressor was initialized.
            unsafe {
                if !self.enc.is_null() {
                    CloseCompressor(self.enc);
                }
                if !self.dec.is_null() {
                    CloseDecompressor(self.dec);
                }
            }
        }
    }
}

#[cfg(unix)]
mod platform {
    use crate::{R, fail};
    pub(crate) struct Codec;
    impl Codec {
        pub(crate) fn new() -> R<Self> {
            Ok(Self)
        }
        pub(crate) fn compress(&mut self, _: &[u8], _: &mut Vec<u8>) -> usize {
            0
        }
        pub(crate) fn decompress(&mut self, _: &[u8], _: &mut [u8]) -> R<()> {
            fail("bad replay frame")
        }
    }
}
