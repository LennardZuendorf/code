//! `vibe task start` (design §5.3).
//!
//! The sequence is idempotent and recoverable: validate, resolve repositories, take the
//! per-workspace lock, record intent (`creating`) in the registry before any worktree is
//! added, add the missing worktrees, bootstrap, then mark the workspace `ready`. A second
//! `start` for the same id waits on the lock, then finds the finished workspace and changes
//! nothing.
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::Value;
use vibe_core::dirs::Env;
use vibe_core::exit;
use vibe_core::lock::{Acquired, Lock, STALE};

use super::bootstrap;
use super::git;
use super::id;
use super::layout::{self, Layout};
use super::registry::{self, Entry, Repo, State};
use crate::paths::Paths;

/// Folder names a repository may not take: they belong to the workspace itself.
const RESERVED: [&str; 7] = [
    "spec",
    ".vibe",
    ".agents",
    ".git",
    "AGENTS.md",
    "CLAUDE.md",
    "brief.md",
];
/// Attempts to take the per-workspace lock; one attempt every [`LOCK_WAIT`] (about a minute).
const LOCK_TRIES: u32 = 6_000;
/// The wait between lock attempts.
const LOCK_WAIT: Duration = Duration::from_millis(10);
const NOT_REGISTERED: &str =
    "not registered: run vibe spec project init --mode repo-first (or global-first)";

/// What `vibe task start` was asked to do.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StartRequest {
    /// The workspace id.
    pub id: String,
    /// Repository selectors (project name or id); empty means the project containing the cwd.
    pub repos: Vec<String>,
    /// The ref each new worktree branch is cut from.
    pub from: Option<String>,
    /// The branch name; `task/<id>` when absent.
    pub branch: Option<String>,
    /// The task brief text.
    pub brief: Option<String>,
}

/// Why a start stopped.
enum Failure {
    /// A bad argument: exit 2.
    Usage(String),
    /// A refusal or a failed step: exit 1.
    Refused(String),
}

fn refused<T>(msg: impl Into<String>) -> Result<T, Failure> {
    Err(Failure::Refused(msg.into()))
}

impl From<String> for Failure {
    fn from(msg: String) -> Failure {
        Failure::Refused(msg)
    }
}

/// A vibe-spec project, as `project list` and `project show` describe it.
#[derive(Clone, Debug)]
struct Project {
    id: String,
    name: String,
    mode: String,
    main_checkout: PathBuf,
}

/// The request after repositories and the root are resolved.
struct Want {
    id: String,
    root: PathBuf,
    branch: String,
    branch_explicit: bool,
    from: Option<String>,
    repos: Vec<Project>,
    created: String,
}

/// Runs `vibe task start`; returns the exit code. Output goes only through the writers.
pub fn run(
    env: &Env,
    paths: &Paths,
    cwd: &Path,
    req: StartRequest,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    match start(env, paths, cwd, &req) {
        Ok(lines) => {
            for line in lines {
                let _ = writeln!(out, "{line}");
            }
            exit::OK
        }
        Err(Failure::Usage(msg)) => {
            let _ = writeln!(err, "vibe: {}", one_line(&msg));
            exit::USAGE
        }
        Err(Failure::Refused(msg)) => {
            let _ = writeln!(err, "vibe: {}", one_line(&msg));
            exit::FINDINGS
        }
    }
}

