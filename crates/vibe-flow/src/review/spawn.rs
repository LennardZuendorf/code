//! Bounded child processes: null stdin (or a caller-supplied text piped on a
//! separate thread), captured stdout and stderr, a hard
//! deadline that kills, and an environment built from an allowlist.
//!
//! The child never inherits the parent environment. Only `PATH`, `HOME`, the
//! caller's named auth variables and `VIBE_*` cross over, so a GitHub or cloud
//! token in the parent cannot reach an agent.
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// Names that never cross over, even when a caller lists them as auth.
const DENIED_PREFIXES: [&str; 2] = ["GITHUB_", "GH_"];
/// How long to wait for the pipes to drain after the child is gone.
const DRAIN_GRACE: Duration = Duration::from_millis(500);
const POLL: Duration = Duration::from_millis(10);

pub struct SpawnRequest {
    /// A bare name resolved against `PATH` from `parent_env`, or a path.
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    pub deadline: Duration,
    /// The parent's environment; only allowlisted entries reach the child.
    pub parent_env: Vec<(String, String)>,
    /// Extra variable names to pass through, such as a host's auth keys.
    pub auth_env: Vec<String>,
    /// Text piped to the child's stdin, then closed. `None` gives a null
    /// stdin; the parent's stdin is never inherited.
    pub stdin_text: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub stdout: String,
    pub stderr: String,
    /// The exit code; `None` when a signal ended the child.
    pub code: Option<i32>,
}

impl Answer {
    pub fn success(&self) -> bool {
        self.code == Some(0)
    }
}

#[derive(Debug)]
pub enum SpawnError {
    NotFound(String),
    Io(String),
    Timeout(Duration),
}

impl std::fmt::Display for SpawnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound(p) => write!(f, "{p}: not found on PATH"),
            Self::Io(m) => write!(f, "{m}"),
            Self::Timeout(d) => write!(f, "timed out after {}s", d.as_secs_f64()),
        }
    }
}

impl std::error::Error for SpawnError {}

fn allowed(name: &str, auth_env: &[String]) -> bool {
    if DENIED_PREFIXES.iter().any(|p| name.starts_with(p)) {
        return false;
    }
    name == "PATH"
        || name == "HOME"
        || name.starts_with("VIBE_")
        || auth_env.iter().any(|a| a == name)
}

/// The child's whole environment: the parent's entries that pass the allowlist.
pub fn scrubbed(parent: &[(String, String)], auth_env: &[String]) -> Vec<(String, String)> {
    parent
        .iter()
        .filter(|(k, _)| allowed(k, auth_env))
        .cloned()
        .collect()
}

fn is_executable(path: &Path) -> bool {
    path.metadata()
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// Resolve `program` against the `PATH` entry of `env`.
pub fn resolve_program(program: &str, env: &[(String, String)]) -> Option<PathBuf> {
    if program.contains('/') {
        let p = PathBuf::from(program);
        return is_executable(&p).then_some(p);
    }
    let path = env.iter().find(|(k, _)| k == "PATH").map(|(_, v)| v)?;
    path.split(':')
        .filter(|d| !d.is_empty())
        .map(|d| Path::new(d).join(program))
        .find(|c| is_executable(c))
}

type Pipe = (Arc<Mutex<Vec<u8>>>, JoinHandle<()>);

fn drain<R: Read + Send + 'static>(mut r: R) -> Pipe {
    let buf = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&buf);
    let handle = std::thread::spawn(move || {
        let mut chunk = [0u8; 8192];
        loop {
            match r.read(&mut chunk) {
                Ok(0) | Err(_) => break,
                Ok(n) => sink
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .extend_from_slice(&chunk[..n]),
            }
        }
    });
    (buf, handle)
}

fn collect(pipe: Option<&Pipe>) -> String {
    let Some((buf, handle)) = pipe else {
        return String::new();
    };
    let until = Instant::now() + DRAIN_GRACE;
    while !handle.is_finished() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(5));
    }
    let bytes = buf.lock().unwrap_or_else(|e| e.into_inner()).clone();
    String::from_utf8_lossy(&bytes).into_owned()
}

pub fn spawn(req: &SpawnRequest) -> Result<Answer, SpawnError> {
    let env = scrubbed(&req.parent_env, &req.auth_env);
    let program = resolve_program(&req.program, &env)
        .ok_or_else(|| SpawnError::NotFound(req.program.clone()))?;
    // ETXTBSY (os error 26): another thread's fork briefly holds a write handle
    // to a just-written binary. It clears within milliseconds; retry a bounded
    // number of times instead of failing the stage.
    let mut attempt = 0u64;
    let mut child = loop {
        let spawned = Command::new(&program)
            .args(&req.args)
            .current_dir(&req.cwd)
            .env_clear()
            .envs(env.clone())
            .stdin(if req.stdin_text.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn();
        match spawned {
            Err(e) if e.raw_os_error() == Some(26) && attempt < 8 => {
                attempt += 1;
                std::thread::sleep(Duration::from_millis(10 * attempt));
            }
            other => {
                break other.map_err(|e| SpawnError::Io(format!("{}: {e}", program.display())))?;
            }
        }
    };
    // Written off-thread: a child that never reads stdin must not block us.
    // A broken pipe (child exited or closed stdin) is not an error.
    if let (Some(text), Some(mut pipe)) = (req.stdin_text.clone(), child.stdin.take()) {
        std::thread::spawn(move || {
            let _ = pipe.write_all(text.as_bytes());
        });
    }
    let out = child.stdout.take().map(drain);
    let err = child.stderr.take().map(drain);
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < req.deadline => std::thread::sleep(POLL),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(SpawnError::Timeout(req.deadline));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(SpawnError::Io(e.to_string()));
            }
        }
    };
    Ok(Answer {
        stdout: collect(out.as_ref()),
        stderr: collect(err.as_ref()),
        code: status.code(),
    })
}
