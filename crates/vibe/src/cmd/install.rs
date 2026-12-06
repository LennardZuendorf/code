//! `vibe install`: store skeleton, hook registration, OpenCode plugin and the full projection.
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use vibe_core::dirs::Env;
use vibe_core::exit;
use vibe_core::json::{self, Object, Value};

use super::common::{self, Loaded};
use super::doctor::find_on_path;
pub use crate::adapters::marketplace::SetChoice;
use crate::adapters::plugin::{self, PluginTarget};
use crate::adapters::{self, Ctx, Mode, enabled_harnesses, marketplace};
use crate::exec::{self, Outcome};
use crate::localstate::{self, Kind, LocalState, Record};
pub use crate::paths::Scope;
use crate::paths::{Harness, Paths};
use crate::payload;
use crate::plan::{Note, OwnedEdit, PlanItem, Projection, json_file_item};
use crate::state::{State, plugin_key};
use crate::store::{self, Store, init, skills};
use crate::{legacy, links, repoinit};

/// What `vibe install` was asked to do.
#[derive(Clone, Debug, Default)]
pub struct InstallOpts {
    /// The harnesses to wire, detected or not; `None` means the detected ones (configuration
    /// directory present or CLI on `PATH`).
    pub harnesses: Option<Vec<Harness>>,
    /// The directory holding vibe's own skills; `None` falls back to `$VIBE_TOOLKIT`, then to
    /// a search around the binary.
    pub toolkit: Option<PathBuf>,
    /// Show the plan without writing.
    pub dry_run: bool,
    /// Where the plugin goes: the user's scope, or the project scope of one repository. The
    /// store is global either way; a repository also gets its init, see [`crate::repoinit`].
    pub scope: Scope,
    /// True when host flags named `harnesses`: a missing host CLI is then an error for that
    /// host, not a skip.
    pub explicit: bool,
    /// The plugins to install from the official marketplace; `Default` defers to `store.json`
    /// and then the host's own set.
    pub plugins: SetChoice,
}

/// The hosts `vibe install` acts on, and whether the user named them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostSel {
    /// The selected hosts, in canonical order, without duplicates.
    pub hosts: Vec<Harness>,
    /// True when host flags named them: a missing CLI is then an error, not a skip.
    pub explicit: bool,
}

/// Picks the hosts: the named `flags`; else every host with `--all`; else the detected ones
/// (CLI on `PATH` or configuration directory present). `--all` is not `explicit`, so a host
/// without its CLI is skipped with a note, see [`check_cli`].
pub fn resolve_hosts(
    paths: &Paths,
    flags: &[Harness],
    all: bool,
    which: &dyn Fn(&str) -> bool,
) -> HostSel {
    let pick = |keep: &dyn Fn(Harness) -> bool| -> Vec<Harness> {
        Harness::ALL.into_iter().filter(|h| keep(*h)).collect()
    };
    if !flags.is_empty() {
        return HostSel {
            hosts: pick(&|h| flags.contains(&h)),
            explicit: true,
        };
    }
    if all {
        return HostSel {
            hosts: Harness::ALL.to_vec(),
            explicit: false,
        };
    }
    HostSel {
        hosts: pick(&|h| which(h.id()) || adapters::config_dir(paths, h).is_dir()),
        explicit: false,
    }
}

/// The selected hosts split by whether their CLI is on `PATH`.
#[derive(Debug, Default)]
pub struct CliCheck {
    /// Hosts whose CLI was found.
    pub ready: Vec<Harness>,
    /// One skip note per auto-selected host without its CLI.
    pub notes: Vec<Note>,
    /// One error per explicitly named host without its CLI.
    pub errors: Vec<String>,
}

/// Checks the CLI of each selected host.
pub fn check_cli(sel: &HostSel, which: &dyn Fn(&str) -> bool) -> CliCheck {
    let mut check = CliCheck::default();
    for h in &sel.hosts {
        if which(h.id()) {
            check.ready.push(*h);
        } else if sel.explicit {
            check
                .errors
                .push(format!("{id}: `{id}` CLI not found on PATH", id = h.id()));
        } else {
            check.notes.push(Note::Skipped(format!(
                "{id}: `{id}` CLI not found on PATH",
                id = h.id()
            )));
        }
    }
    check
}

/// The nearest ancestor of `from` (itself included) holding a `.git` entry.
fn git_root(from: &Path) -> Option<PathBuf> {
    from.ancestors()
        .find(|a| a.join(".git").exists())
        .map(Path::to_path_buf)
}