pub(super) fn one_line(msg: &str) -> String {
    msg.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn start(env: &Env, paths: &Paths, cwd: &Path, req: &StartRequest) -> Result<Vec<String>, Failure> {
    id::validate(&req.id).map_err(Failure::Usage)?;
    let root = layout::workspace_root(env, &req.id)?;
    let projects = resolve_projects(env, cwd, &req.repos)?;
    check_names(&projects)?;
    let want = Want {
        id: req.id.clone(),
        root,
        branch: req
            .branch
            .clone()
            .unwrap_or_else(|| id::default_branch(&req.id)),
        branch_explicit: req.branch.is_some(),
        from: req.from.clone(),
        repos: projects,
        created: vibe_flow::cursor::now_utc_seconds(),
    };
    if want.from.as_deref().is_some_and(|f| f.starts_with('-')) {
        return Err(Failure::Usage("--from must be a ref, not an option".into()));
    }
    if want.branch.starts_with('-') {
        return Err(Failure::Usage(
            "--branch must be a branch name, not an option".into(),
        ));
    }

    // One start per workspace at a time; the registry lock is taken inside, briefly.
    let _held = lock_workspace(paths, &want.id, "start")?;
    let layout = Layout {
        root: want.root.clone(),
    };
    // Nothing below changes anything until the registry entry is written.
    let snapshot = registry::load(paths)?.find(&want.id).cloned();
    let bases = resolve_bases(&want, snapshot.as_ref())?;
    let planned = merge(snapshot.as_ref(), &want, &bases)?;
    if snapshot.is_none() {
        check_root_free(&want.root)?;
    }
    for repo in &planned.repos {
        check_worktree_path(repo, &planned.branch)?;
    }
    bootstrap::resolve_brief(&layout, req.brief.as_deref())?;

    // Record intent before touching git.
    let (entry, changed) = registry::update(paths, |reg| {
        let existing = reg.find(&want.id).cloned();
        let next = merge(existing.as_ref(), &want, &bases)?;
        let changed = existing.as_ref() != Some(&next);
        match reg.find_mut(&want.id) {
            Some(slot) => *slot = next.clone(),
            None => reg.workspaces.push(next.clone()),
        }
        Ok((next, changed || existing.is_none()))
    })?;
    let unfinished = entry.state == State::Creating;

    for repo in &entry.repos {
        add_worktree(repo, &entry.branch)?;
    }
    let advice = bootstrap::run(env, paths, &entry, req.brief.as_deref())?;
    registry::update(paths, |reg| match reg.find_mut(&want.id) {
        Some(slot) => {
            slot.state = State::Ready;
            Ok(())
        }
        None => Err(format!("workspace {} vanished from the registry", want.id)),
    })?;

    let ws = entry.root.display();
    let mut lines = vec![if changed || unfinished {
        format!("created {ws}")
    } else {
        format!("exists {ws}")
    }];
    for line in advice {
        if line.starts_with("advice:") {
            lines.push(line);
        } else {
            lines.push(format!("advice: {line}"));
        }
    }
    lines.push(format!("next: cd {ws} && claude"));
    Ok(lines)
}

/// Takes the per-workspace lock, waiting for a concurrent `verb` (`start`, `remove` or
/// `archive`) on the same workspace to finish.
pub(super) fn lock_workspace(paths: &Paths, id: &str, verb: &str) -> Result<Lock, String> {
    lock_workspace_tries(paths, id, verb, LOCK_TRIES)
}

/// [`lock_workspace`] with the number of attempts as a seam, so the refusal is testable fast.
fn lock_workspace_tries(paths: &Paths, id: &str, verb: &str, tries: u32) -> Result<Lock, String> {
    let path = workspace_lock_file(paths, id);
    for _ in 0..tries {
        match Lock::acquire(&path, STALE).map_err(|e| e.to_string())? {
            Acquired::Got(lock) => return Ok(lock),
            Acquired::Busy => std::thread::sleep(LOCK_WAIT),
        }
    }
    Err(format!(
        "{}: another {verb} of {id} holds the lock; verify the holder before manual recovery",
        path.display()
    ))
}

/// `<store>/workspace-<id>.lock`: held for the whole of one start, remove or archive.
fn workspace_lock_file(paths: &Paths, id: &str) -> std::path::PathBuf {
    paths.store.join(format!("workspace-{id}.lock"))
}

/// Runs the embedded spec tool with an explicit cwd and environment; returns its JSON output.
fn spec_json(env: &Env, cwd: &Path, args: &[&str]) -> Result<Value, (u8, String)> {
    let mut argv = vec![OsString::from("vibe-spec")];
    argv.extend(args.iter().map(OsString::from));
    let runtime = vibe_spec::Runtime {
        cwd: cwd.to_path_buf(),
        env: env
            .iter()
            .map(|(k, v)| (OsString::from(k), OsString::from(v)))
            .collect(),
    };
    let out = vibe_spec::run_cli(&argv, &runtime, &mut std::io::empty());
    if out.exit != 0 {
        return Err((out.exit, String::from_utf8_lossy(&out.stderr).into_owned()));
    }
    serde_json::from_slice(&out.stdout).map_err(|e| (out.exit, format!("spec output: {e}")))
}

fn project_from(value: &Value) -> Result<Project, String> {
    let text = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| format!("spec project has no {key}"))
    };
    Ok(Project {
        id: text("id")?,
        name: text("name")?,
        mode: text("mode")?,
        main_checkout: PathBuf::from(text("main_checkout")?),
    })
}

