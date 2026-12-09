//! The transactional executor: files, then links, then `claude` calls.
use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use vibe_core::fs::{Write, commit, restore};
use vibe_core::lock::{Acquired, Lock, STALE, refresh_path, verify_path};

use crate::links;
use crate::paths::{Harness, Paths};
use crate::plan::{CliOp, Note, OnFailure, OwnedEdit, PlanItem, Projection, Stamp};
use crate::state::{self, State};

/// What a run did, as output lines.
#[derive(Debug, Default, PartialEq)]
pub struct Outcome {
    /// One line per applied item (`would ...` on a dry run).
    pub applied: Vec<String>,
    /// One line per failure; non-empty means exit 1.
    pub failed: Vec<String>,
    /// Notes from the plan and from apply-time checks.
    pub notes: Vec<Note>,
    /// One `tooling <id> <status>` line per manifest item, when the run reported them.
    pub tooling: Vec<String>,
    /// A `claude` call found no CLI on `PATH`: the MCP stamp must not advance.
    pub cli_missing: bool,
    /// Hosts with applied operations and hosts whose plugin chain failed.
    pub host_changed: BTreeSet<Harness>,
    pub host_failed: BTreeSet<Harness>,
    pub shared_skills_changed: bool,
}

/// Runs `f` while holding the projection lock. `None` means another run holds it.
pub fn with_lock<T>(paths: &Paths, f: impl FnOnce() -> T) -> Result<Option<T>, String> {
    match Lock::acquire(&paths.lock_file(), STALE).map_err(|e| e.to_string())? {
        Acquired::Got(_guard) => Ok(Some(f())),
        Acquired::Busy => Ok(None),
    }
}

enum LinkDone {
    Created { path: PathBuf, dirs: Vec<PathBuf> },
    Removed { path: PathBuf, target: PathBuf },
}

/// Everything needed to undo the file and link stages.
#[derive(Default)]
struct Undo {
    written: Vec<Write>,
    removed: Vec<(Write, Option<fs::Permissions>)>,
    removed_links: Vec<(PathBuf, PathBuf)>,
    dirs: Vec<PathBuf>,
    links: Vec<LinkDone>,
}

impl Undo {
    /// Undoes links in reverse, then restores files and removes directories this run made.
    fn run(&self) -> Vec<String> {
        for done in self.links.iter().rev() {
            match done {
                LinkDone::Created { path, dirs } => {
                    let _ = fs::remove_file(path);
                    remove_dirs(dirs);
                }
                LinkDone::Removed { path, target } => {
                    let _ = links::create_link(path, target);
                }
            }
        }
        let (_, mut failed) = restore(self.removed.iter().map(|(w, _)| w).chain(&self.written));
        for (w, mode) in &self.removed {
            if let Some(m) = mode
                && let Err(e) = fs::set_permissions(&w.path, m.clone())
            {
                failed.push(format!("{}: {e}", w.show));
            }
        }
        for (path, target) in &self.removed_links {
            if let Err(e) = links::create_link(path, target) {
                failed.push(format!("{}: {e}", path.display()));
            }
        }
        remove_dirs(&self.dirs);
        failed
    }
}

fn remove_dirs(dirs: &[PathBuf]) {
    let mut dirs = dirs.to_vec();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.as_os_str().len()));
    for d in dirs {
        let _ = fs::remove_dir(d);
    }
}

fn read_original(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(path) {
        Ok(b) => Ok(Some(b)),
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Ok(None),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Creates the missing ancestors of `path`'s parent one by one, recording each directory in
/// `created` as it is made, so a failure part-way still reports what to remove.
fn make_parent(path: &Path, created: &mut Vec<PathBuf>) -> Result<(), String> {
    let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) else {
        return Ok(());
    };
    let mut missing: Vec<&Path> = parent
        .ancestors()
        .take_while(|a| !a.as_os_str().is_empty() && !a.exists())
        .collect();
    missing.reverse();
    for dir in missing {
        fs::create_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        created.push(dir.to_path_buf());
    }
    Ok(())
}

fn first_line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_string()
}

/// What one host CLI call came to.
enum CliResult {
    Done,
    /// The executable does not exist.
    Missing,
    /// The directory the call runs in does not exist (a project whose repository is gone).
    NoDir(PathBuf),
}

