//! `vibe review`: forwards the whole tail to `vibe-flow review`.
//!
//! `vibe` has no Cargo edge to `vibe-flow`; the engine is a separate binary.
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::{MULTICALL_MARKER, MULTICALL_PROBE};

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

/// Answers whether `path` is our own multicall binary under another name.
///
/// A foreign `vibe-flow` from a package registry exits successfully too, so the exit status
/// alone proves nothing: only the marker prefix does. The version is deliberately not
/// compared — a different build of ours must still be accepted.
fn identifies_as_ours(path: &Path) -> bool {
    let Ok(probe) = Command::new(path)
        .arg(MULTICALL_PROBE)
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return false;
    };
    probe.status.success()
        && String::from_utf8_lossy(&probe.stdout)
            .lines()
            .next()
            .is_some_and(|line| line.trim().starts_with(MULTICALL_MARKER))
}

/// What resolution found: a genuine engine, nothing at all, or a candidate that failed the
/// probe. `Missing` and `Refused` are different problems and get different messages.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Engine {
    Found(PathBuf),
    Missing,
    Refused(PathBuf),
}

/// A sibling of the running executable wins over `PATH`: installed binaries ship side by side.
/// A candidate that cannot identify itself is never accepted; resolution continues past it.
pub fn resolve(exe_dir: Option<&Path>, path_var: Option<&OsStr>) -> Engine {
    let mut dirs: Vec<PathBuf> = exe_dir.map(Path::to_path_buf).into_iter().collect();
    if let Some(p) = path_var {
        dirs.extend(std::env::split_paths(p).filter(|d| !d.as_os_str().is_empty()));
    }
    let mut refused = None;
    for dir in dirs {
        let Some(path) = candidate(&dir) else {
            continue;
        };
        if identifies_as_ours(&path) {
            return Engine::Found(path);
        }
        refused.get_or_insert(path);
    }
    match refused {
        Some(path) => Engine::Refused(path),
        None => Engine::Missing,
    }
}

pub fn review(args: &[OsString]) -> u8 {
    let exe = std::env::current_exe().ok();
    let exe_dir = exe.as_deref().and_then(Path::parent);
    match resolve(exe_dir, std::env::var_os("PATH").as_deref()) {
        Engine::Found(engine) => {
            let mut cmd = Command::new(&engine);
            cmd.arg("review").args(args);
            run(&mut cmd, &engine)
        }
        Engine::Missing => {
            eprintln!("{MISSING}");
            NOT_INSTALLED
        }
        Engine::Refused(path) => {
            eprintln!(
                "vibe: refusing {}: it does not answer the vibe multicall probe; \
                 install vibe-flow from a vibe release, not from npm",
                path.display()
            );
            NOT_INSTALLED
        }
    }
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
