//! `vibe uninstall`: remove what the recorded state says vibe created.
use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use super::common;
use crate::adapters::claude::{self, Reversal};
use crate::adapters::{self, Ctx, Mode, opencode, plugin};
use crate::exec::{self, Outcome};
use crate::localstate::{self, Kind, LocalState, Record};
use crate::paths::{Harness, Paths};
use crate::plan::{Note, OwnedEdit, PlanItem, Projection};
use crate::repoinit;
use crate::state;
use crate::store::Store;

/// The hosts a global uninstall reverses, and whether that is every host that has records.
struct Selection {
    /// The hosts whose recorded actions are reversed.
    hosts: Vec<Harness>,
    /// True when no other host has records of its own: the shared records (links, created
    /// paths, the marketplace directories, `state.json`) go as well.
    full: bool,
}

/// The hosts that share the skills hub in `~/.agents/skills`.
const HUB_HOSTS: [Harness; 5] = [
    Harness::Codex,
    Harness::Opencode,
    Harness::Droid,
    Harness::Omp,
    Harness::Hermes,
];

/// Picks the hosts from the named ones. Nothing named means every host. A named host that
/// has no records is left out (the caller says so): uninstall reverses recorded actions only.
fn select(state: &state::State, named: &[Harness]) -> Selection {
    let hosts: Vec<Harness> = if named.is_empty() {
        Harness::ALL.to_vec()
    } else {
        Harness::ALL
            .into_iter()
            .filter(|h| named.contains(h) && state.host_records(*h))
            .collect()
    };
    let full = named.is_empty()
        || Harness::ALL
            .iter()
            .all(|h| hosts.contains(h) || !state.host_records(*h));
    Selection { hosts, full }
}

/// True when the recorded link `path` goes with the selection: a partial run takes only the
/// links of the selected hosts. Claude's own skills directory belongs to Claude; the shared
/// hub goes when no host outside the selection still uses it; the multicall links go only with
/// a full run.
fn link_goes(paths: &Paths, state: &state::State, sel: &Selection, path: &str) -> bool {
    if sel.full {
        return true;
    }
    let Some(dir) = Path::new(path).parent() else {
        return false;
    };
    if dir == paths.claude_dir.join("skills") {
        return sel.hosts.contains(&Harness::Claude);
    }
    dir == paths.agents_skills
        && HUB_HOSTS
            .iter()
            .all(|h| sel.hosts.contains(h) || !state.host_records(*h))
}

fn plan(paths: &Paths, state: &state::State, bin: &Path, sel: &Selection) -> Projection {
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
    for h in &sel.hosts {
        proj.merge(adapters::plan_uninstall(&ctx, *h));
    }
    for (path, target) in &state.owned.links {
        if !link_goes(paths, state, sel, path) {
            continue;
        }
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

/// The marketplace directories vibe laid down that no remaining plugin record points at: the
/// direct children of `<data>/plugins` that carry the marketplace manifest. Found by
/// scanning, not only through the records, so a directory left by a failed `marketplace add`
/// or by an older version is removed too. A `<data>/plugins` that is not a real directory is
/// refused.
fn stale_marketplaces(paths: &Paths, remaining: &BTreeSet<String>) -> Result<Vec<PathBuf>, String> {
    let base = paths.plugins_dir();
    match fs::symlink_metadata(&base) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", base.display())),
        Ok(m) if m.is_dir() => {}
        Ok(_) => {
            return Err(format!(
                "{}: not a real directory \u{2014} marketplaces not removed",
                base.display()
            ));
        }
    }
    let entries = fs::read_dir(&base).map_err(|e| format!("{}: {e}", base.display()))?;
    let mut dirs: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()))
        .filter(|p| {
            fs::symlink_metadata(p.join(".claude-plugin").join("marketplace.json"))
                .is_ok_and(|m| m.is_file())
        })
        .filter(|p| !remaining.contains(&p.display().to_string()))
        .collect();
    dirs.sort();
    Ok(dirs)
}

