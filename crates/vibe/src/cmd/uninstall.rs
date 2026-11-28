//! `vibe uninstall`: remove what the recorded state says vibe created.
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use super::common;
use crate::adapters::{self, Ctx, Mode, opencode, plugin};
use crate::exec::{self, Outcome};
use crate::localstate::{self, Kind, LocalState, Record};
use crate::paths::{Harness, Paths};
use crate::plan::{Note, OwnedEdit, PlanItem, Projection};
use crate::repoinit;
use crate::state;
use crate::store::Store;

fn plan(paths: &Paths, state: &state::State, bin: &Path) -> Projection {
    let store = Store::empty();
    let ctx = Ctx {
        paths,
        store: &store,
        state,
        vibe_bin: bin,
        mode: Mode::Sync,
        harnesses: &Harness::ALL,
    };
    let mut proj = Projection::default();
    for h in Harness::ALL {
        proj.merge(adapters::plan_uninstall(&ctx, h));
    }
    for (path, target) in &state.owned.links {
        let at = proj.items.len();
        proj.items.push(PlanItem::LinkRemove {
            path: PathBuf::from(path),
            target: PathBuf::from(target),
        });
        proj.edits.push((
            at,
            OwnedEdit::Link {
                path: path.clone(),
                target: target.clone(),
                present: false,
            },
        ));
    }
    proj
}

/// The created directories (deepest first, never under the store) that exist.
fn created_dirs(paths: &Paths, created: &[String]) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = created
        .iter()
        .map(PathBuf::from)
        .filter(|p| !p.starts_with(&paths.store))
        .filter(|p| paths.guard_parent(p).is_ok())
        .filter(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()))
        .collect();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.as_os_str().len()));
    dirs
}

/// Removes the created directories that are now empty. Returns the removed paths.
fn remove_created_dirs(paths: &Paths, created: &[String]) -> Vec<String> {
    created_dirs(paths, created)
        .into_iter()
        .filter(|d| fs::remove_dir(d).is_ok())
        .map(|d| format!("remove {}", d.display()))
        .collect()
}

/// The created directories a run would remove: those whose entries the plan removes too.
fn dirs_to_remove(paths: &Paths, created: &[String], proj: &Projection) -> Vec<String> {
    let mut gone: BTreeSet<PathBuf> = proj
        .items
        .iter()
        .filter_map(|i| match i {
            PlanItem::FileRemove { path, .. } | PlanItem::LinkRemove { path, .. } => {
                Some(path.clone())
            }
            _ => None,
        })
        .collect();
    let mut lines = Vec::new();
    for dir in created_dirs(paths, created) {
        let empty = fs::read_dir(&dir)
            .is_ok_and(|mut rd| rd.all(|e| e.is_ok_and(|e| gone.contains(&e.path()))));
        if empty {
            lines.push(format!("remove {}", dir.display()));
            gone.insert(dir);
        }
    }
    lines
}

/// The paths with the directories of the multicall links added: they lie beside the binary,
/// outside the configuration roots.
fn with_link_dirs(paths: &Paths, state: &state::State) -> Paths {
    let mut scoped = paths.clone();
    for (path, _) in &state.owned.links {
        let link = Path::new(path);
        let name = link.file_name().and_then(|n| n.to_str());
        if matches!(name, Some("vibe-spec" | "vibe-flow"))
            && let Some(dir) = link.parent()
        {
            scoped = scoped.with_root(dir);
        }
    }
    scoped
}

fn run(paths: &Paths, dry_run: bool, claude_bin: &str) -> Result<Outcome, String> {
    let state = state::load(paths)?;
    let paths = &with_link_dirs(paths, &state);
    let bin = common::vibe_bin().unwrap_or_default();
    let proj = plan(paths, &state, &bin);
    let created = state.owned.created.clone();
    let would_remove = dry_run.then(|| dirs_to_remove(paths, &created, &proj));
    let (mut outcome, _) = exec::apply(paths, proj, state, dry_run, claude_bin);
    let state_line = format!("remove {}", paths.state_file().display());
    if dry_run {
        outcome.applied.extend(
            would_remove
                .unwrap_or_default()
                .into_iter()
                .map(|l| format!("would {l}")),
        );
        outcome.applied.push(format!("would {state_line}"));
        return Ok(outcome);
    }
    let refused = outcome.notes.iter().any(|n| matches!(n, Note::Refused(_)));
    if !outcome.failed.is_empty() || refused {
        return Ok(outcome);
    }
    vibe_core::lock::verify_path(&paths.lock_file())?;
    outcome.applied.extend(remove_created_dirs(paths, &created));
    vibe_core::lock::verify_path(&paths.lock_file())?;
    fs::remove_file(paths.state_file())
        .map_err(|e| format!("{}: {e}", paths.state_file().display()))?;
    outcome.applied.push(state_line);
    Ok(outcome)
}

