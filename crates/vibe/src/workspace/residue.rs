//! What counts as spec residue (design §5.8): spec content that a git merge will not carry.
//!
//! Residue is
//! - (a) every file under the workspace's `spec/` folder, which lives outside every repository,
//!   except a zero-length `.gitkeep` (the seed that keeps an empty folder), and
//! - (b) every uncommitted file (untracked or modified, as `git status` reports it) or
//!   git-ignored file that still exists in a repository worktree and belongs to the task: under
//!   `<spec root>/features/<id>/`, or whose first path component below `docs/superpowers/specs/`
//!   or `docs/superpowers/plans/` contains the id. Ignored files count because git will not
//!   carry them either.
//!
//! The spec root is resolved by the one resolver ([`vibe_spec::discover_root`]), never by a
//! literal: `archive` checked only `docs/spec/` and dropped a repo's uncommitted task spec on
//! the legacy `.spec/` layout — issue #167. <!-- literal -->
//!
//! A committed file is never residue. Symlinks count as files and are never followed.
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::git;
use super::registry::Repo;

/// The worktree-relative spec root as `vibe-spec` discovers it — `docs/spec`, the legacy
/// `.spec/`, or the `.vibe/spec.json` `root` — `/`-joined; `None` when the repo has no spec // literal
/// root or it lies outside this worktree. A broken `.vibe/spec.json` is an error, never a
/// silent "no spec root": guessing is how residue went missing.
pub fn spec_root(worktree: &Path) -> Result<Option<String>, String> {
    let root = match vibe_spec::discover_root(worktree, None, None) {
        Ok(root) => root,
        Err(vibe_spec::RootMiss::NotFound) => return Ok(None),
        Err(miss) => return Err(miss.message()),
    };
    let Ok(rel) = root.dir.strip_prefix(worktree) else {
        return Ok(None);
    };
    let mut parts = Vec::new();
    for part in rel.components() {
        match part {
            std::path::Component::Normal(part) => {
                parts.push(part.to_string_lossy().into_owned());
            }
            // `..`, `.` or a root: the spec root lies outside this worktree, so nothing in
            // the worktree is this repo's spec.
            _ => return Ok(None),
        }
    }
    Ok((!parts.is_empty()).then(|| parts.join("/")))
}

/// Whether `rel` (relative to a worktree) lies in a spec area at all.
pub fn is_spec_path(rel: &str, root: Option<&str>) -> bool {
    root.is_some_and(|root| under(rel, root)) || rel.starts_with("docs/superpowers/")
}

/// Whether `rel` is `area` itself or lies below it.
fn under(rel: &str, area: &str) -> bool {
    rel.strip_prefix(area)
        .is_some_and(|rest| rest.starts_with('/'))
}