/// Runs `cmd` to completion with `stdin` on its standard input (empty when `None`).
fn output_with_stdin(
    cmd: &mut Command,
    stdin: Option<&str>,
) -> std::io::Result<std::process::Output> {
    let Some(text) = stdin else {
        return cmd.stdin(Stdio::null()).output();
    };
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    if let Some(mut pipe) = child.stdin.take() {
        // A child that exits before reading closes the pipe; its status says what happened.
        let _ = std::io::Write::write_all(&mut pipe, text.as_bytes());
    }
    child.wait_with_output()
}

/// A failed call: the full line for the output, and the CLI's own words.
struct CliFail {
    line: String,
    why: String,
}

/// The first non-empty line of the call's stderr, else of its stdout, else its status.
fn why(out: &std::process::Output) -> String {
    let mut why = first_line(&out.stderr);
    if why.is_empty() {
        why = first_line(&out.stdout);
    }
    if why.is_empty() {
        why = out.status.to_string();
    }
    why
}

fn run_cli(paths: &Paths, claude_bin: &str, op: &CliOp) -> Result<CliResult, CliFail> {
    if let CliOp::PluginCli { cwd: Some(dir), .. } = op
        && let Err(e) = fs::metadata(dir)
        && matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory)
    {
        // Only a directory that is not there: an unreadable one fails the call and keeps
        // the record.
        return Ok(CliResult::NoDir(dir.clone()));
    }
    let program = match op {
        CliOp::PluginCli { host, .. } if *host != Harness::Claude => host.id(),
        _ => claude_bin,
    };
    let mut cmd = Command::new(program);
    cmd.env("HOME", &paths.home);
    #[cfg(windows)]
    cmd.env("USERPROFILE", &paths.home);
    if let CliOp::PluginCli { host, cwd, .. } = op {
        if *host == Harness::Codex && paths.codex_dir != paths.home.join(".codex") {
            cmd.env("CODEX_HOME", &paths.codex_dir);
        }
        if let Some(dir) = cwd {
            cmd.current_dir(dir);
        }
    }
    match &paths.claude_config_env {
        Some(dir) => cmd.env("CLAUDE_CONFIG_DIR", dir),
        None => cmd.env_remove("CLAUDE_CONFIG_DIR"),
    };
    let label = match op {
        CliOp::Add { name, json } => {
            cmd.args(["mcp", "add-json", "--scope", "user", name, json]);
            format!("claude mcp add {name}")
        }
        CliOp::Remove { name } => {
            cmd.args(["mcp", "remove", "--scope", "user", name]);
            format!("claude mcp remove {name}")
        }
        CliOp::PluginCli { host, args, .. } => {
            cmd.arg("plugin").args(args);
            format!("{} plugin {}", host.id(), args.join(" "))
        }
        CliOp::Configure { plugin, .. } => {
            cmd.args(["plugin", "configure", plugin, "--values-stdin"]);
            format!("claude plugin configure {plugin}")
        }
    };
    let stdin = match op {
        CliOp::Configure { values, .. } => Some(values.as_str()),
        _ => None,
    };
    let out = match output_with_stdin(&mut cmd, stdin) {
        Ok(o) => o,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(CliResult::Missing),
        Err(e) => {
            return Err(CliFail {
                line: format!("{label}: {e}"),
                why: e.to_string(),
            });
        }
    };
    if out.status.success() {
        return Ok(CliResult::Done);
    }
    let why = why(&out);
    Err(CliFail {
        line: format!("{label}: {why}"),
        why,
    })
}

/// True when the CLI's own words say the plugin or marketplace is not there: the word
/// `plugin` or `marketplace`, or a plugin id (`name@marketplace`, as OMP words it), comes
/// before a "not found" or "not installed" phrase. Anything
/// else (`node: command not found`, `settings file not found`) leaves the record in place.
fn says_absent(why: &str) -> bool {
    let text = why.to_lowercase();
    let subject = |end: usize| {
        let head = &text[..end];
        head.contains("plugin") || head.contains("marketplace") || head.contains('@')
    };
    [
        "not found",
        "not installed",
        "not be installed",
        "not configured",
    ]
    .iter()
    .filter_map(|phrase| text.find(phrase))
    .any(subject)
}

