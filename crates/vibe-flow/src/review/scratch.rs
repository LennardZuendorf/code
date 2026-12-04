//! The scratch copy a review agent works in: `git worktree add --detach` at HEAD
//! plus an overlay of the live tree's modified and untracked, non-ignored files.
//!
//! It lives under the vibe state directory, never inside the builder's tree, and
//! is only handed out after its tracked-and-untracked digest equals the live one.
use crate::candidate::{is_nested_repository, snapshot_tracked_untracked};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use vibe_core::dirs::{Env, Kind};

/// A scratch worktree. Dropping it removes the worktree and its directory.
#[derive(Debug)]
pub struct Scratch {
    root: PathBuf,
    path: PathBuf,
    run_dir: PathBuf,
    ignored: Vec<String>,
}

fn git(root: &Path, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("git: {e}"))?;
    if !out.status.success() {
        return Err(format!(
            "git {}: {}",
            args.first().copied().unwrap_or(""),
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(out.stdout)
}

fn name_ok(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// FNV-1a over the canonical root: short, and stable across runs and toolchains.
fn repo_key(root: &Path) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in root.to_string_lossy().bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// The digest excludes these, and nested repositories; the scratch copy neither copies nor reports them.
fn excluded(rel: &Path) -> bool {
    rel.starts_with(".vibe/run/flow") || rel.starts_with("target")
}

fn split(bytes: &[u8]) -> Vec<String> {
    bytes
        .split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .map(|p| String::from_utf8_lossy(p).into_owned())
        .collect()
}

fn safe_rel(rel: &str) -> Result<(), String> {
    let p = Path::new(rel);
    if p.is_absolute()
        || p.components()
            .any(|c| !matches!(c, std::path::Component::Normal(_)))
    {
        return Err(format!("unsafe path {rel:?}"));
    }
    Ok(())
}

fn clear(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => fs::remove_dir_all(path).map_err(|e| e.to_string()),
        Ok(_) => fs::remove_file(path).map_err(|e| e.to_string()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}

fn copy_entry(from: &Path, to: &Path) -> Result<(), String> {
    clear(to)?;
    if let Some(parent) = to.parent() {
        // A parent that is a file in the checkout but a directory live.
        let mut p = parent;
        while !p.exists() {
            match p.parent() {
                Some(up) => p = up,
                None => break,
            }
        }
        if p.exists() && !p.is_dir() {
            clear(p)?;
        }
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let meta = fs::symlink_metadata(from).map_err(|e| e.to_string())?;
    if meta.file_type().is_symlink() {
        let target = fs::read_link(from).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        return std::os::unix::fs::symlink(target, to).map_err(|e| e.to_string());
        #[cfg(not(unix))]
        {
            let _ = target;
            return Err("symlinks are not supported here".to_string());
        }
    }
    if meta.is_file() {
        // `fs::copy` carries the permission bits the digest frames.
        fs::copy(from, to).map(|_| ()).map_err(|e| e.to_string())
    } else {
        Err(format!("unsupported entry {}", from.display()))
    }
}

impl Scratch {
    pub fn create(root: &Path, run_id: &str, role: &str, env: &Env) -> Result<Scratch, String> {
        create_with_overlay_filter(root, run_id, role, env, &|_| false)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Top-level ignored entries that exist live and were not copied.
    pub fn ignored_files_not_copied(&self) -> &[String] {
        &self.ignored
    }

    /// Removes the worktree and its directory. Safe to call more than once.
    pub fn remove(&mut self) {
        let path = self.path.display().to_string();
        let _ = git(&self.root, &["worktree", "remove", "--force", &path]);
        let _ = clear(&self.path);
        let _ = git(&self.root, &["worktree", "prune"]);
        let _ = fs::remove_dir(&self.run_dir);
    }

    fn fill(&mut self, root: &Path, skip: &dyn Fn(&str) -> bool) -> Result<(), String> {
        let changed = split(&git(
            root,
            &["diff", "HEAD", "--name-only", "--no-renames", "-z"],
        )?);
        let untracked = split(&git(
            root,
            &["ls-files", "--others", "--exclude-standard", "-z"],
        )?);
        let mut names: Vec<String> = changed.into_iter().chain(untracked).collect();
        names.sort_unstable();
        names.dedup();
        let mut writes = Vec::new();
        for name in &names {
            safe_rel(name)?;
            if excluded(Path::new(name)) || is_nested_repository(root, name.as_bytes()) {
                continue;
            }
            if fs::symlink_metadata(root.join(name)).is_err() {
                clear(&self.path.join(name))?;
            } else {
                writes.push(name);
            }
        }
        for name in writes {
            if skip(name) {
                continue;
            }
            copy_entry(&root.join(name), &self.path.join(name))?;
        }
        let ignored = split(&git(
            root,
            &[
                "ls-files",
                "--others",
                "--ignored",
                "--exclude-standard",
                "--directory",
                "-z",
            ],
        )?);
        self.ignored = ignored
            .into_iter()
            .filter(|f| !excluded(Path::new(f.trim_end_matches('/'))))
            .collect();
        self.ignored.sort_unstable();
        if snapshot_tracked_untracked(root)? != snapshot_tracked_untracked(&self.path)? {
            return Err("scratch not reproducible: the copy differs from the live tree".into());
        }
        Ok(())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        self.remove();
    }
}

/// Like [`Scratch::create`], but `skip` names live paths whose overlay is left out.
/// It exists so tests can plant a divergence the self-check must catch.
#[doc(hidden)]
pub fn create_with_overlay_filter(
    root: &Path,
    run_id: &str,
    role: &str,
    env: &Env,
    skip: &dyn Fn(&str) -> bool,
) -> Result<Scratch, String> {
    if !name_ok(run_id) {
        return Err(format!("run id {run_id:?} is not a safe name"));
    }
    if !name_ok(role) {
        return Err(format!("role {role:?} is not a safe name"));
    }
    let root = fs::canonicalize(root).map_err(|e| e.to_string())?;
    let state = env
        .app_dir("VIBE_STATE", Kind::State, "vibe")
        .map_err(|e| e.to_string())?;
    let run_dir = state.join("review").join(repo_key(&root)).join(run_id);
    let path = run_dir.join(role);
    if path.starts_with(&root) {
        return Err("scratch path must not be inside the repository".into());
    }
    if path.exists() {
        return Err(format!("scratch {} already exists", path.display()));
    }
    fs::create_dir_all(&run_dir).map_err(|e| e.to_string())?;
    let path_arg = path.display().to_string();
    git(&root, &["worktree", "add", "--detach", &path_arg, "HEAD"])?;
    let mut scratch = Scratch {
        root: root.clone(),
        path,
        run_dir,
        ignored: Vec::new(),
    };
    scratch.fill(&root, skip)?;
    Ok(scratch)
}
