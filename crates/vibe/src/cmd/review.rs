//! `vibe review`: forwards the whole tail to `vibe-flow review`.
//!
//! `vibe` has no Cargo edge to `vibe-flow`; the engine is a separate binary.
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::{MULTICALL_MARKER, MULTICALL_PROBE};

const ENGINE: &str = "vibe-flow";
/// Distinguishes concurrent probes in one process so their answer files cannot collide.
static PROBE_SEQ: AtomicU64 = AtomicU64::new(0);
/// A sibling engine that can be run to identify itself gets this long, no longer: a candidate
/// that hangs must not hang the gate that decides whether code passes.
const PROBE_TIMEOUT: Duration = Duration::from_secs(2);
/// Named remedy, not just the symptom: npm `vibe-flow` is a different, unrelated package.
const MISSING: &str = "vibe: vibe-flow is not installed; install it from a vibe release (or run `vibe install`), never from npm";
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
/// Identity is decided from the file, not by running it. A candidate that *is* this executable —
/// the same file, which covers the symlink and hardlink aliases `install.sh` creates, or a
/// byte-identical copy, which covers its copy fallback — is ours. Anything else on `PATH` is a
/// stranger until it proves otherwise, and proving it by execution is exactly what a stranger
/// must not get: it is refused with no process.
///
/// The multicall probe survives only for a sibling in the install's own directory (`may_probe`):
/// a legitimately different build of ours answers there, and a candidate that hangs is refused
/// once [`PROBE_TIMEOUT`] passes instead of hanging the gate. A PATH entry is never run, because
/// writing to the install directory already means replacing `vibe` itself — probing a stranger
/// from `PATH` adds exposure without adding trust.
fn identifies_as_ours(path: &Path, may_probe: bool) -> bool {
    if same_file(path) || identical_bytes(path) {
        return true;
    }
    may_probe && probe_within(path, PROBE_TIMEOUT)
}

/// `path` is the running executable, reached through a symlink or a hardlink (or literally).
#[cfg(unix)]
fn same_file(path: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(ours) = std::env::current_exe().and_then(std::fs::metadata) else {
        return false;
    };
    let Ok(theirs) = std::fs::metadata(path) else {
        return false;
    };
    theirs.is_file() && ours.dev() == theirs.dev() && ours.ino() == theirs.ino()
}

#[cfg(not(unix))]
fn same_file(path: &Path) -> bool {
    let Ok(ours) = std::env::current_exe().and_then(|exe| exe.canonicalize()) else {
        return false;
    };
    path.canonicalize().is_ok_and(|theirs| theirs == ours)
}

/// `path` is a byte-for-byte copy of the running executable — what `install.sh` produces when it
/// cannot link. Size first, so a candidate of another length costs one `stat`.
fn identical_bytes(path: &Path) -> bool {
    let Ok(ours_path) = std::env::current_exe() else {
        return false;
    };
    let (Ok(ours_meta), Ok(theirs_meta)) = (std::fs::metadata(&ours_path), std::fs::metadata(path))
    else {
        return false;
    };
    if ours_meta.len() == 0 || ours_meta.len() != theirs_meta.len() {
        return false;
    }
    let (Ok(ours), Ok(theirs)) = (File::open(&ours_path), File::open(path)) else {
        return false;
    };
    let (mut ours, mut theirs) = (ours, theirs);
    let (mut left, mut right) = ([0u8; 64 * 1024], [0u8; 64 * 1024]);
    loop {
        let read = match ours.read(&mut left) {
            Ok(0) => return true,
            Ok(read) => read,
            Err(_) => return false,
        };
        if theirs.read_exact(&mut right[..read]).is_err() || left[..read] != right[..read] {
            return false;
        }
    }
}

/// Runs the candidate's multicall probe under a deadline; a candidate that does not answer in
/// time is killed and refused, so a hung engine cannot hang `vibe review`.
///
/// The answer is collected through a **file**, not a pipe: a candidate can fork a child that
/// keeps an inherited pipe open and exit, which would leave a pipe read blocked forever — the
/// deadline on the child says nothing about a descendant holding its stdout. A file can always
/// be read, and the read is capped, so neither a held-open handle nor a chatty candidate can
/// block this gate.
fn probe_within(path: &Path, timeout: Duration) -> bool {
    let answer = std::env::temp_dir().join(format!(
        "vibe-probe-{}-{}",
        std::process::id(),
        PROBE_SEQ.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_file(&answer);
    let Ok(sink) = File::create(&answer) else {
        return false;
    };
    let Ok(mut child) = Command::new(path)
        .arg(MULTICALL_PROBE)
        .stdin(Stdio::null())
        .stdout(Stdio::from(sink))
        .stderr(Stdio::null())
        .spawn()
    else {
        let _ = std::fs::remove_file(&answer);
        return false;
    };
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let answered = status.success() && first_line_is_marker(&answer);
                let _ = std::fs::remove_file(&answer);
                return answered;
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&answer);
                return false;
            }
        }
    }
}

/// The probe's whole contract is one marked line, so a bounded read is enough to judge it.
fn first_line_is_marker(answer: &Path) -> bool {
    let Ok(mut sink) = File::open(answer) else {
        return false;
    };
    let mut buf = [0u8; 4096];
    let Ok(read) = sink.read(&mut buf) else {
        return false;
    };
    String::from_utf8_lossy(&buf[..read])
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
///
/// Only the sibling directory is probed: it is the install's own, and writing there already
/// means replacing `vibe`. A `PATH` entry is decided by file identity alone, so a stranger is
/// refused without ever being executed.
pub fn resolve(exe_dir: Option<&Path>, path_var: Option<&OsStr>) -> Engine {
    let mut dirs: Vec<(PathBuf, bool)> = exe_dir
        .map(|dir| (dir.to_path_buf(), true))
        .into_iter()
        .collect();
    if let Some(p) = path_var {
        dirs.extend(
            std::env::split_paths(p)
                .filter(|d| !d.as_os_str().is_empty())
                .map(|d| (d, false)),
        );
    }
    let mut refused = None;
    for (dir, may_probe) in dirs {
        let Some(path) = candidate(&dir) else {
            continue;
        };
        if identifies_as_ours(&path, may_probe) {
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
                "vibe: refusing {}: it is not the engine this vibe ships; \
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