/// Applies a plan: all file writes in one commit, then removals, then links, then `claude`
/// calls. A failure in files or links rolls both back and leaves the state as loaded; a
/// failed `claude` call rolls nothing back and is not recorded. Returns the outcome and the
/// state to carry on with: the old state when `state.json` could not be written. A dry run
/// changes nothing.
///
/// The cache stamps are recorded whenever no item failed. `Refused` and `Skipped` notes do not
/// suppress them, so the session hook stays quiet; `vibe config status` and `sync` print those
/// notes on every run. A missing `claude` CLI is the exception for the MCP stamp: it stays at its
/// old value so `status` and the hook keep reporting Claude MCP out of date.
pub fn apply(
    paths: &Paths,
    proj: Projection,
    state: State,
    dry_run: bool,
    claude_bin: &str,
) -> (Outcome, State) {
    apply_before_cli(paths, proj, state, dry_run, claude_bin, |_| Ok(()))
}

/// Runs a preparation step after successful file and link projections but before host calls.
pub fn apply_before_cli(
    paths: &Paths,
    mut proj: Projection,
    state: State,
    dry_run: bool,
    claude_bin: &str,
    before_cli: impl FnOnce(&State) -> Result<(), String>,
) -> (Outcome, State) {
    let mut out = Outcome {
        notes: std::mem::take(&mut proj.notes),
        ..Outcome::default()
    };
    if dry_run {
        out.applied = proj
            .items
            .iter()
            .map(|i| format!("would {}", i.describe()))
            .collect();
        return (out, state);
    }
    for item in &proj.items {
        let target = match item {
            PlanItem::FileWrite { path, .. }
            | PlanItem::FileRemove { path, .. }
            | PlanItem::LinkCreate { path, .. }
            | PlanItem::LinkRemove { path, .. } => path,
            PlanItem::ClaudeCli { .. } => continue,
        };
        if let Err(e) = paths.guard_parent(target) {
            out.failed.push(e);
            return (out, state);
        }
    }
    if let Err(e) = verify_path(&paths.lock_file()) {
        out.failed.push(e);
        return (out, state);
    }
    let mut undo = Undo::default();
    let mut ok: BTreeSet<usize> = BTreeSet::new();
    let lock = paths.lock_file();

    refresh_path(&lock);
    if let Err(e) = file_stage(&proj.items, &mut undo, &mut ok, &mut out) {
        out.failed.push(e);
        out.failed.extend(undo.run());
        return (out, state);
    }
    refresh_path(&lock);
    if let Err(e) = link_stage(&proj, &mut undo, &mut ok, &mut out) {
        out.failed.push(e);
        out.failed.extend(undo.run());
        return (out, state);
    }

    let mut projected = state.clone();
    for (i, edit) in &proj.edits {
        if (*i == usize::MAX || ok.contains(i))
            && let OwnedEdit::Link {
                path,
                target,
                present,
            } = edit
        {
            projected.apply(OwnedEdit::Link {
                path: path.clone(),
                target: target.clone(),
                present: *present,
            });
        }
    }
    // Keep successful projections if preparation partially refreshed a host.
    // Other hosts may still proceed; the failed host remains pending for retry.
    let prepare_error = before_cli(&projected).err();
    let mut missing_noted = false;
    let mut broken: BTreeSet<Harness> = BTreeSet::new();
    if let Some(error) = prepare_error {
        // Restoring removed hub links keeps old cached packages usable if a
        // host could not refresh. Never remove newly created replacement links.
        for done in undo.links.iter().rev() {
            if let LinkDone::Removed { path, target } = done
                && fs::symlink_metadata(path).is_err_and(|e| e.kind() == ErrorKind::NotFound)
            {
                match links::create_link(path, target) {
                    Ok(()) => {
                        for (i, item) in proj.items.iter().enumerate() {
                            if matches!(item, PlanItem::LinkRemove { path: p, .. } if p == path) {
                                ok.remove(&i);
                                out.applied.retain(|line| line != &item.describe());
                            }
                        }
                    }
                    Err(e) => out.failed.push(e),
                }
            }
        }
        out.failed.push(error);
        broken.insert(Harness::Omp);
    }
    let mut gone: BTreeSet<Harness> = BTreeSet::new();
    let mut dead_dirs: BTreeSet<PathBuf> = BTreeSet::new();
    for (i, item) in proj.items.iter().enumerate() {
        let PlanItem::ClaudeCli { op } = item else {
            continue;
        };
        let plugin = match op {
            CliOp::PluginCli {
                host, on_failure, ..
            } => Some((*host, *on_failure)),
            _ => None,
        };
        if matches!(op, CliOp::Configure { .. }) {
            if let Err(e) = verify_path(&lock) {
                out.failed.push(e);
                return (out, state);
            }
            refresh_path(&lock);
            match run_cli(paths, claude_bin, op) {
                Ok(CliResult::Done) => {
                    ok.insert(i);
                    out.applied.push(item.describe());
                }
                Ok(CliResult::Missing | CliResult::NoDir(_)) => out.notes.push(Note::Info(
                    "claude: CLI not found \u{2014} plugin option not set".to_string(),
                )),
                Err(CliFail { line, .. }) => out.notes.push(Note::Info(format!(
                    "{line} \u{2014} option not set, no record written"
                ))),
            }
            continue;
        }
        // A plugin call is a chain: once one fails, the rest for that host would fail for the
        // same reason. A host whose CLI is missing at an uninstall has nothing left to run.
        if let Some((host, _)) = plugin {
            if broken.contains(&host) {
                continue;
            }
            if gone.contains(&host) {
                if matches!(plugin, Some((_, OnFailure::Fail))) {
                    broken.insert(host);
                    out.failed.push(format!(
                        "{}: CLI not found — pending action was not run",
                        host.id()
                    ));
                } else {
                    ok.insert(i);
                }
                continue;
            }
        }
        // A project whose repository is gone: its remaining calls have nowhere to run.
        if let CliOp::PluginCli {
            cwd: Some(dir),
            on_failure: OnFailure::GoneIfAbsent,
            ..
        } = op
            && dead_dirs.contains(dir)
        {
            ok.insert(i);
            continue;
        }
        if let Err(e) = verify_path(&lock) {
            out.failed.push(e);
            return (out, state);
        }
        refresh_path(&lock);
        match run_cli(paths, claude_bin, op) {
            Ok(CliResult::Done) => {
                ok.insert(i);
                out.applied.push(item.describe());
            }
            Ok(CliResult::NoDir(dir)) => match plugin {
                Some((host, OnFailure::GoneIfAbsent)) => {
                    // Only this project's record goes; the other records and the shared
                    // marketplace are still removed.
                    ok.insert(i);
                    if dead_dirs.insert(dir.clone()) {
                        out.notes.push(Note::Info(format!(
                            "{}: project {} no longer exists; project-scope plugin record dropped",
                            host.id(),
                            dir.display()
                        )));
                    }
                }
                Some((_, OnFailure::Continue)) => {
                    ok.insert(i);
                    out.notes.push(Note::Info(format!(
                        "project {} no longer exists \u{2014} continuing",
                        dir.display()
                    )));
                }
                Some((host, OnFailure::Fail)) => {
                    broken.insert(host);
                    out.failed.push(format!(
                        "{}: project {} no longer exists \u{2014} plugin not changed",
                        host.id(),
                        dir.display()
                    ));
                }
                None => {}
            },
            Ok(CliResult::Missing) => match plugin {
                Some((host, OnFailure::GoneIfAbsent)) => {
                    gone.insert(host);
                    ok.insert(i);
                    out.notes.push(Note::Info(format!(
                        "{}: CLI not found: plugin record dropped, remove manually if still present",
                        host.id()
                    )));
                }
                Some((host, _)) => {
                    broken.insert(host);
                    out.failed.push(format!(
                        "{id}: `{id}` CLI not found on PATH \u{2014} plugin not changed",
                        id = host.id()
                    ));
                }
                None if !missing_noted => {
                    missing_noted = true;
                    out.cli_missing = true;
                    out.notes.push(Note::Skipped(
                        "claude: CLI not found \u{2014} MCP not projected".to_string(),
                    ));
                }
                None => {}
            },
            Err(CliFail { line, why }) => match plugin {
                Some((_, OnFailure::Continue)) => {
                    // An upgrade removes what the old install left; it may be gone already.
                    ok.insert(i);
                    out.notes
                        .push(Note::Info(format!("{line} \u{2014} continuing")));
                }
                Some((_, OnFailure::GoneIfAbsent)) if says_absent(&why) => {
                    ok.insert(i);
                    out.notes
                        .push(Note::Info(format!("{line} \u{2014} already gone")));
                }
                Some((host, _)) => {
                    broken.insert(host);
                    out.failed.push(line);
                }
                None => {
                    broken.insert(Harness::Claude);
                    out.failed.push(line);
                }
            },
        }
    }

    if let Err(e) = verify_path(&lock) {
        out.failed.push(e);
        return (out, state);
    }
    for i in &ok {
        let host = match &proj.items[*i] {
            PlanItem::FileWrite { harness, path, .. }
            | PlanItem::FileRemove { harness, path, .. } => {
                if *harness == Harness::Claude
                    && !path.starts_with(&paths.claude_dir)
                    && path != &paths.claude_json
                {
                    None
                } else {
                    Some(*harness)
                }
            }
            PlanItem::LinkCreate { path, .. } | PlanItem::LinkRemove { path, .. }
                if path.starts_with(paths.claude_dir.join("skills")) =>
            {
                Some(Harness::Claude)
            }
            PlanItem::ClaudeCli {
                op: CliOp::PluginCli { host, .. },
            } => Some(*host),
            PlanItem::ClaudeCli { .. } => Some(Harness::Claude),
            _ => None,
        };
        if let Some(host) = host {
            out.host_changed.insert(host);
        } else if let PlanItem::LinkCreate { path, .. } | PlanItem::LinkRemove { path, .. } =
            &proj.items[*i]
        {
            if path.starts_with(&paths.agents_skills) {
                out.shared_skills_changed = true;
            }
        }
    }
    out.host_failed = broken;
    let loaded = state::to_value(&state);
    let old = state.clone();
    let mut new = state;
    for (i, edit) in proj.edits {
        if i == usize::MAX || ok.contains(&i) {
            new.apply(edit);
        }
    }
    if out.failed.is_empty()
        && let Some(stamp) = proj.stamp
    {
        new.store_hash = stamp.store_hash;
        if !out.cli_missing {
            new.mcp_hash = stamp.mcp_hash;
        }
    }
    if state::to_value(&new) != loaded && !save(paths, &new, &mut out) {
        out.host_failed.extend(out.host_changed.iter().copied());
        return (out, old);
    }
    (out, new)
}

