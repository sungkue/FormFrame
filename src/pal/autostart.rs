use crate::{R, fail};
use std::{ffi::OsString, path::PathBuf};

const PRESETS_DIR: &str = "FORMFRAME_PRESETS_DIR";

// The daemon starts beside the executable. Resolve relative packs in the calling CLI's directory.
fn preset_override(dir: Option<OsString>) -> std::io::Result<Option<PathBuf>> {
    dir.filter(|p| !p.is_empty() && std::path::Path::new(p).is_relative())
        .map(std::path::absolute)
        .transpose()
}

#[test]
fn only_relative_preset_paths_need_a_child_override() -> R<()> {
    let dir = std::env::current_dir()?.join("studio 한글");
    assert_eq!(
        preset_override(Some("studio 한글".into()))?,
        Some(dir.clone())
    );
    assert_eq!(preset_override(Some(dir.into_os_string()))?, None);
    assert_eq!(preset_override(Some(OsString::new()))?, None);
    assert_eq!(preset_override(None)?, None);
    Ok(())
}

#[derive(Clone, Copy, Default)]
pub struct LaunchOptions<'a> {
    pub pipe: Option<&'a str>,
    pub cpu_pct: Option<usize>,
    pub pin: Option<bool>,
    pub threads: Option<usize>,
    pub renders: Option<usize>,
    pub mem_mb: Option<usize>,
    pub renderer: Option<&'a str>,
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{
        ffi::{OsStr, c_void},
        fs::OpenOptions,
        os::windows::{
            ffi::OsStrExt,
            io::{AsRawHandle, FromRawHandle, IntoRawHandle, OwnedHandle},
        },
        ptr::null_mut,
    };
    type H = *mut c_void;
    #[repr(C)]
    struct Startup {
        size: u32,
        reserved: *mut u16,
        desktop: *mut u16,
        title: *mut u16,
        geometry: [u32; 7],
        flags: u32,
        show: u16,
        bytes: u16,
        data: *mut u8,
        input: H,
        output: H,
        error: H,
    }
    #[repr(C)]
    struct Process {
        process: H,
        thread: H,
        pid: u32,
        tid: u32,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateProcessW(
            app: *const u16,
            cmd: *mut u16,
            pattr: H,
            tattr: H,
            inherit: i32,
            flags: u32,
            env: H,
            cwd: *const u16,
            start: *mut Startup,
            out: *mut Process,
        ) -> i32;
        fn CreateEventW(sec: H, manual: i32, initial: i32, name: *const u16) -> H;
        fn OpenEventW(access: u32, inherit: i32, name: *const u16) -> H;
        fn SetEvent(event: H) -> i32;
        fn SetStdHandle(kind: u32, h: H) -> i32;
        fn WaitForMultipleObjects(n: u32, hs: *const H, all: i32, ms: u32) -> u32;
    }
    fn wide(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain([0]).collect()
    }
    // Preserve the inherited block's order, including per-drive entries such as =C:.
    fn child_environment(
        vars: impl IntoIterator<Item = (OsString, OsString)>,
        presets: &OsStr,
    ) -> Vec<u16> {
        let mut block = Vec::new();
        for (key, value) in vars {
            let value = if key.eq_ignore_ascii_case(OsStr::new(PRESETS_DIR)) {
                presets
            } else {
                &value
            };
            block.extend(key.encode_wide());
            block.push(b'=' as u16);
            block.extend(value.encode_wide().chain([0]));
        }
        if block.is_empty() {
            block.push(0);
        }
        block.push(0);
        block
    }
    #[test]
    fn child_environment_replaces_only_the_preset_value() {
        let vars = [
            ("=C:".into(), r"C:\work".into()),
            ("FormFrame_Presets_Dir".into(), "studio".into()),
            ("OTHER".into(), "x=y".into()),
        ];
        assert_eq!(
            child_environment(vars, OsStr::new(r"C:\한글\studio")),
            wide(OsStr::new(
                "=C:=C:\\work\0FormFrame_Presets_Dir=C:\\한글\\studio\0OTHER=x=y\0"
            ))
        );
    }
    fn event_name(pid: u32) -> Vec<u16> {
        wide(OsStr::new(&format!("Local\\FormFrameReady-{pid}")))
    }
    fn owned(h: H) -> R<OwnedHandle> {
        if h.is_null() {
            return Err(std::io::Error::last_os_error().into());
        }
        // SAFETY: Only newly returned event/process/thread handles reach here, once, after the null check.
        Ok(unsafe { OwnedHandle::from_raw_handle(h) })
    }
    pub fn launch(opts: LaunchOptions<'_>) -> R<()> {
        let path = std::env::current_exe()?;
        let caller = std::process::id();
        let name = event_name(caller);
        // SAFETY: name is terminated UTF-16 and remains live through the call.
        let event = owned(unsafe { CreateEventW(null_mut(), 1, 0, name.as_ptr()) })?;
        let mut cmd = OsString::from("\"");
        cmd.push(&path);
        cmd.push(format!("\" serve --ready-event={caller}"));
        if let Some(pin) = opts.pin {
            cmd.push(if pin { " --pin" } else { " --no-pin" });
        }
        if let Some(name) = opts.pipe {
            cmd.push(format!(" --pipe {name}"));
        }
        if let Some(pct) = opts.cpu_pct {
            cmd.push(format!(" --cpu-pct {pct}"));
        }
        if let Some(threads) = opts.threads {
            cmd.push(format!(" --threads {threads}"));
        }
        if let Some(renders) = opts.renders {
            cmd.push(format!(" --renders {renders}"));
        }
        if let Some(mem_mb) = opts.mem_mb {
            cmd.push(format!(" --mem-mb {mem_mb}"));
        }
        if let Some(renderer) = opts.renderer {
            cmd.push(format!(" --renderer {renderer}"));
        }
        let mut cmd = wide(&cmd);
        let program = wide(path.as_os_str());
        let cwd = wide(
            path.parent()
                .ok_or("missing executable directory")?
                .as_os_str(),
        );
        let mut block = preset_override(std::env::var_os(PRESETS_DIR))?
            .map(|dir| child_environment(std::env::vars_os(), dir.as_os_str()));
        let mut flags = 0x08000000; // CREATE_NO_WINDOW
        let env = block.as_mut().map_or(null_mut(), |b| {
            flags |= 0x400; // CREATE_UNICODE_ENVIRONMENT
            b.as_mut_ptr().cast()
        });
        // SAFETY: The repr(C) structures contain only integers and pointers (zero is valid).
        // Strings and the optional double-NUL UTF-16 environment live through CreateProcessW.
        // cmd is writable, and both waited handles remain owned.
        unsafe {
            let mut startup: Startup = std::mem::zeroed();
            startup.size = std::mem::size_of::<Startup>() as u32;
            let mut info: Process = std::mem::zeroed();
            if CreateProcessW(
                program.as_ptr(),
                cmd.as_mut_ptr(),
                null_mut(),
                null_mut(),
                0,
                flags,
                env,
                cwd.as_ptr(),
                &mut startup,
                &mut info,
            ) == 0
            {
                return Err(std::io::Error::last_os_error().into());
            }
            let child = owned(info.process)?;
            drop(owned(info.thread)?);
            let handles = [event.as_raw_handle(), child.as_raw_handle()];
            match WaitForMultipleObjects(2, handles.as_ptr(), 0, 30000) {
                0 | 1 => Ok(()),
                258 => fail("server startup timed out; inspect the FormFrame server log"),
                _ => Err(std::io::Error::last_os_error().into()),
            }
        }
    }
    pub fn prepare(pid: u32) -> R<u32> {
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(std::env::temp_dir().join("formframe-server.jsonl"))?;
        // SAFETY: log owns an open handle retained for process lifetime on success.
        if unsafe { SetStdHandle((-12i32) as u32, log.as_raw_handle()) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let _ = log.into_raw_handle();
        Ok(pid)
    }
    pub fn ready(pid: u32) -> R<()> {
        // SAFETY: The terminated UTF-16 temporary lives until OpenEventW returns.
        let event = owned(unsafe { OpenEventW(2, 0, event_name(pid).as_ptr()) })?;
        // SAFETY: event owns the open handle with EVENT_MODIFY_STATE access.
        if unsafe { SetEvent(event.as_raw_handle()) } == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(())
    }
}