/// Resolves `--global` / `--local [DIR]`: `None` is global; `Some(None)` is the git root of
/// `cwd`; `Some(Some(dir))` is `dir`, made absolute against `cwd`.
pub fn resolve_scope(local: Option<Option<&Path>>, cwd: &Path) -> Result<Scope, String> {
    match local {
        None => Ok(Scope::Global),
        Some(Some(dir)) => Ok(Scope::Local(cwd.join(dir))),
        Some(None) => git_root(cwd).map(Scope::Local).ok_or_else(|| {
            format!(
                "--local: no git repository above {}; pass --local DIR",
                cwd.display()
            )
        }),
    }
}

/// The directories a toolkit must hold, which are not one-for-one with the skill names: the
/// flow skill keeps the legacy `vibe` path (the parity corpus and the engine read it there),
/// so the root `vibe` skill installs beside it as `vibe-root`. The name each `SKILL.md`
/// declares is what the host shows; this list only proves a directory is a complete toolkit.
const TOOLKIT_DIRS: [&str; 6] = ["vibe", "vibe-root", "spec", "review", "task", "config"];

fn is_toolkit(dir: &Path) -> bool {
    TOOLKIT_DIRS
        .iter()
        .all(|name| dir.join(name).join("SKILL.md").is_file())
}

fn resolve(dir: &Path, notes: &mut Vec<Note>) -> Option<PathBuf> {
    if is_toolkit(dir)
        && let Ok(canon) = fs::canonicalize(dir)
    {
        return Some(canon);
    }
    notes.push(Note::Info(format!(
        "toolkit not found at {}",
        dir.display()
    )));
    None
}

/// Finds the toolkit: the flag, else `$VIBE_TOOLKIT` (neither falls back to a search), else
/// the first match among the ancestors of the running binary.
fn find_toolkit(flag: Option<&Path>, env: &Env, notes: &mut Vec<Note>) -> Option<PathBuf> {
    if let Some(dir) = flag {
        return resolve(dir, notes);
    }
    if let Some(dir) = env.var("VIBE_TOOLKIT") {
        return resolve(Path::new(dir), notes);
    }
    let exe = std::env::current_exe().ok()?;
    let exe = fs::canonicalize(&exe).unwrap_or(exe);
    exe.ancestors().skip(1).take(4).find_map(|a| {
        [
            a.to_path_buf(),
            a.join("skills"),
            a.join(".agents").join("skills"),
        ]
        .into_iter()
        .find(|c| is_toolkit(c))
        .and_then(|c| fs::canonicalize(c).ok())
    })
}

fn add_source(obj: &mut Object, toolkit: &str) {
    if obj.get("skills").is_none() {
        obj.insert("skills", Value::Object(Object::new()));
    }
    let Some(skills) = obj.get_mut("skills").and_then(Value::as_object_mut) else {
        return;
    };
    if skills.get("sources").is_none() {
        skills.insert("sources", Value::Array(Vec::new()));
    }
    if let Some(Value::Array(list)) = skills.get_mut("sources") {
        list.push(Value::str(toolkit));
    }
}

/// Plans the `store.json` edit that lists `toolkit`; folded into the pending skeleton write
/// when the file does not exist yet.
fn plan_source(ctx: &Ctx, toolkit: &Path, pending: &mut [PlanItem], out: &mut Projection) {
    let shown = toolkit.display().to_string();
    let path = ctx.paths.store_json();
    for item in pending.iter_mut() {
        if let PlanItem::FileWrite { path: p, bytes, .. } = item
            && *p == path
        {
            let text = String::from_utf8_lossy(bytes).into_owned();
            if let Ok(mut obj) = json::parse_object_or_empty(&text) {
                add_source(&mut obj, &shown);
                *bytes = json::to_pretty(&Value::Object(obj)).into_bytes();
            }
            return;
        }
    }
    out.merge(json_file_item(ctx, Harness::Claude, &path, |obj| {
        add_source(obj, &shown);
    }));
}

fn missing_dirs(path: &Path, seen: &mut BTreeSet<PathBuf>) -> Vec<PathBuf> {
    let Some(parent) = path.parent() else {
        return Vec::new();
    };
    let mut missing: Vec<PathBuf> = parent
        .ancestors()
        .take_while(|a| !a.as_os_str().is_empty() && !a.exists())
        .filter(|a| seen.insert(a.to_path_buf()))
        .map(Path::to_path_buf)
        .collect();
    missing.reverse();
    missing
}

