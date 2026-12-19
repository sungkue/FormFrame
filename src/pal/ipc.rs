//! Local IPC transport only. The wire protocol and daemon identity stay in server.
use crate::{R, fail};
#[cfg(windows)]
use std::{
    ffi::c_void,
    fs::{File, OpenOptions},
    os::windows::io::{AsRawHandle, FromRawHandle},
};
#[cfg(unix)]
use std::{
    fs,
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
};
#[cfg(windows)]
const PIPE: &str = r"\\.\pipe\formframe-v1";
#[cfg(windows)]
#[repr(C)]
struct Security {
    length: u32,
    descriptor: *mut c_void,
    inherit: i32,
}
#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateNamedPipeW(
        name: *const u16,
        open: u32,
        mode: u32,
        count: u32,
        out: u32,
        input: u32,
        timeout: u32,
        sec: *mut Security,
    ) -> *mut c_void;
    fn ConnectNamedPipe(pipe: *mut c_void, ov: *mut c_void) -> i32;
    fn WaitNamedPipeW(name: *const u16, ms: u32) -> i32;
    fn LocalFree(p: *mut c_void) -> *mut c_void;
}
#[cfg(windows)]
#[link(name = "advapi32")]
unsafe extern "system" {
    fn ConvertStringSecurityDescriptorToSecurityDescriptorW(
        s: *const u16,
        version: u32,
        out: *mut *mut c_void,
        len: *mut u32,
    ) -> i32;
}

#[cfg(any(unix, test))]
pub(crate) fn check_socket_path(path: &str) -> R<()> {
    // Leave room for the terminating NUL in macOS sockaddr_un.sun_path.
    if path.len() >= 104 {
        return fail("FormFrame socket path must be under 104 bytes");
    }
    if path.contains('\0') {
        return fail("FormFrame socket path cannot contain NUL");
    }
    Ok(())
}

pub(crate) fn endpoint(id: &str) -> R<String> {
    #[cfg(windows)]
    return Ok(format!("{PIPE}.{id}"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, MetadataExt};
        unsafe extern "C" {
            fn geteuid() -> u32;
        }
        // SAFETY: geteuid takes no arguments and returns the effective uid of this process.
        let uid = unsafe { geteuid() };
        let dir = PathBuf::from(format!("/tmp/ff-{uid}"));
        if let Err(e) = fs::DirBuilder::new().mode(0o700).create(&dir)
            && e.kind() != std::io::ErrorKind::AlreadyExists
        {
            return Err(e.into());
        }
        let meta = dir.symlink_metadata()?;
        if !meta.is_dir() || meta.uid() != uid || meta.mode() & 0o077 != 0 {
            return fail("unsafe FormFrame socket directory");
        }
        let path = dir
            .join(format!("{id}.sock"))
            .to_string_lossy()
            .into_owned();
        check_socket_path(&path)?;
        Ok(path)
    }
}

