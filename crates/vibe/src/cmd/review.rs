//! `vibe review`: forwards the whole tail to `vibe-flow review`.
//!
//! `vibe` has no Cargo edge to `vibe-flow`; the engine is a separate binary.
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

const ENGINE: &str = "vibe-flow";
const MISSING: &str = "vibe: vibe-flow is not installed; vibe review needs it on PATH";
const NOT_INSTALLED: u8 = 1;

fn candidate(dir: &Path) -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["vibe-flow.exe", "vibe-flow"]
    } else {
        &[ENGINE]
    };
    names.iter().map(|n| dir.join(n)).find(|p| is_runnable(p))
}

#[cfg(unix)]
fn is_runnable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_runnable(path: &Path) -> bool {
    path.is_file()
}

/// A sibling of the running executable wins over `PATH`: installed binaries ship side by side.
pub fn resolve(exe_dir: Option<&Path>, path_var: Option<&OsStr>) -> Option<PathBuf> {
    exe_dir.and_then(candidate).or_else(|| {
        path_var.and_then(|p| {
            std::env::split_paths(p)
                .filter(|d| !d.as_os_str().is_empty())
                .find_map(|d| candidate(&d))
        })
    })
}

pub fn review(args: &[OsString]) -> u8 {
    let exe = std::env::current_exe().ok();
    let exe_dir = exe.as_deref().and_then(Path::parent);
    let Some(engine) = resolve(exe_dir, std::env::var_os("PATH").as_deref()) else {
        eprintln!("{MISSING}");
        return NOT_INSTALLED;
    };
    let mut cmd = Command::new(&engine);
    cmd.arg("review").args(args);
    run(&mut cmd, &engine)
}

/// `exec` replaces `vibe`, so the engine's exit code and any fatal signal reach the caller
/// unchanged. It only returns when the exec itself failed.
#[cfg(unix)]
fn run(cmd: &mut Command, engine: &Path) -> u8 {
    use std::os::unix::process::CommandExt;
    let err = cmd.exec();
    eprintln!("vibe: cannot run {}: {err}", engine.display());
    NOT_INSTALLED
}

/// Without `exec`: relay the exit code; a child that ended without one is reported as 1.
#[cfg(not(unix))]
fn run(cmd: &mut Command, engine: &Path) -> u8 {
    match cmd.status() {
        Ok(status) => status
            .code()
            .and_then(|c| u8::try_from(c).ok())
            .unwrap_or(NOT_INSTALLED),
        Err(err) => {
            eprintln!("vibe: cannot run {}: {err}", engine.display());
            NOT_INSTALLED
        }
    }
}