/// The marketplace directories that the plugin records still left in `state` point at.
/// A versioned payload may hold runtime left by a legacy installation.
fn contains_legacy_runtime(dir: &Path) -> bool {
    ["claude", "codex", "droid", "omp"].iter().any(|host| {
        let legacy = dir.join(host).join("skills/vibe");
        ["state.json", "evidence"]
            .iter()
            .any(|name| fs::symlink_metadata(legacy.join(name)).is_ok())
    })
}

fn referenced(state: &state::State, going: &[Harness]) -> BTreeSet<String> {
    state
        .owned
        .plugin_actions
        .iter()
        .filter(|(k, _)| !going.iter().any(|h| state::is_host_key(k, *h)))
        .map(|(_, a)| a.marketplace_dir.clone())
        .collect()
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
/// outside the configuration roots; the directory of a recorded checkout-parent block too.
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
    for rec in state.owned.blocks.values() {
        if let Some(dir) = Path::new(&rec.file).parent() {
            scoped = scoped.with_root(dir);
        }
    }
    scoped
}

/// True when planning refused a target. The run stops before it writes or calls a host, so the
/// records stay and a re-run, once the target is repaired, does the whole job.
fn holds_refusal(proj: &Projection) -> bool {
    proj.notes.iter().any(|n| matches!(n, Note::Refused(_)))
}

fn ids(hosts: &[Harness]) -> String {
    hosts.iter().map(|h| h.id()).collect::<Vec<_>>().join(", ")
}

fn run(
    paths: &Paths,
    named: &[Harness],
    dry_run: bool,
    claude_bin: &str,
) -> Result<Outcome, String> {
    let state = state::load(paths)?;
    if state.record_count() == 0 {
        return Err(format!(
            "{}: no records \u{2014} refusing to claim a clean restore; if nothing is installed, remove the file by hand",
            paths.state_file().display()
        ));
    }
    let sel = select(&state, named);
    let unrecorded: Vec<Harness> = named
        .iter()
        .copied()
        .filter(|h| !sel.hosts.contains(h))
        .collect();
    let mut notes = Vec::new();
    if !unrecorded.is_empty() {
        notes.push(Note::Info(format!(
            "nothing installed for {}",
            ids(&unrecorded)
        )));
    }
    if sel.hosts.is_empty() {
        return Ok(Outcome {
            notes,
            ..Outcome::default()
        });
    }
    let paths = &with_link_dirs(paths, &state);
    let bin = common::vibe_bin().unwrap_or_default();
    let proj = plan(paths, &state, &bin, &sel);
    if !dry_run && holds_refusal(&proj) {
        return Ok(Outcome {
            notes: [notes, proj.notes].concat(),
            ..Outcome::default()
        });
    }
    let created = state.owned.created.clone();
    let predicted = dry_run.then(|| {
        let omp_receipt_remains =
            proj.edits
                .iter()
                .fold(
                    state.owned.omp_official_marketplace,
                    |owned, (_, edit)| match edit {
                        OwnedEdit::OmpOfficialMarketplace { owned } => *owned,
                        _ => owned,
                    },
                );
        (
            dirs_to_remove(paths, &created, &proj),
            referenced(&state, &sel.hosts),
            omp_receipt_remains,
        )
    });
    let (mut outcome, after) = exec::apply(paths, proj, state, dry_run, claude_bin);
    outcome.notes.extend(notes);
    let state_line = format!("remove {}", paths.state_file().display());
    if let Some((would_remove, remaining, omp_receipt_remains)) = predicted {
        let market = stale_marketplaces(paths, &remaining)?;
        for dir in market {
            if contains_legacy_runtime(&dir) {
                outcome.notes.push(Note::Kept(format!(
                    "{} (legacy flow runtime)",
                    dir.display()
                )));
            } else {
                outcome
                    .applied
                    .push(format!("would remove {}", dir.display()));
            }
        }
        outcome
            .applied
            .extend(would_remove.into_iter().map(|l| format!("would {l}")));
        if sel.full && !omp_receipt_remains {
            outcome.applied.push(format!("would {state_line}"));
        }
        return Ok(outcome);
    }
    let refused = outcome.notes.iter().any(|n| matches!(n, Note::Refused(_)));
    if !outcome.failed.is_empty() || refused {
        return Ok(outcome);
    }
    vibe_core::lock::verify_path(&paths.lock_file())?;
    let remaining = referenced(&after, &[]);
    for dir in stale_marketplaces(paths, &remaining)? {
        if contains_legacy_runtime(&dir) {
            outcome.notes.push(Note::Kept(format!(
                "{} (legacy flow runtime)",
                dir.display()
            )));
            continue;
        }
        fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        outcome.applied.push(format!("remove {}", dir.display()));
    }
    // `<data>/plugins` is vibe's own directory: it goes once nothing is left in it.
    if fs::remove_dir(paths.plugins_dir()).is_ok() {
        outcome
            .applied
            .push(format!("remove {}", paths.plugins_dir().display()));
    }
    vibe_core::lock::verify_path(&paths.lock_file())?;
    outcome.applied.extend(remove_created_dirs(paths, &created));
    vibe_core::lock::verify_path(&paths.lock_file())?;
    if sel.full && !after.owned.omp_official_marketplace {
        fs::remove_file(paths.state_file())
            .map_err(|e| format!("{}: {e}", paths.state_file().display()))?;
        outcome.applied.push(state_line);
    } else {
        // Other hosts stay installed: keep their records, forget the paths that are gone.
        let mut rest = after;
        rest.owned
            .created
            .retain(|p| fs::symlink_metadata(p).is_ok());
        if !exec::save(paths, &rest, &mut outcome) {
            return Ok(outcome);
        }
    }
    Ok(outcome)
}