/// Runs `vibe uninstall`. The plan comes from `state.json` alone; the store directory is
/// never touched, and neither is the state directory: it keeps its (released) lock file.
/// A failed or refused target keeps `state.json` and the created directories, so a re-run
/// finishes the job once the target is repaired. Exit 1 when something failed, a target was refused or another run holds
/// the lock. A dry run reads only: it takes no lock.
pub fn uninstall(
    paths: &Paths,
    dry_run: bool,
    claude_bin: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    if fs::symlink_metadata(paths.state_file()).is_err() {
        let _ = writeln!(out, "note nothing installed");
        return 0;
    }
    let work = || run(paths, dry_run, claude_bin);
    let result = if dry_run {
        Ok(Some(work()))
    } else {
        exec::with_lock(paths, work)
    };
    common::finish(result, dry_run, false, out, err)
}

/// What reversing the records of one repository comes to: the plan, and the pointer records
/// that could not be reversed (kept, so the plugin is never left without a record).
struct LocalPlan {
    proj: Projection,
    kept: Vec<Record>,
}

/// True when the recorded project scope of `action` is `repo`.
fn scope_is(action: &state::PluginAction, repo: &Path) -> bool {
    action
        .scope
        .strip_prefix("project:")
        .is_some_and(|dir| Path::new(dir) == repo)
}

/// The repository a pointer record's `key` names, when the record is coherent: a `plugin`
/// record belongs to a host with a project-scope plugin CLI, a `file` record to OpenCode, a
/// `config` record to Codex, and the key has the shape the install wrote for that kind
/// (`<host>@<repo>`, or the Codex block key of the repo). `None` for anything else: an
/// unknown host, a host that does not fit the kind, or a global key.
fn key_repo(kind: Kind, host: Harness, key: &str) -> Option<&Path> {
    let rest = match (kind, host) {
        (Kind::Plugin, Harness::Claude | Harness::Droid | Harness::Omp)
        | (Kind::File, Harness::Opencode) => key
            .strip_prefix(host.id())
            .and_then(|r| r.strip_prefix('@')),
        (Kind::Config, Harness::Codex) => key.strip_prefix(plugin::CODEX_PROJECT_KEY),
        _ => None,
    }?;
    Some(Path::new(rest))
}

/// Plans the reversal of one pointer record. A record is acted on only when its key names
/// THIS repository: the file is repository content, so a key of the user's global install or
/// of another repository must never reach the host or the global state. A record that fails
/// that check, a plugin action that the global state does not hold (state deleted or reset,
/// global uninstall already ran), or one recorded for another location of the repository
/// (it moved), cannot be verified gone: it is kept with a note, and the run says so.
/// OpenCode's plugin file and Codex's config block are found in the repository itself, so
/// they never depend on the global state.
fn plan_pointer(ctx: &Ctx, repo: &Path, rec: &Record, plan: &mut LocalPlan) {
    let host = rec.host.as_deref().and_then(Harness::parse);
    let key = rec.key.as_deref();
    let Some((host, key)) = host
        .zip(key)
        .filter(|(h, k)| key_repo(rec.kind, *h, k).is_some_and(|r| r == repo))
    else {
        plan.proj.notes.push(Note::Skipped(format!(
            "{} record for {} with key {}: not this repository's own \u{2014} not removed",
            if rec.kind == Kind::Plugin {
                "plugin"
            } else if rec.kind == Kind::File {
                "file"
            } else {
                "config"
            },
            rec.host.as_deref().unwrap_or("?"),
            key.unwrap_or("?")
        )));
        plan.kept.push(rec.clone());
        return;
    };
    match (rec.kind, host) {
        (Kind::File, _) => plan
            .proj
            .merge(opencode::plan_uninstall_project(ctx, repo, key)),
        (Kind::Config, _) => plan
            .proj
            .merge(plugin::plan_uninstall_project(ctx, host, repo, key)),
        _ => match ctx.state.owned.plugin_actions.get(key) {
            None => {
                plan.proj.notes.push(Note::Skipped(format!(
                    "{id} plugin: no global action recorded for {key} \u{2014} not removed; it may still be installed",
                    id = host.id()
                )));
                plan.kept.push(rec.clone());
            }
            Some(a) if !scope_is(a, repo) => {
                plan.proj.notes.push(Note::Skipped(format!(
                    "{id} plugin: recorded for {scope}, not {repo} \u{2014} not removed; it may still be installed",
                    id = host.id(),
                    scope = a.scope.strip_prefix("project:").unwrap_or(&a.scope),
                    repo = repo.display()
                )));
                plan.kept.push(rec.clone());
            }
            Some(_) => plan
                .proj
                .merge(plugin::plan_uninstall_project(ctx, host, repo, key)),
        },
    }
}

