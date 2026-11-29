//! `vibe task archive` (design §5.8): rescue spec residue, then remove the workspace.
//!
//! Residue is defined in [`residue`]. It moves to `<main checkout>/docs/spec/archive/<id>/`:
//! a worktree file keeps its path relative to the worktree, and the workspace's own spec
//! goes to the primary repository under `workspace-spec/`. [`remove::preflight`] runs first, so
//! a stray file, a symlinked repository folder, a bad registry entry or a mid-flow workspace
//! refuses before anything moves; so does a destination that already exists. After the move the command checks that no
//! residue is left and that every destination file exists, and fails loudly when not.
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use vibe_core::dirs::Env;
use vibe_core::exit;

use super::guard;
use super::id;
use super::layout::Layout;
use super::registry::{self, Entry, Repo};
use super::remove;
use super::residue;
use super::start::{lock_workspace, one_line};
use crate::paths::Paths;

/// One file to move.
struct Move {
    from: PathBuf,
    to: PathBuf,
}

/// Runs `vibe task archive <id>`; returns the exit code. Warnings go to `err`.
pub fn run(env: &Env, paths: &Paths, id: &str, out: &mut dyn Write, err: &mut dyn Write) -> u8 {
    if let Err(msg) = id::validate(id) {
        let _ = writeln!(err, "vibe: {}", one_line(&msg));
        return exit::USAGE;
    }
    let result = lock_workspace(paths, id).and_then(|_held| {
        registry::update(paths, |reg| {
            let entry = reg
                .find(id)
                .cloned()
                .ok_or_else(|| format!("no workspace {id:?}"))?;
            // Everything that can refuse runs before a single file moves.
            remove::preflight(env, &entry)?;
            archive(&entry, out)?;
            remove::execute(env, &entry, out, err)?;
            reg.workspaces.retain(|e| e.id != id);
            Ok(())
        })
    });
    guard::finish(result, err)
}

fn archive_dir(repo: &Repo, id: &str) -> PathBuf {
    repo.main_checkout.join("docs/spec/archive").join(id)
}

/// Moves the residue and checks the result; prints `archived N files`.
fn archive(entry: &Entry, out: &mut dyn Write) -> Result<(), String> {
    let moves = plan(entry)?;
    let before = moves.len();
    if before == 0 {
        let _ = writeln!(out, "archived 0 files");
        return Ok(());
    }

    // Refuse before changing anything.
    for m in &moves {
        if residue::exists(&m.to) {
            return Err(format!(
                "archive destination already exists: {} — nothing was moved",
                m.to.display()
            ));
        }
        if let Some(blocker) = blocking_ancestor(&m.to) {
            return Err(format!(
                "archive destination {} is blocked by {} — nothing was moved",
                m.to.display(),
                blocker.display()
            ));
        }
    }

    for m in &moves {
        move_file(&m.from, &m.to)?;
    }

    let layout = Layout {
        root: entry.root.clone(),
    };
    let mut after = residue::workspace_files(&layout.spec_dir())?.len();
    for repo in &entry.repos {
        after += residue::worktree_files(repo, &entry.id)?.len();
    }
    let moved = moves
        .iter()
        .filter(|m| {
            fs::symlink_metadata(&m.to).is_ok_and(|x| x.is_file() || x.file_type().is_symlink())
        })
        .count();
    if after != 0 || moved < before {
        return Err(format!(
            "archive check failed: {before} residue files before, {after} left, {moved} found at the destinations — the workspace was not removed"
        ));
    }

    let _ = writeln!(out, "archived {before} files");
    let mut dests: Vec<PathBuf> = entry
        .repos
        .iter()
        .map(|r| archive_dir(r, &entry.id))
        .filter(|d| d.is_dir())
        .collect();
    dests.dedup();
    for dest in dests {
        let _ = writeln!(out, "  -> {}", dest.display());
    }
    Ok(())
}

/// Every residue file with its destination.
fn plan(entry: &Entry) -> Result<Vec<Move>, String> {
    let layout = Layout {
        root: entry.root.clone(),
    };
    let mut moves = Vec::new();
    let spec_dir = layout.spec_dir();
    let spec_files = residue::workspace_files(&spec_dir)?;
    if !spec_files.is_empty() {
        let primary = entry.repos.first().ok_or_else(|| {
            format!(
                "{} has spec files but no repository to archive them into",
                entry.id
            )
        })?;
        let base = archive_dir(primary, &entry.id).join("workspace-spec");
        for from in spec_files {
            let rel = from
                .strip_prefix(&spec_dir)
                .map_err(|e| format!("{}: {e}", from.display()))?
                .to_path_buf();
            moves.push(Move {
                to: base.join(rel),
                from,
            });
        }
    }
    for repo in &entry.repos {
        let base = archive_dir(repo, &entry.id);
        for rel in residue::worktree_files(repo, &entry.id)? {
            moves.push(Move {
                from: repo.path.join(&rel),
                to: base.join(&rel),
            });
        }
    }
    Ok(moves)
}

/// The nearest existing ancestor of `path` when it is not a folder.
fn blocking_ancestor(path: &Path) -> Option<&Path> {
    path.ancestors()
        .skip(1)
        .find(|a| fs::symlink_metadata(a).is_ok())
        .filter(|a| !fs::metadata(a).is_ok_and(|m| m.is_dir()))
}

