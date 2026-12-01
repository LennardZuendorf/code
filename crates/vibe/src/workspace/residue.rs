//! What counts as spec residue (design §5.8): spec content that a git merge will not carry.
//!
//! Residue is
//! - (a) every file under the workspace's `spec/` folder, which lives outside every repository,
//!   except a zero-length `.gitkeep` (the seed that keeps an empty folder), and
//! - (b) every uncommitted file (untracked or modified, as `git status` reports it) or
//!   git-ignored file that still exists in a repository worktree and belongs to the task: under
//!   `docs/spec/features/<id>/`, or whose first path component below `docs/superpowers/specs/`
//!   or `docs/superpowers/plans/` contains the id. Ignored files count because git will not
//!   carry them either.
//!
//! A committed file is never residue. Symlinks count as files and are never followed.
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::git;
use super::registry::Repo;

/// Whether `rel` (relative to a worktree) lies in a spec area at all.
pub fn is_spec_path(rel: &str) -> bool {
    rel.starts_with("docs/spec/") || rel.starts_with("docs/superpowers/")
}

/// Whether `rel` (relative to a worktree) is spec content of task `id` (rule (b)).
pub fn is_task_spec(rel: &str, id: &str) -> bool {
    if rel
        .strip_prefix("docs/spec/features/")
        .and_then(|rest| rest.strip_prefix(id))
        .is_some_and(|rest| rest.starts_with('/'))
    {
        return true;
    }
    ["docs/superpowers/specs/", "docs/superpowers/plans/"]
        .iter()
        .filter_map(|prefix| rel.strip_prefix(prefix))
        .any(|rest| {
            rest.split('/')
                .next()
                .is_some_and(|first| first.contains(id))
        })
}

/// Whether the path exists, without following a final symlink.
pub fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

/// The residue files under the workspace's `spec/` folder (rule (a)), sorted.
pub fn workspace_files(spec_dir: &Path) -> Result<Vec<PathBuf>, String> {
    match fs::symlink_metadata(spec_dir) {
        Ok(meta) if meta.is_dir() => {}
        Ok(_) => {
            return Err(format!(
                "{}: the workspace spec is not a plain folder",
                spec_dir.display()
            ));
        }
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", spec_dir.display())),
    }
    let mut out = Vec::new();
    walk(spec_dir, &mut out)?;
    out.sort();
    Ok(out)
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for item in entries {
        let item = item.map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = item.path();
        let meta = fs::symlink_metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if meta.is_dir() {
            walk(&path, out)?;
        } else if !(meta.is_file() && meta.len() == 0 && item.file_name() == ".gitkeep") {
            out.push(path);
        }
    }
    Ok(())
}

/// The residue paths (rule (b)) of one repository worktree, relative to it, sorted.
pub fn worktree_files(repo: &Repo, id: &str) -> Result<Vec<String>, String> {
    if !repo.path.is_dir() {
        return Ok(Vec::new());
    }
    let changes = git::changes(&repo.path).map_err(|e| format!("{}: {e}", repo.name))?;
    let ignored = git::ignored_spec(&repo.path).map_err(|e| format!("{}: {e}", repo.name))?;
    let mut out: Vec<String> = changes
        .into_iter()
        .map(|c| c.path)
        .chain(ignored)
        .filter(|rel| is_task_spec(rel, id))
        .filter(|rel| {
            fs::symlink_metadata(repo.path.join(rel))
                .is_ok_and(|m| m.is_file() || m.file_type().is_symlink())
        })
        .collect();
    out.sort();
    out.dedup();
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use vibe_core::testscratch::scratch;

    #[test]
    fn spec_paths_are_the_two_spec_areas() {
        assert!(is_spec_path("docs/spec/features/x/a.md"));
        assert!(is_spec_path("docs/superpowers/plans/p.md"));
        assert!(!is_spec_path("src/docs/spec/a.md"));
        assert!(!is_spec_path("README.md"));
    }

    #[test]
    fn task_spec_matches_features_dir_and_id_named_superpowers_files() {
        let id = "login-fix";
        assert!(is_task_spec("docs/spec/features/login-fix/spec.md", id));
        assert!(is_task_spec("docs/spec/features/login-fix/deep/a.md", id));
        assert!(!is_task_spec(
            "docs/spec/features/login-fix-two/spec.md",
            id
        ));
        assert!(!is_task_spec("docs/spec/features/other/spec.md", id));
        assert!(is_task_spec(
            "docs/superpowers/specs/2026-11-29-login-fix-design.md",
            id
        ));
        assert!(is_task_spec(
            "docs/superpowers/plans/2026-11-29-login-fix.md",
            id
        ));
        assert!(is_task_spec("docs/superpowers/plans/login-fix/part.md", id));
        assert!(!is_task_spec("docs/superpowers/plans/other.md", id));
        assert!(!is_task_spec("docs/superpowers/plans/sub/login-fix.md", id));
        assert!(!is_task_spec("src/login-fix.md", id));
    }

    #[test]
    fn workspace_files_skip_empty_gitkeep_only() {
        let dir = scratch("vibe", "residue-ws");
        let spec = dir.join("spec");
        fs::create_dir_all(spec.join("a/b")).unwrap();
        fs::write(spec.join("a/.gitkeep"), "").unwrap();
        fs::write(spec.join("a/b/.gitkeep"), "x").unwrap();
        fs::write(spec.join("a/note.md"), "n").unwrap();
        let files = workspace_files(&spec).unwrap();
        assert_eq!(
            files,
            vec![spec.join("a/b/.gitkeep"), spec.join("a/note.md")]
        );
        assert!(workspace_files(&dir.join("absent")).unwrap().is_empty());
    }
}