fn plan_local(paths: &Paths, repo: &Path, records: &LocalState, state: &state::State) -> LocalPlan {
    let store = Store::empty();
    let ctx = Ctx {
        paths,
        store: &store,
        state,
        vibe_bin: Path::new(""),
        mode: Mode::Sync,
        harnesses: &Harness::ALL,
    };
    let mut plan = LocalPlan {
        proj: Projection::default(),
        kept: Vec::new(),
    };
    for rec in records
        .records
        .iter()
        .filter(|r| matches!(r.kind, Kind::Plugin | Kind::File | Kind::Config))
    {
        plan_pointer(&ctx, repo, rec, &mut plan);
    }
    plan.proj
        .merge(repoinit::plan_uninstall(paths, repo, records));
    plan
}

fn run_local(
    paths: &Paths,
    repo: &Path,
    dry_run: bool,
    claude_bin: &str,
) -> Result<Outcome, String> {
    let paths = &paths.with_root(repo);
    let shown = localstate::file(repo);
    let Some(records) = localstate::load(paths, repo)? else {
        return Ok(Outcome {
            notes: vec![Note::Info(format!(
                "nothing installed in {}",
                repo.display()
            ))],
            ..Outcome::default()
        });
    };
    if records.records.is_empty() {
        return Err(format!(
            "{}: no records \u{2014} refusing to claim a clean restore",
            shown.display()
        ));
    }
    let state = state::load(paths)?;
    let LocalPlan { proj, kept } = plan_local(paths, repo, &records, &state);
    let removed = crate::legacy::removed_paths(&proj.items);
    let (mut outcome, _) = exec::apply(paths, proj, state, dry_run, claude_bin);
    let line = format!("remove {}", shown.display());
    if dry_run {
        outcome.applied.push(format!("would {line}"));
        return Ok(outcome);
    }
    let refused = outcome.notes.iter().any(|n| matches!(n, Note::Refused(_)));
    if !outcome.failed.is_empty() || refused {
        return Ok(outcome);
    }
    crate::legacy::prune_emptied(repo, &removed);
    if kept.is_empty() {
        localstate::save(paths, repo, &LocalState::default())?;
        let _ = fs::remove_dir(repo.join(".vibe"));
        outcome.applied.push(line);
    } else {
        localstate::save(
            paths,
            repo,
            &LocalState {
                records: kept.clone(),
            },
        )?;
        outcome.failed.push(format!(
            "restore is not clean: {} plugin record(s) kept in {} because the plugin could not be removed from here; remove it with the host's own plugin command, then delete that file",
            kept.len(),
            shown.display()
        ));
    }
    Ok(outcome)
}
/// Runs `vibe uninstall --local`: reverses the records of `<repo>/.vibe/install-state.json`
/// and nothing else. The spec root and the flow cursor are never touched. A record file with
/// no records is a failure, not a clean restore. A failed or refused step keeps the records,
/// so a re-run finishes the job.
pub fn uninstall_local(
    paths: &Paths,
    repo: &Path,
    dry_run: bool,
    claude_bin: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let work = || run_local(paths, repo, dry_run, claude_bin);
    let result = if dry_run {
        Ok(Some(work()))
    } else {
        exec::with_lock(paths, work)
    };
    common::finish(result, dry_run, false, out, err)
}
