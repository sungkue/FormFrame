//! Platform-specific worker filenames and subprocess setup.
use std::{path::Path, process::Command};

pub(crate) const HOME_ENV: &str = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
pub(crate) const NEDO_PYTHON: &str = if cfg!(windows) {
    "nedo-env/Scripts/python.exe"
} else {
    "nedo-env/bin/python"
};

pub(crate) fn background(program: &Path) -> Command {
    let cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut cmd = cmd;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        cmd
    }
    #[cfg(not(windows))]
    cmd
}

/// A photoreal worker exists for this system.
pub(crate) const PHOTOREAL: bool = cfg!(any(windows, target_os = "macos"));

pub(crate) const PATH_FILES: [&str; 3] = if cfg!(target_os = "macos") {
    ["ff-path", "worker-metal", "path.metal"]
} else {
    ["ff-path.exe", "worker.exe", "device.ptx"]
};

#[cfg(target_os = "macos")]
pub(crate) fn path_python(dir: &Path) -> Command {
    let venv = dir.join(".venv/bin/python3");
    if venv.is_file() {
        Command::new(venv)
    } else {
        Command::new("python3")
    }
}

#[cfg(not(target_os = "macos"))]
pub(crate) fn path_python(_: &Path) -> Command {
    Command::new("python")
}