/// Records `stamp` in `state` and saves it when that changes anything. Returns the state to
/// carry on with: the old one when `state.json` could not be written.
pub fn record_stamp(paths: &Paths, state: State, stamp: Stamp, out: &mut Outcome) -> State {
    let mut new = state.clone();
    new.store_hash = stamp.store_hash;
    new.mcp_hash = stamp.mcp_hash;
    if state::to_value(&new) == state::to_value(&state) || !save(paths, &new, out) {
        return state;
    }
    new
}

/// Writes `new` to `state.json` under the lock the caller holds. False when it failed (the
/// reason is in `out.failed`).
pub fn save(paths: &Paths, new: &State, out: &mut Outcome) -> bool {
    if let Err(e) =
        verify_path(&paths.lock_file()).and_then(|()| paths.guard_parent(&paths.state_file()))
    {
        out.failed.push(e);
        return false;
    }
    let PlanItem::FileWrite {
        path, bytes, show, ..
    } = state::save_plan(paths, new)
    else {
        return false;
    };
    let mut dirs = Vec::new();
    if let Err(e) = make_parent(&path, &mut dirs) {
        remove_dirs(&dirs);
        out.failed.push(format!("{show}: {e}"));
        return false;
    }
    let original = read_original(&path).unwrap_or(None);
    let write = Write {
        path,
        show,
        bytes,
        original,
    };
    if let Err(e) = commit(std::slice::from_ref(&write)) {
        remove_dirs(&dirs);
        out.failed.push(e);
        return false;
    }
    true
}