/// Records every directory the file writes will create.
fn record_created_dirs(proj: &mut Projection) {
    let mut seen = BTreeSet::new();
    let mut edits = Vec::new();
    for (i, item) in proj.items.iter().enumerate() {
        if let PlanItem::FileWrite { path, .. } = item {
            for dir in missing_dirs(path, &mut seen) {
                edits.push((
                    i,
                    OwnedEdit::Created {
                        path: dir.display().to_string(),
                    },
                ));
            }
        }
    }
    proj.edits.extend(edits);
}

/// The harnesses `install` wires by default: the configuration directory exists or the CLI
/// (named like the harness id) is on `PATH`.
fn detect(paths: &Paths, env: &Env) -> Vec<Harness> {
    resolve_hosts(paths, &[], false, &|name| {
        find_on_path(name, env.var("PATH")).is_some()
    })
    .hosts
}

struct Planned {
    proj: Projection,
    made_dir: Option<PathBuf>,
    notes: Vec<Note>,
}

/// Plans the toolkit's `store.json` entry and returns the store with the toolkit's skills
/// discovered, so the projection sees them.
fn with_toolkit(
    paths: &Paths,
    state: &State,
    mut store: Store,
    toolkit: &Path,
    bin: &Path,
    proj: &mut Projection,
) -> Store {
    let listed = store
        .config
        .skill_sources
        .iter()
        .any(|s| s == toolkit || fs::canonicalize(s).ok().as_deref() == Some(toolkit));
    if listed {
        return store;
    }
    let json = paths.store_json();
    if fs::symlink_metadata(&json).is_ok_and(|m| m.file_type().is_symlink()) {
        proj.notes.push(Note::Info(format!(
            "toolkit not added: {} is a symlink \u{2014} add {} to skills.sources by hand",
            json.display(),
            toolkit.display()
        )));
        return store;
    }
    let mut source_plan = Projection::default();
    {
        let ctx = Ctx {
            paths,
            store: &store,
            state,
            vibe_bin: bin,
            mode: Mode::Sync,
            harnesses: &[],
        };
        plan_source(&ctx, toolkit, &mut proj.items, &mut source_plan);
    }
    proj.merge(source_plan);
    store.config.skill_sources.push(toolkit.to_path_buf());
    let mut sources = vec![paths.store_skills()];
    sources.extend(store.config.skill_sources.iter().cloned());
    (store.skills, store.shadowed) = skills::discover(&sources);
    store
}

/// The hosts to wire, with the notes and errors the selection produced.
struct Selected {
    harnesses: Vec<Harness>,
    notes: Vec<Note>,
    errors: Vec<String>,
    /// Claude was selected but its CLI is missing: its MCP servers were not projected.
    claude_skipped: bool,
}

/// Picks the hosts: the named ones, else the detected ones, minus those switched off in
/// `store.json`. A host that installs through its own plugin CLI, and Hermes (an agent whose
/// CLI is gone has no use for hooks in its config), needs its CLI on `PATH`: named without it
/// is an error for that host (the others still proceed), detected without it is skipped with
/// a note. OpenCode lays a file down itself and is not gated.
fn select(paths: &Paths, opts: &InstallOpts, store: &Store, claude_bin: &str) -> Selected {
    let env = Env::from_process();
    let which = |name: &str| {
        let name = if name == "claude" { claude_bin } else { name };
        find_on_path(name, env.var("PATH")).is_some()
    };
    let detected = detect(paths, &env);
    let filter = opts.harnesses.as_deref().unwrap_or(&detected);
    let wanted = enabled_harnesses(paths, store, Some(filter), false);
    let mut notes = Vec::new();
    if opts.harnesses.is_none() {
        for h in Harness::ALL {
            if !detected.contains(&h) && store.config.enabled.get(&h).copied().unwrap_or(true) {
                notes.push(Note::Info(format!(
                    "{id}: not detected \u{2014} pass --{id} to wire it",
                    id = h.id()
                )));
            }
        }
    }
    let (gated, free): (Vec<Harness>, Vec<Harness>) = wanted
        .into_iter()
        .partition(|h| plugin::has_plugin_cli(*h) || *h == Harness::Hermes);
    let gated_has_claude = gated.contains(&Harness::Claude);
    let check = check_cli(
        &HostSel {
            hosts: gated,
            explicit: opts.explicit,
        },
        &which,
    );
    notes.extend(check.notes);
    let claude_skipped = gated_has_claude && !check.ready.contains(&Harness::Claude);
    let mut harnesses = check.ready;
    harnesses.extend(free);
    harnesses.sort();
    Selected {
        harnesses,
        notes,
        errors: check.errors,
        claude_skipped,
    }
}

