//! `vibe config doctor`: harness CLIs, store, state, lock and recorded hook binaries.
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use vibe_core::dirs::Env;
use vibe_core::lock::STALE;

use super::common;
use crate::paths::Paths;
use crate::workspace::git;
use crate::{state, store};

/// Looks `name` up in the directories of `path_var`.
pub fn find_on_path(name: &str, path_var: Option<&str>) -> Option<PathBuf> {
    let dirs = std::env::split_paths(path_var?).collect::<Vec<_>>();
    let exts: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    dirs.iter()
        .filter(|d| !d.as_os_str().is_empty())
        .flat_map(|d| exts.iter().map(move |e| d.join(format!("{name}{e}"))))
        .find(|p| is_executable(p))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// The program path of a recorded hook command: the quoted first token.
fn hook_binary(command: &str) -> Option<&str> {
    let rest = command.strip_prefix('"')?;
    rest.split_once('"').map(|(bin, _)| bin)
}

fn lock_line(path: &Path) -> String {
    let Ok(meta) = fs::metadata(path) else {
        return "lock free".to_string();
    };
    let age = meta
        .modified()
        .ok()
        .and_then(|m| SystemTime::now().duration_since(m).ok());
    if age.is_some_and(|a| a > STALE) {
        return format!(
            "lock old; owner liveness unverified: {}; verify the holder stopped before removing this file, then retry",
            path.display()
        );
    }
    let pid = fs::read_to_string(path).unwrap_or_default();
    format!(
        "lock held by {}",
        pid.trim().split(':').next().unwrap_or_default()
    )
}

/// An age as `45s`, `7m` or `3h`; the unit is the largest that fits whole.
fn age_text(age: std::time::Duration) -> String {
    let secs = age.as_secs();
    match secs {
        0..=119 => format!("{secs}s"),
        120..=7199 => format!("{}m", secs / 60),
        _ => format!("{}h", secs / 3600),
    }
}

/// One line per lock file `vibe task` left in the store (`workspaces.lock` and
/// `workspace-<id>.lock`), sorted by name; none when there are none. A run that was killed
/// leaves its lock behind and every later `task start|remove|archive` of that workspace waits
/// on it, so doctor names the file and how old it is. Liveness of the holder cannot be proved
/// from here, so an old lock says to verify before removing it, as [`lock_line`] does.
fn workspace_lock_lines(store: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(store) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n == "workspaces.lock" || (n.starts_with("workspace-") && n.ends_with(".lock")))
        .collect();
    names.sort();
    names
        .into_iter()
        .filter_map(|name| {
            let path = store.join(&name);
            let meta = fs::symlink_metadata(&path).ok().filter(|m| m.is_file())?;
            let age = meta
                .modified()
                .ok()
                .and_then(|m| SystemTime::now().duration_since(m).ok())
                .unwrap_or_default();
            let pid = fs::read_to_string(&path).unwrap_or_default();
            let pid = pid.trim().split(':').next().unwrap_or_default().to_string();
            let shown = format!("workspace lock {} (age {})", path.display(), age_text(age));
            Some(if age > STALE {
                format!(
                    "{shown} old; held by {pid}; owner liveness unverified; verify the holder stopped before removing this file, then retry"
                )
            } else {
                format!("{shown} held by {pid}")
            })
        })
        .collect()
}

/// The git work-tree root of `dir`, canonical; `None` when `dir` is not inside a work tree.
fn worktree_root(dir: &Path) -> Option<PathBuf> {
    let top = git::toplevel(dir).ok()?;
    fs::canonicalize(&top).ok().or(Some(top))
}

/// Prints one `problem:` line for each of `CLAUDE_PROJECT_DIR` and `VIBE_ROOT` that points into a
/// different git work tree than `cwd`'s, and returns how many it printed. Silent when the
/// variable is unset or empty, when `cwd` is not in git, and when the target is not in git
/// either (a task-workspace root is such a folder and is the intended flow root).
fn misrouted_context(env: &Env, cwd: &Path, out: &mut dyn Write) -> usize {
    let Some(here) = worktree_root(cwd) else {
        return 0;
    };
    let mut problems = 0;
    for key in ["CLAUDE_PROJECT_DIR", "VIBE_ROOT"] {
        let Some(target) = env.var(key).filter(|v| !v.is_empty()) else {
            continue;
        };
        let Some(there) = worktree_root(Path::new(target)) else {
            continue;
        };
        if there != here {
            problems += 1;
            let _ = writeln!(
                out,
                "problem: {key}={target} is a different worktree than {} \u{2014} flow state will be read from {target}",
                here.display()
            );
        }
    }
    problems
}

/// Runs `vibe config doctor` against `env` and the work tree of `cwd`. Exit 1 when a `problem` line is printed.
pub fn doctor(
    paths: &Paths,
    env: &Env,
    cwd: &Path,
    out: &mut dyn Write,
    _err: &mut dyn Write,
) -> u8 {
    let path_var = env.var("PATH");
    for name in ["claude", "codex", "opencode", "droid", "vibe-spec"] {
        match find_on_path(name, path_var) {
            Some(p) => {
                let _ = writeln!(out, "found {name} {}", p.display());
            }
            None => {
                let _ = writeln!(out, "missing {name}");
            }
        }
    }
    let mut problems = 0;
    match store::load(paths) {
        Ok(_) => {
            let _ = writeln!(out, "store ok");
        }
        Err(e) => {
            problems += 1;
            let _ = writeln!(out, "problem store: {}", common::one_line(&e));
        }
    }
    match state::load(paths) {
        Ok(s) => {
            let _ = writeln!(out, "state ok");
            for (id, cmd) in &s.owned.hooks {
                if hook_binary(cmd).is_some_and(|b| !Path::new(b).exists()) {
                    problems += 1;
                    let _ = writeln!(
                        out,
                        "problem {id}: hook binary missing \u{2014} run `vibe config install`"
                    );
                }
            }
        }
        Err(e) => {
            problems += 1;
            let _ = writeln!(out, "problem state: {}", common::one_line(&e));
        }
    }
    problems += misrouted_context(env, cwd, out);
    let _ = writeln!(out, "{}", lock_line(&paths.lock_file()));
    for line in workspace_lock_lines(&paths.store) {
        let _ = writeln!(out, "{line}");
    }
    u8::from(problems > 0)
}
