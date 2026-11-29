//! `vibe task archive` (design §5.8): rescue spec residue, then remove the workspace.
//!
//! Residue is defined in [`residue`]. It moves to `<main checkout>/docs/spec/archive/<id>/`:
//! a worktree file keeps its path relative to the worktree, and the workspace's own spec
//! goes to the primary repository under `workspace-spec/`. A destination that already exists
//! refuses the whole archive before anything moves. After the move the command checks that no
//! residue is left and that every destination file exists, and fails loudly when not.
use std::fs;
use std::io::Write;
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
            guard::mid_flow(env, &entry)?;
            archive(&entry, out)?;
            remove::execute(&entry, out, err)?;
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
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    if fs::rename(from, to).is_ok() {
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
    fs::copy(from, to).map_err(|e| format!("{} -> {}: {e}", from.display(), to.display()))?;
    fs::remove_file(from).map_err(|e| format!("{}: {e}", from.display()))
}