fn plan(
    paths: &Paths,
    opts: &InstallOpts,
    state: &State,
    mut store: Store,
    bin: &Path,
    harnesses: &[Harness],
    target: &PluginTarget,
) -> Result<Planned, String> {
    let files = init::init_files(paths, None)?;
    let mut notes = Vec::new();
    let toolkit = find_toolkit(opts.toolkit.as_deref(), &Env::from_process(), &mut notes);
    let mut proj = Projection::default();
    let mut made_dir = None;
    for f in &files {
        let Some(bytes) = &f.bytes else {
            made_dir = Some(f.path.clone());
            continue;
        };
        if f.path == paths.store_agents()
            && let Ok(text) = String::from_utf8(bytes.clone())
            && !text.trim().is_empty()
        {
            store.instructions = Some(text);
        }
        let shown = f.path.display().to_string();
        proj.edits.push((
            proj.items.len(),
            OwnedEdit::Created {
                path: shown.clone(),
            },
        ));
        proj.items.push(PlanItem::FileWrite {
            harness: Harness::Claude,
            show: shown,
            path: f.path.clone(),
            bytes: bytes.clone(),
        });
    }
    if let Some(t) = &toolkit {
        store = with_toolkit(paths, state, store, t, bin, &mut proj);
    }
    let loaded = Loaded {
        state: state.clone(),
        store,
    };
    {
        let ctx = Ctx {
            paths,
            store: &loaded.store,
            state: &loaded.state,
            vibe_bin: bin,
            mode: Mode::Install,
            harnesses,
        };
        for h in harnesses {
            proj.merge(marketplace::plan_install(&ctx, *h, target, &opts.plugins));
            if plugin::has_plugin_cli(*h) {
                proj.merge(plugin::plan_install(&ctx, *h, target));
            } else if *h == Harness::Hermes {
                // One plan for the profile's config.yaml: hooks, hub and servers together.
                proj.merge(adapters::hermes::plan_install(&ctx, &target.scope));
            } else if *h == Harness::Opencode {
                // No plugin CLI takes a local directory: vibe lays the plugin file down.
                proj.merge(adapters::opencode::plan_install(&ctx, &target.scope));
            } else {
                proj.merge(adapters::plan_hook_install(&ctx, *h));
            }
        }
    }
    proj.merge(common::project_set(
        paths,
        &loaded,
        bin,
        Mode::Install,
        harnesses,
    ));
    record_created_dirs(&mut proj);
    notes.extend(loaded.store.notes.iter().cloned().map(Note::Info));
    Ok(Planned {
        proj,
        made_dir,
        notes,
    })
}

/// The `vibe-spec` and `vibe-flow` links beside the running binary.
const MULTICALL: [&str; 2] = ["vibe-spec", "vibe-flow"];

/// True when a file can be created in `dir`: tried with a probe file that is removed again.
fn writable(dir: &Path) -> bool {
    let probe = dir.join(format!(".vibe-probe-{}", std::process::id()));
    match fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&probe)
    {
        Ok(_) => fs::remove_file(&probe).is_ok(),
        Err(_) => false,
    }
}