/// Runs `vibe uninstall [hosts]`. The plan comes from `state.json` alone; the store directory
/// is never touched, and neither is the state directory: it keeps its (released) lock file.
/// Nothing named means every host; a named host reverses only its own records, and the
/// shared ones (skills hub, multicall links, marketplaces, `state.json`) go with the last
/// host. A failed or refused target keeps `state.json` and the created directories, so a
/// re-run finishes the job once the target is repaired. Exit 1 when something failed, a
/// target was refused, `state.json` holds no records, or another run holds the lock. No state
/// file at all is "nothing installed", exit 0. A dry run reads only: it takes no lock.
pub fn uninstall(
    paths: &Paths,
    hosts: &[Harness],
    dry_run: bool,
    claude_bin: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    if fs::symlink_metadata(paths.state_file()).is_err() {
        let _ = writeln!(out, "note nothing installed");
        return 0;
    }
    let work = || run(paths, hosts, dry_run, claude_bin);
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
    /// Pointer records of hosts that were not named: they stay, and so does the repository's
    /// own init.
    left: Vec<Record>,
    /// Pointer records of the named hosts (all of them when no host was named).
    taken: usize,
}

/// True for a record that names a host action (a pointer) rather than repository content.
fn is_pointer(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::Plugin | Kind::File | Kind::Config | Kind::Setting
    )
}

/// Plans the reversal of a `setting` record: re-reads the repository file, deletes the key only
/// while it holds the recorded value, prunes emptied parents and keeps every other key. The file
/// goes only when vibe created it and nothing is left. A symlink, an unreadable file and invalid
/// JSON refuse the run (the records stay); an edited value is kept with a note.
fn plan_setting(paths: &Paths, repo: &Path, rec: &Record, plan: &mut LocalPlan) {
    let (Some(rel), Some(pointer), Some(value)) = (&rec.path, &rec.pointer, &rec.value) else {
        return;
    };
    let file = repo.join(rel);
    if let Err(e) = paths.guard_parent(&file) {
        plan.proj.notes.push(Note::Refused(e));
        return;
    }
    match claude::reverse_setting(&file, pointer, value) {
        Err(e) => plan.proj.notes.push(Note::Refused(e)),
        Ok(Reversal::Absent) => {}
        Ok(Reversal::Edited(now)) => plan.proj.notes.push(Note::Kept(format!(
            "claude: {} edited outside vibe ({now}) \u{2014} kept in {}",
            pointer.rsplit('/').next().unwrap_or(pointer),
            file.display()
        ))),
        Ok(Reversal::Removed { bytes, now_empty }) => {
            let show = rel.clone();
            plan.proj.items.push(if now_empty && rec.created {
                PlanItem::FileRemove {
                    harness: Harness::Claude,
                    show,
                    path: file,
                }
            } else {
                PlanItem::FileWrite {
                    harness: Harness::Claude,
                    show,
                    path: file,
                    bytes,
                }
            });
        }
    }
}

