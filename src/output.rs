use crate::{R, fail, system};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);
struct RemoveOnDrop(PathBuf);
impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            for attempt in 0..10 {
                match fs::remove_file(&self.0) {
                    Ok(()) => break,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => break,
                    Err(_) if attempt < 9 => {
                        std::thread::sleep(std::time::Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        }
    }
}
pub struct Output {
    pub(crate) file: File,
    pub(crate) path: PathBuf,
    pub(crate) tmp: PathBuf,
    cleanup: RemoveOnDrop,
}
impl Output {
    pub(crate) fn new(p: &Path) -> R<Self> {
        Self::staged(p, "part")
    }
    pub(crate) fn staged(p: &Path, extension: &str) -> R<Self> {
        Self::staged_with(p, extension, false)
    }
    pub(crate) fn staged_replace(p: &Path, extension: &str) -> R<Self> {
        Self::staged_with(p, extension, true)
    }
    fn staged_with(p: &Path, extension: &str, allow_existing: bool) -> R<Self> {
        if !allow_existing && p.exists() {
            return fail(&format!(
                "output already exists: {}; choose a new output path",
                p.display()
            ));
        }
        let name = p.file_name().ok_or("missing filename")?.to_string_lossy();
        let tmp = p.with_file_name(format!(
            ".{name}.{}.{}.{extension}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let file = OpenOptions::new().write(true).create_new(true).open(&tmp)?;
        Ok(Self {
            file,
            path: p.into(),
            cleanup: RemoveOnDrop(tmp.clone()),
            tmp,
        })
    }
    pub(crate) fn finish(self) -> R<()> {
        self.seal()?.publish()
    }
    pub(crate) fn finish_replace(self) -> R<()> {
        self.seal()?.publish_replace()
    }
    pub(crate) fn seal(mut self) -> R<Sealed> {
        self.file.flush()?;
        self.file.sync_all()?;
        Ok(self.into_sealed())
    }
    pub(crate) fn seal_buffered(mut self) -> R<Sealed> {
        if std::env::var_os("FORMFRAME_FSYNC").as_deref() == Some(std::ffi::OsStr::new("1")) {
            return self.seal();
        }
        self.file.flush()?;
        Ok(self.into_sealed())
    }
    pub(crate) fn into_sealed(mut self) -> Sealed {
        self.cleanup.0.clear();
        Sealed {
            path: std::mem::take(&mut self.path),
            tmp: std::mem::take(&mut self.tmp),
        }
    }
}
pub(crate) struct Sealed {
    pub(crate) path: PathBuf,
    tmp: PathBuf,
}
impl Sealed {
    pub(crate) fn publish(mut self) -> R<()> {
        system::publish_staged(&mut self.tmp, &self.path)
    }
    fn publish_replace(self) -> R<()> {
        system::publish_replace(&self.tmp, &self.path)
    }
}
impl Drop for Sealed {
    fn drop(&mut self) {
        if !self.tmp.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.tmp);
        }
    }
}
pub(crate) fn tick() -> R<()> {
    system::tick()
}

#[cfg(all(test, windows))]
mod tests {
    use super::Output;
    use std::{fs, io::Write, os::windows::fs::OpenOptionsExt};

    #[test]
    fn staged_publication_does_not_overwrite_a_late_arrival() {
        let dir = std::env::temp_dir().join(format!("formframe-publish-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("output.txt");
        let mut output = Output::new(&path).unwrap();
        output.file.write_all(b"candidate").unwrap();
        let sealed = output.seal().unwrap();
        let tmp = sealed.tmp.clone();
        fs::write(&path, b"original").unwrap();
        assert!(sealed.publish().is_err());
        assert_eq!(fs::read(&path).unwrap(), b"original");
        assert!(!tmp.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn replacement_failure_preserves_existing_output() {
        let dir = std::env::temp_dir().join(format!("formframe-replace-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("output.txt");
        fs::write(&path, b"original").unwrap();
        let mut output = Output::staged_replace(&path, "part").unwrap();
        output.file.write_all(b"replacement").unwrap();
        // a reader of the staged file that does not share delete access makes the rename fail
        // while the existing output stays removable
        const FILE_SHARE_READ_WRITE: u32 = 0x1 | 0x2;
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ_WRITE)
            .open(&output.tmp)
            .unwrap();
        assert!(output.finish_replace().is_err());
        drop(lock);
        assert_eq!(fs::read(&path).unwrap(), b"original");
        let mut output = Output::staged_replace(&path, "part").unwrap();
        output.file.write_all(b"replacement").unwrap();
        output.finish_replace().unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"replacement");
        fs::remove_dir_all(&dir).unwrap();
    }
}