/// Plans the multicall links beside the real path of the running binary: absent ones are
/// created and recorded; a name that is already something else is kept and noted. Nothing is
/// planned beside a build-directory binary or in a directory vibe cannot write. Returns the
/// directory the executor must be allowed to write in.
fn plan_multicall(
    state: &State,
    dry_run: bool,
    proj: &mut Projection,
    notes: &mut Vec<Note>,
) -> Option<PathBuf> {
    if !cfg!(unix) {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let exe = fs::canonicalize(&exe).unwrap_or(exe);
    if common::in_build_dir(&exe) {
        return None;
    }
    let dir = exe.parent()?.to_path_buf();
    let target = PathBuf::from(exe.file_name()?);
    let mut todo = Vec::new();
    for name in MULTICALL {
        let link = dir.join(name);
        let shown = link.display().to_string();
        let owned = state
            .owned
            .links
            .iter()
            .any(|(p, t)| *p == shown && Path::new(t) == target);
        if owned && links::is_link_to(&link, &target) {
            continue;
        }
        // A link the bootstrapper made (or any link that already resolves to this binary) is
        // satisfied: it stays bootstrapper-owned, unrecorded, and needs no note.
        if fs::symlink_metadata(&link).is_ok_and(|m| m.file_type().is_symlink())
            && fs::canonicalize(&link).is_ok_and(|p| p == exe)
        {
            continue;
        }
        if fs::symlink_metadata(&link).is_ok() {
            notes.push(Note::Kept(format!(
                "{shown} exists and vibe did not create it \u{2014} not replaced"
            )));
            continue;
        }
        todo.push(link);
    }
    if todo.is_empty() {
        return None;
    }
    if !dry_run && !writable(&dir) {
        notes.push(Note::Skipped(format!(
            "{} is not writable \u{2014} vibe-spec and vibe-flow not linked",
            dir.display()
        )));
        return None;
    }
    for link in todo {
        let at = proj.items.len();
        proj.edits.push((
            at,
            OwnedEdit::Link {
                path: link.display().to_string(),
                target: target.display().to_string(),
                present: true,
            },
        ));
        proj.items.push(PlanItem::LinkCreate {
            path: link,
            target: target.clone(),
        });
    }
    Some(dir)
}

/// What the local pass planned, kept for the records once the run is over.
struct LocalRun {
    expect: Vec<Record>,
    removed: Vec<PathBuf>,
}

/// Plans the repository part of a `--local` install: the legacy migration, then the init.
fn plan_local(paths: &Paths, repo: &Path, proj: &mut Projection) -> LocalRun {
    let (items, notes) = legacy::plan(repo);
    let removed = legacy::removed_paths(&items);
    proj.merge(Projection {
        items,
        notes,
        ..Projection::default()
    });
    let init = repoinit::plan(paths, repo);
    proj.merge(init.proj);
    proj.notes.push(Note::Info(
        "--local: the global store is ensured and projected as well; your own config applies"
            .to_string(),
    ));
    LocalRun {
        expect: init.expect,
        removed,
    }
}

/// The records a plugin install of the selected hosts left in `state` for `repo`.
fn plugin_records(state: &State, harnesses: &[Harness], repo: &Path) -> Vec<Record> {
    let mut out = Vec::new();
    for h in harnesses {
        let key = plugin_key(*h, Some(repo));
        let id = h.id();
        if plugin::has_plugin_cli(*h) {
            if *h == Harness::Codex {
                let block = plugin::codex_block_key(repo);
                if state.targets.contains_key(&block) {
                    out.push(Record::global(Kind::Config, id, &block));
                }
            } else if state
                .owned
                .plugin_actions
                .get(&key)
                .is_some_and(|a| a.installed)
            {
                out.push(Record::global(Kind::Plugin, id, &key));
            }
        } else if *h == Harness::Opencode && state.owned.plugins.contains_key(&key) {
            out.push(Record::global(Kind::File, id, &key));
        }
    }
    out
}

/// Keeps `<repo>/.vibe/install-state.json` in step with what holds on disk now: every
/// expected record that holds is added, nothing is dropped. Returns the line to print when it
/// was written.
fn record_local(
    paths: &Paths,
    repo: &Path,
    run: &LocalRun,
    state: &State,
    harnesses: &[Harness],
) -> Result<Option<String>, String> {
    let before = localstate::load(paths, repo)?;
    let mut after = before.clone().unwrap_or_default();
    for rec in &run.expect {
        if repoinit::holds(repo, rec) {
            after.add(rec.clone());
        }
    }
    for rec in plugin_records(state, harnesses, repo) {
        after.add(rec);
    }
    seal_created(repo, &after);
    if after.records.is_empty() || before.as_ref() == Some(&after) {
        return Ok(None);
    }
    localstate::save(paths, repo, &after)?;
    Ok(Some(format!("wrote {}", localstate::file(repo).display())))
}

/// A file vibe just created is written private by the atomic writer; a repository file is
/// meant to be readable.
fn seal_created(repo: &Path, state: &LocalState) {
    #[cfg(unix)]
    for rec in state.records.iter().filter(|r| r.created) {
        use std::os::unix::fs::PermissionsExt;
        if let Some(rel) = &rec.path {
            let path = repo.join(rel);
            if fs::metadata(&path).is_ok_and(|m| m.permissions().mode() & 0o777 == 0o600) {
                let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o644));
            }
        }
    }
    #[cfg(not(unix))]
    let _ = (repo, state);
}