pub(crate) fn lock_file(name: &str, kind: &str) -> R<std::fs::File> {
    #[cfg(windows)]
    let path = std::env::temp_dir().join(format!("formframe{}.{}", &name[PIPE.len()..], kind));
    #[cfg(unix)]
    let path = Path::new(name).with_extension(kind);
    Ok(std::fs::File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)?)
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
#[cfg(windows)]
fn pipe(name: &str, first: bool) -> R<File> {
    // SAFETY: both UTF-16 strings are terminated and live through their calls.
    // The initialized descriptor is freed once after CreateNamedPipeW returns,
    // and only a valid, newly owned handle is transferred to File.
    unsafe {
        let mut descriptor = std::ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide("D:P(A;;GA;;;OW)").as_ptr(),
            1,
            &mut descriptor,
            std::ptr::null_mut(),
        ) == 0
        {
            return Err(std::io::Error::last_os_error().into());
        }
        let mut sec = Security {
            length: std::mem::size_of::<Security>() as u32,
            descriptor,
            inherit: 0,
        };
        let h = CreateNamedPipeW(
            wide(name).as_ptr(),
            3 | if first { 0x80000 } else { 0 },
            8,
            255,
            65536,
            65536,
            10000,
            &mut sec,
        );
        let err = std::io::Error::last_os_error();
        LocalFree(descriptor);
        if h as isize == -1 {
            return Err(format!("local motion pipe: {err}").into());
        }
        Ok(File::from_raw_handle(h))
    }
}
#[cfg(windows)]
pub(crate) fn connect(name: &str) -> R<Option<File>> {
    for retry in 0..=64 {
        match OpenOptions::new().read(true).write(true).open(name) {
            Ok(f) => return Ok(Some(f)),
            Err(e) if e.raw_os_error() == Some(2) => return Ok(None),
            Err(e) if e.raw_os_error() == Some(5) && retry < 16 => {
                std::thread::sleep(std::time::Duration::from_millis(
                    crate::contract_types::backoff_ms(retry),
                ));
            }
            Err(e) if e.raw_os_error() == Some(231) => {
                // SAFETY: wide returns terminated UTF-16 valid for the entire wait.
                if unsafe { WaitNamedPipeW(wide(name).as_ptr(), 30000) } == 0 {
                    return fail("worker pipe busy or offline");
                }
            }
            Err(e) => return Err(e.into()),
        }
    }
    fail("worker pipe busy")
}
#[cfg(unix)]
pub(crate) fn connect(name: &str) -> R<Option<UnixStream>> {
    use std::io::ErrorKind;
    check_socket_path(name)?;
    loop {
        match UnixStream::connect(name) {
            Ok(s) => return Ok(Some(s)),
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::ConnectionRefused) => {
                return Ok(None);
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(e) => return Err(e.into()),
        }
    }
}

#[cfg(windows)]
pub(crate) struct Listener {
    name: String,
    next: File,
}

#[cfg(windows)]
impl Listener {
    pub(crate) fn bind(name: &str) -> R<Self> {
        Ok(Self {
            name: name.to_owned(),
            next: pipe(name, true)?,
        })
    }

    pub(crate) fn accept(&mut self) -> R<File> {
        loop {
            // SAFETY: next owns a live synchronous named pipe, so no OVERLAPPED is needed.
            let ok = unsafe { ConnectNamedPipe(self.next.as_raw_handle(), std::ptr::null_mut()) };
            let error = std::io::Error::last_os_error();
            let fresh = pipe(&self.name, false)?;
            let client = std::mem::replace(&mut self.next, fresh);
            if ok == 0 && error.raw_os_error() != Some(535) {
                if error.raw_os_error() == Some(232) {
                    continue;
                }
                return Err(error.into());
            }

            return Ok(client);
        }
    }
}

#[cfg(unix)]
pub(crate) struct Listener {
    socket: UnixListener,
    // Hold the owner lock for as long as this process accepts connections.
    _owner: fs::File,
}

#[cfg(unix)]
impl Listener {
    pub(crate) fn bind(name: &str) -> R<Self> {
        use std::os::unix::fs::PermissionsExt;
        check_socket_path(name)?;
        let owner = lock_file(name, "owner")?;
        owner
            .try_lock()
            .map_err(|e| format!("daemon already running or unavailable: {e}"))?;
        if UnixStream::connect(name).is_ok() {
            return fail("local motion pipe: already in use");
        }
        let _ = fs::remove_file(name);
        let socket = UnixListener::bind(name).map_err(|e| format!("local motion pipe: {e}"))?;
        fs::set_permissions(name, fs::Permissions::from_mode(0o600))?;
        Ok(Self {
            socket,
            _owner: owner,
        })
    }

    pub(crate) fn accept(&mut self) -> R<UnixStream> {
        loop {
            match self.socket.accept() {
                Ok((client, _)) => return Ok(client),
                Err(e)
                    if matches!(
                        e.kind(),
                        std::io::ErrorKind::Interrupted
                            | std::io::ErrorKind::ConnectionAborted
                            | std::io::ErrorKind::ConnectionReset
                    ) =>
                {
                    continue;
                }
                Err(e) => return Err(e.into()),
            }
        }
    }
}

#[cfg(test)]
#[test]
fn sun_path_counts_bytes_and_reserves_a_terminator() {
    let prefix = "한".repeat(34);
    assert!(check_socket_path(&format!("{prefix}x")).is_ok());
    assert!(check_socket_path(&format!("{prefix}xx")).is_err());
    assert!(check_socket_path(&"x".repeat(105)).is_err());
    assert!(check_socket_path("a\0b").is_err());
}
