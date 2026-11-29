//! `vibe task remove` (design §5.7).
//!
//! The only hard refusal is a workspace that is mid-flow ([`guard::mid_flow`]). Uncommitted
//! files warn, naming every path, and then go with their worktree.
//!
//! Order: refuse, scan for anything unrecognised (still nothing changed), warn, remove the
//! repository worktrees, remove only the recognised workspace files, then drop the registry
//! entry last. Nothing is deleted through a symlink: links are removed, never followed.
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;

use vibe_core::dirs::Env;
use vibe_core::exit;

use super::guard;
use super::id;
use super::layout::Layout;
use super::registry::{self, Entry};
use super::residue;
use super::start::{lock_workspace, one_line};
use crate::paths::Paths;

/// Runs `vibe task remove <id>`; returns the exit code. Warnings go to `err`.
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
            execute(&entry, out, err)?;
            reg.workspaces.retain(|e| e.id != id);
            Ok(())
        })
    });
    guard::finish(result, err)
}

/// Removes the worktrees and the recognised workspace files of `entry`. The caller has
/// refused a mid-flow workspace and drops the registry entry afterwards.
pub(super) fn execute(
    entry: &Entry,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Result<(), String> {
    check_paths(entry)?;
    let strays = unrecognised(entry)?;
    if !strays.is_empty() {
        return Err(leftover(entry, &strays));
    }
    warn_uncommitted(entry, err)?;

    for repo in &entry.repos {
        remove_worktree(&repo.name, &repo.path, &repo.main_checkout)?;
    }
    remove_workspace_files(entry)?;
    let left = remaining(&entry.root)?;
    if !left.is_empty() {
        return Err(leftover(entry, &left));
    }
    match fs::remove_dir(&entry.root) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => return Err(format!("{}: {e}", entry.root.display())),
    }
    let _ = writeln!(out, "removed {}", entry.id);
    Ok(())
}

/// The registry is a file on disk: refuse paths that could point outside the workspace.
fn check_paths(entry: &Entry) -> Result<(), String> {
    if !entry.root.is_absolute() || entry.root.parent().is_none() {
        return Err(format!(
            "workspace root {} is not an absolute workspace folder",
            entry.root.display()
        ));
    }
    for repo in &entry.repos {
        if repo.path.parent() != Some(entry.root.as_path()) {
            return Err(format!(
                "{}: worktree {} is not directly inside {}",
                repo.name,
                repo.path.display(),
                entry.root.display()
            ));
        }
    }
    Ok(())
}

fn leftover(entry: &Entry, names: &[String]) -> String {
    format!(
        "{} holds files the workspace did not create: {} — kept; move or delete them, then re-run remove",
        entry.root.display(),
        names.join(", ")
    )
}

/// What a top-level name in the workspace root is.
enum Kind {
    /// A repository worktree folder; git removes it.
    Worktree,
    /// A file or folder the workspace creates, removed as a whole.
    Owned,
    /// A folder the workspace creates but shares (`.agents`).
    Shared,
    /// Anything else.
    Stray,
}

fn classify(entry: &Entry, name: &str, path: &Path) -> Kind {
    let is_dir = fs::symlink_metadata(path).is_ok_and(|m| m.is_dir());
    if entry.repos.iter().any(|r| r.name == name) {
        return Kind::Worktree;
    }
    match name {
        ".vibe" | "spec" => Kind::Owned,
        "AGENTS.md" | "CLAUDE.md" | "brief.md" if !is_dir => Kind::Owned,
        ".agents" if is_dir => Kind::Shared,
        _ => Kind::Stray,
    }
}