/// The projects the request names, in order and without repeats.
fn resolve_projects(env: &Env, cwd: &Path, selectors: &[String]) -> Result<Vec<Project>, Failure> {
    let mut found: Vec<Project> = Vec::new();
    let mut push = |p: Project| {
        if !found.iter().any(|f| f.id == p.id) {
            found.push(p);
        }
    };
    if selectors.is_empty() {
        if !git::is_repo(cwd) {
            return refused("not inside a git repository: pass --repo <name>");
        }
        match spec_json(env, cwd, &["project", "show"]) {
            Ok(value) => push(project_from(value.get("project").unwrap_or(&Value::Null))?),
            Err((_, stderr)) if stderr.contains("project_not_found") => {
                let top = git::toplevel(cwd).unwrap_or_else(|_| cwd.to_path_buf());
                return refused(format!("{NOT_REGISTERED} in {}", top.display()));
            }
            Err((_, stderr)) => return refused(first_line(&stderr)),
        }
        return Ok(found);
    }
    let list = spec_json(env, cwd, &["project", "list"]).map_err(|(_, e)| first_line(&e))?;
    let all = list
        .get("projects")
        .and_then(Value::as_array)
        .ok_or_else(|| "spec project list has no projects".to_string())?
        .iter()
        .map(project_from)
        .collect::<Result<Vec<_>, _>>()?;
    for selector in selectors {
        let by_name: Vec<&Project> = all.iter().filter(|p| &p.name == selector).collect();
        match by_name.as_slice() {
            [one] => push((*one).clone()),
            [] => match all.iter().find(|p| &p.id == selector) {
                Some(p) => push(p.clone()),
                None => {
                    return refused(format!("{NOT_REGISTERED}, in the checkout of {selector:?}"));
                }
            },
            many => {
                let ids: Vec<&str> = many.iter().map(|p| p.id.as_str()).collect();
                return refused(format!(
                    "project name {selector:?} is ambiguous: pass one project id ({})",
                    ids.join(", ")
                ));
            }
        }
    }
    Ok(found)
}

fn first_line(text: &str) -> String {
    text.lines()
        .next()
        .unwrap_or("spec failed")
        .trim()
        .to_string()
}

/// Refuses folder names that are unusable or taken twice, before any worktree exists.
fn check_names(projects: &[Project]) -> Result<(), Failure> {
    let mut seen = BTreeSet::new();
    for p in projects {
        let name = p.name.as_str();
        if name.is_empty()
            || name == "."
            || name == ".."
            || name.contains(['/', '\\', '\0'])
            || name.trim() != name
        {
            return refused(format!("project name {name:?} is not a usable folder name"));
        }
        if RESERVED.contains(&name) {
            return refused(format!(
                "project name {name:?} is reserved by the workspace layout"
            ));
        }
        if !seen.insert(name) {
            return refused(format!(
                "two selected repositories would share the folder name {name:?}"
            ));
        }
    }
    Ok(())
}

/// The base ref for every repository the registry does not know yet.
fn resolve_bases(
    want: &Want,
    existing: Option<&Entry>,
) -> Result<BTreeMap<String, String>, Failure> {
    let known: BTreeSet<&str> = existing
        .map(|e| e.repos.iter().map(|r| r.name.as_str()).collect())
        .unwrap_or_default();
    let mut bases = BTreeMap::new();
    for p in &want.repos {
        if known.contains(p.name.as_str()) {
            continue;
        }
        let main = &p.main_checkout;
        if !git::is_repo(main) {
            return refused(format!(
                "{}: main checkout {} is not a git repository",
                p.name,
                main.display()
            ));
        }
        if git::run(main, &["check-ref-format", "--branch", &want.branch]).is_err() {
            return Err(Failure::Usage(format!(
                "{:?} is not a valid branch name",
                want.branch
            )));
        }
        let base = match &want.from {
            Some(from) => {
                let spec = format!("{from}^{{commit}}");
                if git::run(main, &["rev-parse", "--verify", "--quiet", &spec]).is_err() {
                    return refused(format!("{}: --from {from:?} does not resolve", p.name));
                }
                from.clone()
            }
            None => match git::head_branch(main)? {
                Some(branch) => branch,
                None => {
                    return Err(Failure::Usage(format!(
                        "detached HEAD in {} — pass --from",
                        p.name
                    )));
                }
            },
        };
        bases.insert(p.name.clone(), base);
    }
    Ok(bases)
}