/// Whether `rel` (relative to a worktree) is spec content of task `id` (rule (b)).
pub fn is_task_spec(rel: &str, id: &str, root: Option<&str>) -> bool {
    if root.is_some_and(|root| {
        under(rel, root)
            && rel
                .strip_prefix(root)
                .and_then(|rest| rest.strip_prefix("/features/"))
                .and_then(|rest| rest.strip_prefix(id))
                .is_some_and(|rest| rest.starts_with('/'))
    }) {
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
    let root = spec_root(&repo.path)?;
    let changes = git::changes(&repo.path).map_err(|e| format!("{}: {e}", repo.name))?;
    let ignored = git::ignored_spec(&repo.path, root.as_deref())
        .map_err(|e| format!("{}: {e}", repo.name))?;
    let mut out: Vec<String> = changes
        .into_iter()
        .map(|c| c.path)
        .chain(ignored)
        .filter(|rel| is_task_spec(rel, id, root.as_deref()))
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

    /// The legacy root name, spelled once: the zero-literal sweep needs it tagged.
    const LEGACY_ROOT: &str = ".spec"; // literal

    #[test]
    fn spec_paths_are_the_spec_root_and_the_superpowers_areas() {
        let legacy_task = format!("{LEGACY_ROOT}/features/x/a.md");
        assert!(is_spec_path("docs/spec/features/x/a.md", Some("docs/spec")));
        assert!(is_spec_path(&legacy_task, Some(LEGACY_ROOT)));
        assert!(is_spec_path("docs/superpowers/plans/p.md", None));
        assert!(!is_spec_path("docs/spec/features/x/a.md", None));
        assert!(!is_spec_path("src/docs/spec/a.md", Some("docs/spec")));
        assert!(!is_spec_path("spec/features/x/a.md", Some("docs/spec")));
        assert!(!is_spec_path("README.md", Some("docs/spec")));
    }

    #[test]
    fn task_spec_matches_features_dir_and_id_named_superpowers_files() {
        let id = "login-fix";
        let root = Some("docs/spec");
        assert!(is_task_spec(
            "docs/spec/features/login-fix/spec.md",
            id,
            root
        ));
        assert!(is_task_spec(
            "docs/spec/features/login-fix/deep/a.md",
            id,
            root
        ));
        assert!(!is_task_spec(
            "docs/spec/features/login-fix-two/spec.md",
            id,
            root
        ));
        assert!(!is_task_spec("docs/spec/features/other/spec.md", id, root));
        let legacy_task = format!("{LEGACY_ROOT}/features/login-fix/spec.md");
        assert!(is_task_spec(&legacy_task, id, Some(LEGACY_ROOT)));
        assert!(!is_task_spec(&legacy_task, id, root));
        assert!(is_task_spec(
            "docs/superpowers/specs/2026-11-29-login-fix-design.md",
            id,
            root
        ));
        assert!(is_task_spec(
            "docs/superpowers/plans/2026-11-29-login-fix.md",
            id,
            root
        ));
        assert!(is_task_spec(
            "docs/superpowers/plans/login-fix/part.md",
            id,
            root
        ));
        assert!(!is_task_spec("docs/superpowers/plans/other.md", id, root));
        assert!(!is_task_spec(
            "docs/superpowers/plans/sub/login-fix.md",
            id,
            root
        ));
        assert!(!is_task_spec("src/login-fix.md", id, root));
    }

    /// Five layouts, one resolver: every one of them must name the root its own tasks live in,
    /// so residue cannot be defined twice and disagree.
    #[test]
    fn every_spec_root_layout_resolves_and_its_task_features_are_residue() {
        for (name, config, spec_dir) in [
            ("docs-spec", None, "docs/spec"),
            ("dot-spec", None, LEGACY_ROOT),
            ("configured", Some("spec"), "spec"),
        ] {
            let dir = scratch("vibe", &format!("residue-root-{name}"));
            fs::create_dir_all(dir.join(".git")).unwrap();
            fs::create_dir_all(dir.join(spec_dir).join("features/login-fix")).unwrap();
            if let Some(root) = config {
                fs::create_dir_all(dir.join(".vibe")).unwrap();
                fs::write(
                    dir.join(".vibe/spec.json"),
                    format!("{{\"root\":\"{root}\"}}\n"),
                )
                .unwrap();
            }
            let root = spec_root(&dir).unwrap();
            assert_eq!(root.as_deref(), Some(spec_dir), "{name}");
            let rel = format!("{spec_dir}/features/login-fix/spec.md");
            assert!(
                is_task_spec(&rel, "login-fix", root.as_deref()),
                "{name}: {rel}"
            );
            assert!(
                is_spec_path(&rel, root.as_deref()),
                "{name}: {rel} is a spec path"
            );
        }
    }

    #[test]
    fn a_spec_root_outside_the_worktree_is_not_a_worktree_area() {
        let dir = scratch("vibe", "residue-root-outside");
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::create_dir_all(dir.join(".vibe")).unwrap();
        let shared = dir.parent().unwrap().join("shared/spec");
        fs::create_dir_all(&shared).unwrap();
        fs::write(
            dir.join(".vibe/spec.json"),
            "{\"root\":\"../shared/spec\"}\n",
        )
        .unwrap();
        assert_eq!(spec_root(&dir).unwrap(), None);
    }

    #[test]
    fn a_broken_spec_config_is_an_error_not_no_root() {
        let dir = scratch("vibe", "residue-root-broken");
        fs::create_dir_all(dir.join(".git")).unwrap();
        fs::create_dir_all(dir.join(".vibe")).unwrap();
        fs::write(dir.join(".vibe/spec.json"), "{\"root\":\n").unwrap();
        let err = spec_root(&dir).unwrap_err();
        assert!(err.contains(".vibe/spec.json"), "{err}");
        assert!(err.contains("not JSON"), "{err}");
    }

    #[test]
    fn a_missing_spec_root_is_not_a_broken_one() {
        let dir = scratch("vibe", "residue-root-none");
        fs::create_dir_all(dir.join(".git")).unwrap();
        assert_eq!(spec_root(&dir).unwrap(), None);
        assert!(!is_spec_path("docs/spec/features/x/a.md", None));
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