fn file_stage(
    items: &[PlanItem],
    undo: &mut Undo,
    ok: &mut BTreeSet<usize>,
    out: &mut Outcome,
) -> Result<(), String> {
    let mut writes: Vec<Write> = Vec::new();
    for (i, item) in items.iter().enumerate() {
        if let PlanItem::FileWrite {
            show, path, bytes, ..
        } = item
        {
            let staged =
                read_original(path).and_then(|o| make_parent(path, &mut undo.dirs).map(|()| o));
            let original = match staged {
                Ok(o) => o,
                Err(e) => {
                    remove_dirs(&undo.dirs);
                    undo.dirs.clear();
                    return Err(format!("{show}: {e}"));
                }
            };
            writes.push(Write {
                path: path.clone(),
                show: show.clone(),
                bytes: bytes.clone(),
                original,
            });
            ok.insert(i);
        }
    }
    if let Err(e) = commit(&writes) {
        remove_dirs(&undo.dirs);
        undo.dirs.clear();
        return Err(e);
    }
    undo.written = writes;
    for (i, item) in items.iter().enumerate() {
        let PlanItem::FileRemove { show, path, .. } = item else {
            continue;
        };
        match fs::symlink_metadata(path) {
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {}
            Err(e) => return Err(format!("{show}: {e}")),
            Ok(m) if m.file_type().is_symlink() => {
                let target = fs::read_link(path).map_err(|e| format!("{show}: {e}"))?;
                fs::remove_file(path).map_err(|e| format!("{show}: {e}"))?;
                undo.removed_links.push((path.clone(), target));
            }
            Ok(m) => {
                let original = fs::read(path).map_err(|e| format!("{show}: {e}"))?;
                fs::remove_file(path).map_err(|e| format!("{show}: {e}"))?;
                undo.removed.push((
                    Write {
                        path: path.clone(),
                        show: show.clone(),
                        bytes: original.clone(),
                        original: Some(original),
                    },
                    Some(m.permissions()),
                ));
            }
        }
        ok.insert(i);
    }
    for (i, item) in items.iter().enumerate() {
        if matches!(
            item,
            PlanItem::FileWrite { .. } | PlanItem::FileRemove { .. }
        ) && ok.contains(&i)
        {
            out.applied.push(item.describe());
        }
    }
    Ok(())
}