/// Moves one file; a rename across devices falls back to copy and delete.
fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    move_with(from, to, &|a, b| fs::rename(a, b), &|a, b| fs::copy(a, b))
}

/// [`move_file`] with its two file operations as seams, so the failure paths can be tested.
///
/// The copy goes to a temporary name in the destination folder and is renamed into place, so
/// a copy that fails half way never leaves a partial file at the destination (which would make
/// every retry refuse with "destination already exists"). The temporary file is removed on
/// every error, and the source is deleted only after the destination is complete.
fn move_with(
    from: &Path,
    to: &Path,
    rename: &dyn Fn(&Path, &Path) -> io::Result<()>,
    copy: &dyn Fn(&Path, &Path) -> io::Result<u64>,
) -> Result<(), String> {
    let parent = to
        .parent()
        .ok_or_else(|| format!("{}: has no parent folder", to.display()))?;
    fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    if rename(from, to).is_ok() {
        return Ok(());
    }
    let meta = fs::symlink_metadata(from).map_err(|e| format!("{}: {e}", from.display()))?;
    if !meta.is_file() {
        return Err(format!(
            "{}: cannot move a non-regular file to {}",
            from.display(),
            to.display()
        ));
    }
    let name = to
        .file_name()
        .ok_or_else(|| format!("{}: has no file name", to.display()))?
        .to_string_lossy();
    let temp = parent.join(format!(".{name}.vibe-archive-{}.tmp", std::process::id()));
    let staged = copy(from, &temp)
        .map_err(|e| format!("{} -> {}: {e}", from.display(), temp.display()))
        .and_then(|_| {
            rename(&temp, to).map_err(|e| format!("{} -> {}: {e}", temp.display(), to.display()))
        });
    if let Err(msg) = staged {
        let _ = fs::remove_file(&temp);
        return Err(msg);
    }
    fs::remove_file(from).map_err(|e| format!("{}: {e}", from.display()))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use vibe_core::testscratch::scratch;

    fn cross_device(_: &Path, _: &Path) -> io::Result<()> {
        Err(io::Error::other("cross-device link"))
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[test]
    fn a_failing_copy_leaves_no_partial_destination_and_keeps_the_source() {
        let dir = scratch("vibe", "archive-copy-fails");
        let from = dir.join("from.md");
        fs::write(&from, "precious\n").unwrap();
        let to = dir.join("dest/deep/to.md");
        // The copy writes half a file, then fails, as a full disk would.
        let half_copy = |_: &Path, temp: &Path| -> io::Result<u64> {
            fs::write(temp, "pre")?;
            Err(io::Error::other("no space left on device"))
        };
        let err = move_with(&from, &to, &cross_device, &half_copy).unwrap_err();
        assert!(err.contains("no space left"), "{err}");
        assert_eq!(fs::read_to_string(&from).unwrap(), "precious\n");
        assert!(!residue::exists(&to), "no partial destination");
        assert!(
            names(to.parent().unwrap()).is_empty(),
            "the temporary file is removed"
        );
    }

    #[test]
    fn a_failing_rename_into_place_cleans_up_and_keeps_the_source() {
        let dir = scratch("vibe", "archive-rename-fails");
        let from = dir.join("from.md");
        fs::write(&from, "precious\n").unwrap();
        let to = dir.join("dest/to.md");
        let err = move_with(&from, &to, &cross_device, &|a, b| fs::copy(a, b)).unwrap_err();
        assert!(err.contains("cross-device"), "{err}");
        assert_eq!(fs::read_to_string(&from).unwrap(), "precious\n");
        assert!(names(to.parent().unwrap()).is_empty());
    }

    #[test]
    fn the_copy_fallback_moves_through_a_temporary_name() {
        let dir = scratch("vibe", "archive-copy-ok");
        let from = dir.join("from.md");
        fs::write(&from, "payload\n").unwrap();
        let to = dir.join("dest/to.md");
        let renames = std::cell::RefCell::new(Vec::new());
        let rename = |a: &Path, b: &Path| -> io::Result<()> {
            renames.borrow_mut().push(b.to_path_buf());
            if renames.borrow().len() == 1 {
                return Err(io::Error::other("cross-device link"));
            }
            fs::rename(a, b)
        };
        move_with(&from, &to, &rename, &|a, b| fs::copy(a, b)).unwrap();
        assert_eq!(fs::read_to_string(&to).unwrap(), "payload\n");
        assert!(!residue::exists(&from));
        assert_eq!(names(to.parent().unwrap()), ["to.md"]);
        assert_eq!(
            renames.borrow().len(),
            2,
            "direct rename, then temp into place"
        );
    }

    #[test]
    fn a_non_regular_source_is_refused_when_rename_fails() {
        let dir = scratch("vibe", "archive-non-regular");
        let target = dir.join("t.md");
        fs::write(&target, "x").unwrap();
        let from = dir.join("link.md");
        std::os::unix::fs::symlink(&target, &from).unwrap();
        let err = move_with(&from, &dir.join("d/l.md"), &cross_device, &|a, b| {
            fs::copy(a, b)
        })
        .unwrap_err();
        assert!(err.contains("non-regular"), "{err}");
        assert!(residue::exists(&from));
    }
}
