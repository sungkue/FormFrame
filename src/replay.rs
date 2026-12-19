use crate::{R, fail, pal::spool};
use std::{
    fs::File,
    io::{Read, Seek, Write},
};

pub struct Replay {
    file: File,
    codec: spool::Codec,
    buf: Vec<u8>,
    pub bytes: u64,
}

impl Replay {
    pub fn new() -> R<Self> {
        Ok(Self {
            file: spool::open()?,
            codec: spool::Codec::new()?,
            buf: Vec::new(),
            bytes: 0,
        })
    }

    pub fn store(&mut self, frame: &[u8]) -> R<()> {
        // A zero header means that the caller's fixed-size frame follows verbatim.
        let n = self.codec.compress(frame, &mut self.buf);
        let data = if n == 0 { frame } else { &self.buf[..n] };
        self.file.write_all(&(n as u32).to_le_bytes())?;
        self.file.write_all(data)?;
        self.bytes += 4 + data.len() as u64;
        Ok(())
    }

    pub fn rewind(&mut self) -> R<()> {
        self.file.rewind()?;
        Ok(())
    }

    pub fn next(&mut self, frame: &mut [u8]) -> R<()> {
        let mut hdr = [0; 4];
        self.file.read_exact(&mut hdr)?;
        let n = u32::from_le_bytes(hdr) as usize;
        if n == 0 {
            self.file.read_exact(frame)?;
        } else {
            if n >= frame.len() || n > self.buf.capacity() {
                return fail("bad replay frame");
            }
            self.buf.resize(n, 0);
            self.file.read_exact(&mut self.buf)?;
            self.codec.decompress(&self.buf, frame)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replay_round_trip_and_rewind() -> R<()> {
        let mut replay = Replay::new()?;
        let frames = [vec![17; 16384], vec![3, 2, 1]];
        for frame in &frames {
            replay.store(frame)?;
        }
        assert_eq!(replay.bytes, replay.file.metadata()?.len());
        for _ in 0..2 {
            replay.rewind()?;
            for frame in &frames {
                let mut restored = vec![0; frame.len()];
                replay.next(&mut restored)?;
                assert_eq!(&restored, frame);
            }
            assert!(replay.next(&mut [0]).is_err());
        }
        Ok(())
    }
}