/// The registry entry after this request: new, or `existing` plus the repositories it lacks.
/// Pure, so the lock-free check and the locked write agree. Refuses a request that conflicts.
fn merge(
    existing: Option<&Entry>,
    want: &Want,
    bases: &BTreeMap<String, String>,
) -> Result<Entry, String> {
    let mut entry = match existing {
        Some(e) => {
            if e.root != want.root {
                return Err(format!(
                    "workspace {} is registered at {}, not {}",
                    want.id,
                    e.root.display(),
                    want.root.display()
                ));
            }
            if want.branch_explicit && e.branch != want.branch {
                return Err(format!(
                    "workspace {} exists on branch {}, not {}",
                    want.id, e.branch, want.branch
                ));
            }
            e.clone()
        }
        None => Entry {
            id: want.id.clone(),
            root: want.root.clone(),
            branch: want.branch.clone(),
            created: want.created.clone(),
            state: State::Creating,
            repos: Vec::new(),
        },
    };
    let mut added = false;
    for p in &want.repos {
        if let Some(have) = entry.repos.iter().find(|r| r.name == p.name) {
            if have.project != p.id {
                return Err(format!(
                    "workspace {} already has a different repository named {}",
                    want.id, p.name
                ));
            }
            if want.from.as_deref().is_some_and(|f| f != have.base) {
                return Err(format!(
                    "workspace {} has {} cut from {}, not {}",
                    want.id,
                    p.name,
                    have.base,
                    want.from.as_deref().unwrap_or_default()
                ));
            }
            continue;
        }
        let base = bases
            .get(&p.name)
            .ok_or_else(|| format!("workspace {} changed while starting; run it again", want.id))?;
        entry.repos.push(Repo {
            name: p.name.clone(),
            project: p.id.clone(),
            base: base.clone(),
            path: entry.root.join(&p.name),
            spec_mode: p.mode.clone(),
            main_checkout: p.main_checkout.clone(),
        });
        added = true;
    }
    if added {
        entry.state = State::Creating;
    }
    Ok(entry)
}

/// A folder that is not a registered workspace must be absent or empty.
fn check_root_free(root: &Path) -> Result<(), String> {
    match fs::symlink_metadata(root) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", root.display())),
        Ok(meta) if meta.is_dir() => {
            let empty = fs::read_dir(root)
                .map_err(|e| format!("{}: {e}", root.display()))?
                .next()
                .is_none();
            if empty {
                Ok(())
            } else {
                Err(format!(
                    "{} exists and is not a registered workspace",
                    root.display()
                ))
            }
        }
        Ok(_) => Err(format!(
            "{} exists and is not a registered workspace",
            root.display()
        )),
    }
}

/// Whether the repository's worktree path is free, or already the worktree on the branch.
/// Any other occupant is refused.
fn check_worktree_path(repo: &Repo, branch: &str) -> Result<(), String> {
    match fs::symlink_metadata(&repo.path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", repo.path.display())),
        Ok(_) if git::worktree_on_branch(&repo.main_checkout, &repo.path, branch) => Ok(()),
        Ok(_) => Err(format!(
            "{} exists and is not a worktree of {} on branch {branch}",
            repo.path.display(),
            repo.name
        )),
    }
}

/// Adds the worktree unless it already exists on the branch.
fn add_worktree(repo: &Repo, branch: &str) -> Result<(), String> {
    check_worktree_path(repo, branch)?;
    if fs::symlink_metadata(&repo.path).is_ok() {
        return Ok(());
    }
    if let Some(parent) = repo.path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    git::worktree_add(&repo.main_checkout, &repo.path, branch, &repo.base)
        .map_err(|e| format!("{}: {e}", repo.name))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use vibe_core::testscratch::scratch;

    fn paths(root: &Path) -> Paths {
        let env = Env::new(
            [
                ("HOME".to_string(), root.display().to_string()),
                (
                    "VIBE_STORE".to_string(),
                    root.join("store").display().to_string(),
                ),
            ],
            false,
        );
        Paths::from_env(&env).unwrap()
    }

    #[test]
    fn a_busy_workspace_lock_names_the_command_that_waited() {
        let dir = scratch("vibe", "ws-lock-verb");
        let p = paths(&dir);
        let _held = lock_workspace(&p, "x", "start").unwrap();
        for verb in ["start", "remove", "archive"] {
            let err = lock_workspace_tries(&p, "x", verb, 1).unwrap_err();
            assert!(
                err.contains(&format!("another {verb} of x holds the lock")),
                "{verb}: {err}"
            );
            assert!(err.contains("workspace-x.lock"), "{err}");
        }
    }
}
