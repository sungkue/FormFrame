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
    pub(crate) fn publish(self) -> R<()> {
        system::publish(&self.tmp, &self.path)
    }
    fn publish_replace(self) -> R<()> {
        system::publish_replace(&self.tmp, &self.path)
    }
}
impl Drop for Sealed {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.tmp);
    }
}
pub(crate) fn tick() -> R<()> {
    system::tick()
}