fn run(paths: &Paths, opts: &InstallOpts, claude_bin: &str) -> Result<Outcome, String> {
    let mut scoped = paths.clone();
    if let Scope::Local(repo) = &opts.scope {
        scoped = scoped.with_root(repo);
    }
    let Loaded { state, store } = common::load(paths)?;
    let bin = common::vibe_bin()?;
    let Selected {
        harnesses,
        notes: select_notes,
        errors,
        claude_skipped,
    } = select(paths, opts, &store, claude_bin);
    let version = env!("CARGO_PKG_VERSION");
    let mut fresh_dirs = Vec::new();
    let dir = if !opts.dry_run && harnesses.iter().any(|h| plugin::has_plugin_cli(*h)) {
        // Directories the materialization will create: recorded as created, so uninstall
        // removes them when they are empty again.
        fresh_dirs = missing_dirs(
            &paths.plugins_dir().join(version).join("marketplace"),
            &mut BTreeSet::new(),
        );
        payload::materialize(paths, &bin, version)?
    } else {
        paths.plugins_dir().join(version)
    };
    let target = PluginTarget {
        dir,
        version: version.to_string(),
        scope: opts.scope.clone(),
    };
    let Planned {
        mut proj,
        made_dir,
        notes: planned_notes,
    } = plan(&scoped, opts, &state, store, &bin, &harnesses, &target)?;
    proj.edits.extend(fresh_dirs.iter().map(|d| {
        (
            usize::MAX,
            OwnedEdit::Created {
                path: d.display().to_string(),
            },
        )
    }));
    let mut notes = select_notes;
    notes.extend(planned_notes);
    let local = match &opts.scope {
        Scope::Local(repo) => Some((repo.clone(), plan_local(&scoped, repo, &mut proj))),
        Scope::Global => None,
    };
    if let Some(dir) = plan_multicall(&state, opts.dry_run, &mut proj, &mut notes) {
        scoped = scoped.with_root(&dir);
    }
    if common::in_build_dir(&bin) {
        notes.push(Note::Info(format!(
            "hook binary {} is inside a build directory \u{2014} re-run vibe install after installing vibe on PATH",
            bin.display()
        )));
    }
    if let Some(dir) = &made_dir
        && !opts.dry_run
    {
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        proj.edits.push((
            usize::MAX,
            OwnedEdit::Created {
                path: dir.display().to_string(),
            },
        ));
    }
    let (mut outcome, new_state) = exec::apply(&scoped, proj, state, opts.dry_run, claude_bin);
    if !outcome.failed.is_empty()
        && let Some(dir) = &made_dir
    {
        let _ = fs::remove_dir(dir);
    }
    if let Some((repo, run)) = &local
        && !opts.dry_run
    {
        if outcome.failed.is_empty() {
            legacy::prune_emptied(repo, &run.removed);
        }
        match record_local(&scoped, repo, run, &new_state, &harnesses) {
            Ok(Some(line)) => outcome.applied.push(line),
            Ok(None) => {}
            Err(e) => outcome.failed.push(e),
        }
    }
    if !opts.dry_run && outcome.failed.is_empty() && opts.harnesses.is_none() {
        let store = store::load(paths)?;
        let mcp_hash = if outcome.cli_missing || claude_skipped {
            new_state.mcp_hash.clone()
        } else {
            common::mcp_hash(paths)
        };
        let stamp = common::stamp(paths, &store, mcp_hash);
        exec::record_stamp(&scoped, new_state, stamp, &mut outcome);
    }
    outcome.notes.extend(notes);
    outcome.failed.extend(errors);
    Ok(outcome)
}

/// Runs `vibe install`. Exit 1 when something failed, a target was refused or another run
/// holds the lock. A dry run reads only: it takes no lock and creates no directory.
pub fn install(
    paths: &Paths,
    opts: InstallOpts,
    claude_bin: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    if let Scope::Local(dir) = &opts.scope
        && !dir.is_dir()
    {
        let _ = writeln!(err, "vibe: --local {}: not a directory", dir.display());
        return exit::USAGE;
    }
    let work = || run(paths, &opts, claude_bin);
    let result = if opts.dry_run {
        Ok(Some(work()))
    } else {
        exec::with_lock(paths, work)
    };
    common::finish(result, opts.dry_run, false, out, err)
}