#[cfg(unix)]
mod platform {
    use super::*;
    use std::{
        fs::OpenOptions,
        os::unix::process::CommandExt,
        process::{Command, Stdio},
        time::{Duration, Instant},
    };
    unsafe extern "C" {
        fn setsid() -> i32;
    }
    fn ready_file(pid: u32) -> PathBuf {
        std::env::temp_dir().join(format!("formframe-ready-{pid}"))
    }
    pub fn launch(opts: LaunchOptions<'_>) -> R<()> {
        let path = std::env::current_exe()?;
        let caller = std::process::id();
        let marker = ready_file(caller);
        let _ = std::fs::remove_file(&marker);
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(std::env::temp_dir().join("formframe-server.jsonl"))?;
        let mut cmd = Command::new(&path);
        cmd.arg("serve")
            .arg(format!("--ready-event={caller}"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(log));
        if let Some(dir) = path.parent() {
            cmd.current_dir(dir);
        }
        if let Some(dir) = preset_override(std::env::var_os(PRESETS_DIR))? {
            cmd.env(PRESETS_DIR, dir);
        }
        if let Some(pin) = opts.pin {
            cmd.arg(if pin { "--pin" } else { "--no-pin" });
        }
        if let Some(name) = opts.pipe {
            cmd.args(["--pipe", name]);
        }
        if let Some(pct) = opts.cpu_pct {
            cmd.args(["--cpu-pct", &pct.to_string()]);
        }
        if let Some(threads) = opts.threads {
            cmd.args(["--threads", &threads.to_string()]);
        }
        if let Some(renders) = opts.renders {
            cmd.args(["--renders", &renders.to_string()]);
        }
        if let Some(mem_mb) = opts.mem_mb {
            cmd.args(["--mem-mb", &mem_mb.to_string()]);
        }
        if let Some(renderer) = opts.renderer {
            cmd.args(["--renderer", renderer]);
        }
        // SAFETY: The post-fork callback only calls async-signal-safe setsid and never allocates.
        unsafe {
            cmd.pre_exec(|| {
                let _ = setsid();
                Ok(())
            });
        }
        let mut child = cmd.spawn()?;
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if marker.exists() {
                let _ = std::fs::remove_file(&marker);
                return Ok(());
            }
            if child.try_wait()?.is_some() {
                let _ = std::fs::remove_file(&marker);
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = std::fs::remove_file(&marker);
        fail("server startup timed out; inspect the FormFrame server log")
    }
    pub fn prepare(pid: u32) -> R<u32> {
        Ok(pid)
    }
    pub fn ready(pid: u32) -> R<()> {
        let _ = std::fs::write(ready_file(pid), b"ready");
        Ok(())
    }
}

pub use platform::{launch, prepare, ready};
