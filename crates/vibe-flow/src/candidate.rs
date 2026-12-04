//! Content identity for tracked and untracked candidate bytes. Records remain untrusted claims.
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// Git object digest of a length-framed snapshot, without creating an object or commit.
pub fn digest(root: &Path, bytes: &[u8]) -> Result<String, String> {
    let mut child = Command::new("git")
        .current_dir(root)
        .args(["hash-object", "--stdin"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    child
        .stdin
        .take()
        .ok_or("digest stdin unavailable")?
        .write_all(bytes)
        .map_err(|e| e.to_string())?;
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err("git candidate digest failed".into());
    }
    let hash = String::from_utf8(output.stdout).map_err(|e| e.to_string())?;
    let hash = hash.trim();
    if !matches!(hash.len(), 40 | 64) || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("invalid candidate digest output".into());
    }
    Ok(format!("git-object:{hash}"))
}
fn frame(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u64).to_be_bytes());
    out.extend_from_slice(bytes);
}
#[cfg(unix)]
fn path(bytes: &[u8]) -> Result<PathBuf, String> {
    use std::os::unix::ffi::OsStrExt;
    Ok(PathBuf::from(std::ffi::OsStr::from_bytes(bytes)))
}
#[cfg(not(unix))]
fn path(bytes: &[u8]) -> Result<PathBuf, String> {
    String::from_utf8(bytes.to_vec())
        .map(PathBuf::from)
        .map_err(|e| e.to_string())
}
const ALL: &[&str] = &["ls-files", "--cached", "--others", "-z"];
const NOT_IGNORED: &[&str] = &[
    "ls-files",
    "--cached",
    "--others",
    "--exclude-standard",
    "-z",
];
/// Include tracked deletions, file modes, symlink targets and every untracked path, including ignored paths.
/// Only the declared `.vibe/run/flow` and Cargo `target` output trees, and nested Git repositories, are excluded.
pub fn snapshot(root: &Path) -> Result<String, String> {
    snapshot_listing(root, ALL)
}
/// The same identity as [`snapshot`] over tracked and untracked files that Git does not ignore.
/// A scratch copy never holds ignored files, so this is the digest it can reproduce.
pub fn snapshot_tracked_untracked(root: &Path) -> Result<String, String> {
    snapshot_listing(root, NOT_IGNORED)
}
/// Untracked or ignored directories that are Git repositories or worktrees, which the digest skips.
/// Paths are relative to `root`, without a trailing slash, sorted.
pub fn nested_repositories(root: &Path) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for name in listing(root, ALL)? {
        let rel = path(&name)?;
        if excluded(&rel) || rel.is_absolute() || !is_nested_repository(root, &name) {
            continue;
        }
        out.push(
            String::from_utf8_lossy(&name)
                .trim_end_matches('/')
                .to_string(),
        );
    }
    Ok(out)
}
/// An untracked or ignored listing entry (`dir/`) whose directory holds its own `.git` file or directory.
/// A tracked gitlink is listed without the slash and stays an unsupported entry.
pub(crate) fn is_nested_repository(root: &Path, name: &[u8]) -> bool {
    if name.last() != Some(&b'/') {
        return false;
    }
    let Ok(rel) = path(name) else {
        return false;
    };
    let dir = root.join(&rel);
    fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir())
        && fs::symlink_metadata(dir.join(".git")).is_ok()
}
fn excluded(rel: &Path) -> bool {
    rel.starts_with(".vibe/run/flow") || rel.starts_with("target")
}
fn listing(root: &Path, listing: &[&str]) -> Result<Vec<Vec<u8>>, String> {
    let top = Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .map_err(|e| e.to_string())?;
    if !top.status.success() {
        return Err("candidate requires a Git worktree".into());
    }
    let top = String::from_utf8(top.stdout).map_err(|e| e.to_string())?;
    if fs::canonicalize(top.trim()).map_err(|e| e.to_string())?
        != fs::canonicalize(root).map_err(|e| e.to_string())?
    {
        return Err("candidate root must be worktree root".into());
    }
    let output = Command::new("git")
        .current_dir(root)
        .args(listing)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err("cannot enumerate candidate files".into());
    }
    let mut names: Vec<Vec<u8>> = output
        .stdout
        .split(|b| *b == 0)
        .filter(|p| !p.is_empty())
        .map(<[u8]>::to_vec)
        .collect();
    names.sort_unstable();
    names.dedup();
    Ok(names)
}
fn snapshot_listing(root: &Path, args: &[&str]) -> Result<String, String> {
    let names = listing(root, args)?;
    let mut bytes = b"flow-candidate-v1\0".to_vec();
    for name in &names {
        let rel = path(name)?;
        if excluded(&rel) {
            continue;
        }
        if rel.is_absolute()
            || rel
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err("unsafe candidate path".into());
        }
        if is_nested_repository(root, name) {
            continue;
        }
        let full = root.join(&rel);
        frame(&mut bytes, name);
        // Do not traverse a symlinked directory or read outside the worktree.
        for parent in rel
            .ancestors()
            .skip(1)
            .filter(|p| !p.as_os_str().is_empty())
        {
            match fs::symlink_metadata(root.join(parent)) {
                Ok(m) if !m.is_dir() => return Err("candidate ancestor is not a directory".into()),
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
                _ => {}
            }
        }
        let meta = match fs::symlink_metadata(&full) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                frame(&mut bytes, b"deleted");
                continue;
            }
            Err(e) => return Err(e.to_string()),
        };
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            frame(
                &mut bytes,
                &(meta.permissions().mode() & 0o777).to_be_bytes(),
            );
        }
        if meta.file_type().is_symlink() {
            frame(&mut bytes, b"symlink");
            let target = fs::read_link(&full).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::ffi::OsStrExt;
                frame(&mut bytes, target.as_os_str().as_bytes());
            }
            #[cfg(not(unix))]
            frame(&mut bytes, target.to_string_lossy().as_bytes());
        } else if meta.is_file() {
            frame(&mut bytes, b"file");
            frame(&mut bytes, &fs::read(&full).map_err(|e| e.to_string())?);
        } else {
            return Err(format!("unsupported candidate entry {}", rel.display()));
        }
    }
    digest(root, &bytes)
}