/// Removes a settings file vibe created once the host CLI's own edits left it `{}`.
fn drop_emptied_settings(repo: &Path, records: &[Record]) {
    for rec in records
        .iter()
        .filter(|r| r.kind == Kind::Setting && r.created)
    {
        let Some(rel) = &rec.path else { continue };
        let file = repo.join(rel);
        let empty = fs::symlink_metadata(&file).is_ok_and(|m| m.is_file())
            && fs::read_to_string(&file)
                .ok()
                .and_then(|t| vibe_core::json::parse_object_or_empty(&t).ok())
                .is_some_and(|o| o.is_empty());
        if empty {
            let _ = fs::remove_file(&file);
        }
    }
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

fn plan_local(
    paths: &Paths,
    repo: &Path,
    records: &LocalState,
    state: &state::State,
    named: &[Harness],
) -> LocalPlan {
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
        left: Vec::new(),
        taken: 0,
    };
    for rec in records.records.iter().filter(|r| is_pointer(r.kind)) {
        let host = if rec.kind == Kind::Setting {
            Some(Harness::Claude)
        } else {
            rec.host.as_deref().and_then(Harness::parse)
        };
        if !named.is_empty() && !host.is_some_and(|h| named.contains(&h)) {
            plan.left.push(rec.clone());
            continue;
        }
        plan.taken += 1;
        if rec.kind == Kind::Setting {
            plan_setting(paths, repo, rec, &mut plan);
        } else {
            plan_pointer(&ctx, repo, rec, &mut plan);
        }
    }
    // Hermes has no project scope and keeps no project record: a repo whose records are all its
    // own init was installed for Hermes alone, so naming Hermes takes the init with it.
    let pointers = records.records.iter().any(|r| is_pointer(r.kind));
    if !pointers && named.contains(&Harness::Hermes) {
        plan.taken += 1;
    }
    // The repository's own init goes with the last host.
    if plan.left.is_empty() && (named.is_empty() || plan.taken > 0) {
        plan.proj
            .merge(repoinit::plan_uninstall(paths, repo, records));
    }
    plan
}

/// What a repository may still carry of a vibe install whose records are gone, each with the
/// manual edit. Read-only; a symlink is not read. Nothing is removed by shape (D-5): only the
/// records say what vibe made.
fn candidates(repo: &Path) -> Vec<String> {
    let plain = |p: &Path| fs::symlink_metadata(p).is_ok_and(|m| m.is_file());
    let mut out = Vec::new();
    let agents = repo.join("AGENTS.md");
    if plain(&agents)
        && fs::read_to_string(&agents).is_ok_and(|t| {
            t.lines()
                .any(|l| l.trim_end_matches('\r') == "<!-- vibe:instructions:start -->")
        })
    {
        out.push(format!(
            "{}: delete the lines from <!-- vibe:instructions:start --> through <!-- vibe:instructions:end -->",
            agents.display()
        ));
    }
    let settings = repo.join(".claude").join("settings.json");
    let doc = plain(&settings)
        .then(|| fs::read_to_string(&settings).ok())
        .flatten()
        .and_then(|t| vibe_core::json::parse(&t).ok());
    let Some(doc) = doc else { return out };
    let shown = settings.display();
    if doc.path(&["enabledPlugins", "vibe@vibe"]).is_some() {
        out.push(format!(
            "{shown}: delete enabledPlugins[\"vibe@vibe\"], or run `claude plugin uninstall vibe@vibe -s project`"
        ));
    }
    let option = [
        "pluginConfigs",
        "cc-plugin-agents-md@builtin",
        "options",
        "instructionFiles",
    ];
    if let Some(v) = doc.path(&option) {
        out.push(format!(
            "{shown}: delete pluginConfigs[\"cc-plugin-agents-md@builtin\"].options.instructionFiles (now {}) if vibe set it",
            vibe_core::json::to_compact(v)
        ));
    }
    if let Some(src) = doc.path(&["extraKnownMarketplaces", "vibe", "source"]) {
        let dead = src
            .path(&["path"])
            .and_then(vibe_core::json::Value::as_str)
            .filter(|p| !Path::new(p).exists());
        if let Some(path) = dead {
            out.push(format!(
                "{shown}: delete extraKnownMarketplaces.vibe (its directory {path} does not exist here)"
            ));
        }
    }
    out
}