fn link_stage(
    proj: &Projection,
    undo: &mut Undo,
    ok: &mut BTreeSet<usize>,
    out: &mut Outcome,
) -> Result<(), String> {
    for (i, item) in proj.items.iter().enumerate() {
        match item {
            PlanItem::LinkCreate { path, target } => {
                if links::is_link_to(path, target) {
                    ok.insert(i);
                    continue;
                }
                if fs::symlink_metadata(path).is_ok() {
                    out.notes.push(Note::Skipped(format!(
                        "{} exists, not a vibe link \u{2014} skipped",
                        path.display()
                    )));
                    continue;
                }
                let dirs = created_dirs(proj, i);
                if let Err(e) = links::create_link(path, target) {
                    remove_dirs(&dirs);
                    return Err(format!("link {}: {e}", path.display()));
                }
                undo.links.push(LinkDone::Created {
                    path: path.clone(),
                    dirs,
                });
                ok.insert(i);
                out.applied.push(item.describe());
            }
            PlanItem::LinkRemove { path, target } => {
                if links::is_link_to(path, target) {
                    if let Err(e) = fs::remove_file(path) {
                        return Err(format!("unlink {}: {e}", path.display()));
                    }
                    undo.links.push(LinkDone::Removed {
                        path: path.clone(),
                        target: target.clone(),
                    });
                    out.applied.push(item.describe());
                } else if fs::symlink_metadata(path).is_ok() {
                    out.notes.push(Note::Kept(format!(
                        "{} is not a link to {} \u{2014} kept",
                        path.display(),
                        target.display()
                    )));
                }
                ok.insert(i);
            }
            _ => {}
        }
    }
    Ok(())
}

/// The directories the plan says `create_link` makes for item `i`.
fn created_dirs(proj: &Projection, i: usize) -> Vec<PathBuf> {
    proj.edits
        .iter()
        .filter_map(|(at, e)| match e {
            OwnedEdit::Created { path } if *at == i => Some(PathBuf::from(path)),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::says_absent;

    #[test]
    fn absent_means_the_plugin_or_marketplace_is_not_there() {
        // The real answers of claude, codex, droid and omp.
        for why in [
            "✘ Failed to uninstall plugin \"vibe@vibe\": Plugin \"vibe@vibe\" not found in installed plugins",
            "✘ Failed to remove marketplace: Marketplace 'nosuch' not found",
            "Error: marketplace `nosuch` is not configured or installed",
            "Error: Failed to uninstall plugin \"vibe@d1\". It may not be installed.",
            "Error: Marketplace \"nosuch\" not found",
            "\u{2718} vibe@vibe is not installed",
            "\u{2718} Failed to uninstall vibe@vibe: Error: Plugin \"vibe@vibe\" is not installed in project scope",
        ] {
            assert!(says_absent(why), "{why}");
        }
        for why in [
            "node: command not found",
            "settings file not found",
            "boom",
            "permission denied",
        ] {
            assert!(!says_absent(why), "{why}");
        }
    }
}