/// Top-level names (and `.agents/<x>`) that the workspace did not create, sorted.
fn unrecognised(entry: &Entry) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for (name, path) in entries(&entry.root)? {
        match classify(entry, &name, &path) {
            Kind::Worktree | Kind::Owned => {}
            Kind::Stray => out.push(name),
            Kind::Shared => {
                for (inner, inner_path) in entries(&path)? {
                    let is_dir = fs::symlink_metadata(&inner_path).is_ok_and(|m| m.is_dir());
                    if inner != "flow" || is_dir {
                        out.push(format!("{name}/{inner}"));
                    }
                }
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Everything still in the workspace root, sorted.
fn remaining(root: &Path) -> Result<Vec<String>, String> {
    let mut names: Vec<String> = entries(root)?.into_iter().map(|(name, _)| name).collect();
    names.sort();
    Ok(names)
}

/// The entries of `dir` as (name, path); a missing folder has none.
fn entries(dir: &Path) -> Result<Vec<(String, std::path::PathBuf)>, String> {
    let read = match fs::read_dir(dir) {
        Ok(read) => read,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    let mut out = Vec::new();
    for item in read {
        let item = item.map_err(|e| format!("{}: {e}", dir.display()))?;
        out.push((item.file_name().to_string_lossy().into_owned(), item.path()));
    }
    Ok(out)
}

/// Names every uncommitted file that will be lost, and points at `archive` when spec is among them.
fn warn_uncommitted(entry: &Entry, err: &mut dyn Write) -> Result<(), String> {
    let mut spec_at_risk = false;
    for repo in &entry.repos {
        if !repo.path.is_dir() {
            continue;
        }
        let changes = super::git::changes(&repo.path).map_err(|e| format!("{}: {e}", repo.name))?;
        // A tracked file that is already gone is not lost by removing the worktree.
        let mut paths: Vec<String> = changes
            .into_iter()
            .map(|c| c.path)
            .filter(|rel| residue::exists(&repo.path.join(rel)))
            .collect();
        if paths.is_empty() {
            continue;
        }
        paths.sort();
        let _ = writeln!(
            err,
            "warn: {} has {} uncommitted files:",
            repo.name,
            paths.len()
        );
        for (spec, rel) in paths.iter().map(|p| (residue::is_spec_path(p), p)) {
            let _ = writeln!(err, "  {} {rel}", if spec { "spec " } else { "other" });
        }
        spec_at_risk |= paths.iter().any(|p| residue::is_task_spec(p, &entry.id));
    }
    let layout = Layout {
        root: entry.root.clone(),
    };
    let spec_files = residue::workspace_files(&layout.spec_dir())?;
    if !spec_files.is_empty() {
        let _ = writeln!(
            err,
            "warn: workspace spec holds {} files:",
            spec_files.len()
        );
        for file in &spec_files {
            let rel = file.strip_prefix(layout.spec_dir()).unwrap_or(file);
            let _ = writeln!(err, "  spec  {}", rel.display());
        }
        spec_at_risk = true;
    }
    if spec_at_risk {
        let _ = writeln!(
            err,
            "warn: spec files will be lost — to keep them run: vibe task archive {}",
            entry.id
        );
    }
    Ok(())
}

/// Removes one repository worktree with git; an already absent folder is done.
fn remove_worktree(name: &str, path: &Path, main: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => super::git::worktree_remove(main, path)
            .map_err(|e| format!("{name}: cannot remove worktree {}: {e}", path.display())),
        Ok(_) => Err(format!(
            "{name}: {} is not a worktree folder — kept",
            path.display()
        )),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Removes the recognised workspace files; links are removed, never followed.
fn remove_workspace_files(entry: &Entry) -> Result<(), String> {
    for (name, path) in entries(&entry.root)? {
        match classify(entry, &name, &path) {
            Kind::Owned => remove_tree(&path)?,
            Kind::Shared => {
                let link = path.join("flow");
                if residue::exists(&link) {
                    remove_tree(&link)?;
                }
                // Only an empty `.agents` goes; anything else was reported by the scan.
                let _ = fs::remove_dir(&path);
            }
            Kind::Worktree | Kind::Stray => {}
        }
    }
    Ok(())
}

/// Deletes a file, a link, or a folder tree, never following a symlink.
fn remove_tree(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let result = if meta.is_dir() {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    };
    result.map_err(|e| format!("{}: {e}", path.display()))
}