/// The candidate list, one manual edit per line.
fn leftovers(found: &[String]) -> String {
    let mut msg = String::from("Possible leftovers, edit by hand:");
    for c in found {
        msg.push_str("\n  - ");
        msg.push_str(c);
    }
    msg
}

fn run_local(
    paths: &Paths,
    repo: &Path,
    named: &[Harness],
    dry_run: bool,
    claude_bin: &str,
) -> Result<Outcome, String> {
    let paths = &paths.with_root(repo);
    let shown = localstate::file(repo);
    let Some(records) = localstate::load(paths, repo)? else {
        let found = candidates(repo);
        let note = if found.is_empty() {
            Note::Info(format!("nothing installed in {}", repo.display()))
        } else {
            Note::Refused(format!(
                "{}: no records; nothing was changed. {}",
                shown.display(),
                leftovers(&found)
            ))
        };
        return Ok(Outcome {
            notes: vec![note],
            ..Outcome::default()
        });
    };
    if records.records.is_empty() {
        let mut msg = format!(
            "{}: no records \u{2014} refusing to claim a clean restore",
            shown.display()
        );
        let found = candidates(repo);
        if !found.is_empty() {
            msg.push_str("; nothing was changed. ");
            msg.push_str(&leftovers(&found));
        }
        return Ok(Outcome {
            notes: vec![Note::Refused(msg)],
            ..Outcome::default()
        });
    }
    let state = state::load(paths)?;
    let LocalPlan {
        proj,
        kept,
        left,
        taken,
    } = plan_local(paths, repo, &records, &state, named);
    if !named.is_empty() && taken == 0 {
        return Ok(Outcome {
            notes: vec![Note::Info(format!(
                "nothing installed for {} in {}",
                ids(named),
                repo.display()
            ))],
            ..Outcome::default()
        });
    }
    if !dry_run && holds_refusal(&proj) {
        return Ok(Outcome {
            notes: proj.notes,
            ..Outcome::default()
        });
    }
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
    drop_emptied_settings(repo, &records.records);
    // What stays: pointers that could not be reversed, pointers of hosts not named and, while
    // any host stays, the repository's own records.
    let mut rest = kept.clone();
    if !left.is_empty() {
        rest.extend(left);
        rest.extend(
            records
                .records
                .iter()
                .filter(|r| !is_pointer(r.kind))
                .cloned(),
        );
    }
    if rest.is_empty() {
        localstate::save(paths, repo, &LocalState::default())?;
        // The record now lives under `run/`; drop each directory that the removal emptied, from
        // the deepest up. A cursor keeps `run/` (and so `.vibe/`) in place.
        let _ = fs::remove_dir(repo.join(".vibe/run"));
        let _ = fs::remove_dir(repo.join(".vibe"));
        outcome.applied.push(line);
        return Ok(outcome);
    }
    localstate::save(paths, repo, &LocalState { records: rest })?;
    if !kept.is_empty() {
        outcome.failed.push(format!(
            "restore is not clean: {} plugin record(s) kept in {} because the plugin could not be removed from here; remove it with the host's own plugin command, then delete that file",
            kept.len(),
            shown.display()
        ));
    }
    Ok(outcome)
}
/// Runs `vibe uninstall --local`: reverses the records of `<repo>/.vibe/run/install-state.json`
/// and nothing else. The spec root and the flow cursor are never touched. A record file with
/// no records is a failure, not a clean restore. A failed or refused step keeps the records,
/// so a re-run finishes the job.
pub fn uninstall_local(
    paths: &Paths,
    repo: &Path,
    hosts: &[Harness],
    dry_run: bool,
    claude_bin: &str,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    let work = || run_local(paths, repo, hosts, dry_run, claude_bin);
    let result = if dry_run {
        Ok(Some(work()))
    } else {
        exec::with_lock(paths, work)
    };
    common::finish(result, dry_run, false, out, err)
}
