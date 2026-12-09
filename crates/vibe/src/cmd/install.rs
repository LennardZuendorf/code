//! `vibe install`: store skeleton, hook registration, OpenCode plugin and the full projection.
use std::collections::BTreeSet;
use std::fs;
use std::io::{BufRead, Write};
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
use crate::tooling;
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
    /// `--only`: the manifest ids this run plans; `None` plans every item. Vibe's own plugin,
    /// skills and hooks are not manifest items and are always wired.
    pub only: Option<Vec<&'static str>>,
    /// `--yes`: accept the defaults without asking. The dialogue itself belongs to the caller.
    pub yes: bool,
    /// `--claude-cloud`: Claude Code on the web. User scope only; nothing is written in the repository.
    pub cloud: bool,
    /// `CLAUDE_CODE_REMOTE=true`: the run is inside a Claude Code on the web session.
    pub remote: bool,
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

/// Resolves `--scope=repo|user|global`: `repo` is the git root of `cwd`; `user` and `global` are
/// the same single store in this build, and `global` is accepted as the issue's spelling of it.
pub fn resolve_scope_named(name: &str, cwd: &Path) -> Result<Scope, String> {
    match name {
        "user" | "global" | "machine" => Ok(Scope::Global),
        "repo" | "local" => resolve_scope(Some(None), cwd)
            .map_err(|_| format!("--scope=repo: no git repository above {}", cwd.display())),
        other => Err(format!("--scope: `{other}` is not repo, user or global")),
    }
}

/// The interactive answers: the harnesses to wire and where to write.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answers {
    /// The harnesses to wire.
    pub hosts: Vec<Harness>,
    /// The user store (the default), or one repository.
    pub scope: Scope,
}

/// True when `vibe install` should ask in a terminal, unless unattended or cloud mode was requested.
pub fn asks(yes: bool, cloud: bool) -> bool {
    use std::io::IsTerminal;
    !yes && !cloud
        && (std::io::stdin().is_terminal()
            || std::env::var("VIBE_INTERACTIVE").as_deref() == Ok("1"))
}

/// The dialogue's defaults, which `--yes` accepts silently: every detected harness and the user
/// store. `Enter` at both prompts produces exactly this.
pub fn defaults(detected: &[Harness]) -> Answers {
    Answers {
        hosts: detected.to_vec(),
        scope: Scope::Global,
    }
}

/// One line from `input`; end of input cancels the installation.
fn read_answer(input: &mut dyn BufRead) -> Result<String, String> {
    let mut line = String::new();
    let count = input
        .read_line(&mut line)
        .map_err(|e| format!("reading the answer: {e}"))?;
    if count == 0 || !line.ends_with('\n') {
        return Err("installation cancelled: end of input".to_string());
    }
    Ok(line.trim().to_string())
}

/// Parses the harness answer: empty is all detected; otherwise numbers (`1,3`) or ids
/// (`claude,codex`), case-insensitive.
fn parse_hosts(answer: &str, detected: &[Harness]) -> Result<Vec<Harness>, String> {
    if answer.is_empty() {
        return Ok(detected.to_vec());
    }
    let mut picked: Vec<Harness> = Vec::new();
    for token in answer.split([',', ' ']).filter(|t| !t.is_empty()) {
        let parsed = match token.parse::<usize>() {
            Ok(n) if n >= 1 && n <= detected.len() => Some(detected[n - 1]),
            Ok(_) => None,
            Err(_) => Harness::parse(&token.to_ascii_lowercase()).filter(|h| detected.contains(h)),
        };
        let Some(host) = parsed else {
            let known: Vec<&str> = detected.iter().map(|h| h.id()).collect();
            return Err(format!(
                "`{token}` is not one of the detected harnesses ({})",
                known.join(", ")
            ));
        };
        if !picked.contains(&host) {
            picked.push(host);
        }
    }
    if picked.is_empty() {
        return Err("name at least one harness".to_string());
    }
    // Canonical order, as every other host list on the command line.
    picked.sort();
    Ok(picked)
}

/// Parses the where answer: empty, `1`, `user`, `global` or `machine` for the user store;
/// `2`, `repo` or `local` for the repository at `root`. Case-insensitive; `this repo` works.
fn parse_where(answer: &str, root: &Path) -> Result<Scope, String> {
    match answer.to_ascii_lowercase().replace(' ', "-").as_str() {
        "" | "1" | "user" | "global" | "machine" | "this-machine" => Ok(Scope::Global),
        "2" | "repo" | "local" | "this-repo" | "here" => Ok(Scope::Local(root.to_path_buf())),
        other => Err(format!(
            "`{other}` is not 1 (this machine) or 2 (this repo)"
        )),
    }
}

/// Asks *what* and, inside a git work tree, *where*. `Enter` at both prompts is [`defaults`]:
/// the detected set and the user store. A bad answer is asked again once, then refused.
pub fn host_eligible(h: Harness, which: &dyn Fn(&str) -> bool) -> bool {
    !(plugin::has_plugin_cli(h) || h == Harness::Hermes) || which(h.id())
}

fn host_name(host: Harness) -> &'static str {
    match host {
        Harness::Claude => "Claude Code",
        Harness::Codex => "Codex",
        Harness::Droid => "Droid",
        Harness::Opencode => "OpenCode",
        Harness::Hermes => "Hermes",
        Harness::Omp => "Oh My Pi",
    }
}

/// Options for the interactive host and scope dialog.
pub struct DialogOptions<'a> {
    pub detected: &'a [Harness],
    pub eligible: &'a [Harness],
    pub disabled_store: &'a [Harness],
    pub cwd: &'a Path,
    pub initial_scope: Scope,
    pub ask_hosts: bool,
    pub ask_scope: bool,
}

/// Ask for selections independently, keeping explicitly supplied choices intact.
pub fn ask_options(
    options: DialogOptions<'_>,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
) -> Result<Answers, String> {
    let DialogOptions {
        detected,
        eligible,
        disabled_store,
        cwd,
        initial_scope,
        ask_hosts,
        ask_scope,
    } = options;
    let mut answers = Answers {
        hosts: if ask_hosts {
            eligible.to_vec()
        } else {
            detected.to_vec()
        },
        scope: initial_scope,
    };
    if ask_hosts {
        for (i, h) in detected.iter().enumerate() {
            if eligible.contains(h) {
                let _ = writeln!(out, "[x] {}) {} ({})", i + 1, host_name(*h), h.id());
            } else {
                let _ = writeln!(
                    out,
                    "[ ] {}) {} ({}) — {}",
                    i + 1,
                    host_name(*h),
                    h.id(),
                    if disabled_store.contains(h) {
                        "disabled in store"
                    } else {
                        "CLI not found on PATH"
                    }
                );
            }
        }
        if eligible.is_empty() {
            return Err(
                "no eligible detected agents; install a host CLI or configure OpenCode".into(),
            );
        }
        let mut asked = 0;
        loop {
            let _ = write!(out, "wire which harnesses? [Enter = all enabled] ");
            let _ = out.flush();
            let answer = read_answer(input)?;
            let parsed = if answer.is_empty() {
                Ok(eligible.to_vec())
            } else {
                parse_hosts(&answer, detected).and_then(|hosts| {
                    if hosts.iter().all(|h| eligible.contains(h)) {
                        Ok(hosts)
                    } else {
                        Err("disabled agents cannot be selected".into())
                    }
                })
            };
            match parsed {
                Ok(hosts) => {
                    answers.hosts = hosts;
                    break;
                }
                Err(e) if asked == 0 => {
                    let _ = writeln!(out, "{e}");
                    asked += 1;
                }
                Err(e) => return Err(e),
            }
        }
    }
    if !ask_hosts && eligible.is_empty() {
        return Err("no eligible selected agents".into());
    }
    if ask_scope {
        if let Some(root) = git_root(cwd) {
            let _ = writeln!(out, "this repo: {}", root.display());
            let mut asked = 0;
            loop {
                let _ = write!(
                    out,
                    "where should vibe write? 1) this machine — ~/.config/vibe (default)  2) this repo — {}  ",
                    root.display()
                );
                let _ = out.flush();
                match parse_where(&read_answer(input)?, &root) {
                    Ok(scope) => {
                        answers.scope = scope;
                        break;
                    }
                    Err(e) if asked == 0 => {
                        let _ = writeln!(out, "{e}");
                        asked += 1;
                    }
                    Err(e) => return Err(e),
                }
            }
        } else {
            let _ = writeln!(out, "scope: user");
        }
    }
    Ok(answers)
}

pub fn ask(
    detected: &[Harness],
    cwd: &Path,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
) -> Result<Answers, String> {
    ask_options(
        DialogOptions {
            detected,
            eligible: detected,
            disabled_store: &[],
            cwd,
            initial_scope: Scope::Global,
            ask_hosts: true,
            ask_scope: true,
        },
        input,
        out,
    )
}

/// Only an explicit affirmative authorizes writes.
pub fn confirm(input: &mut dyn BufRead, out: &mut dyn Write) -> bool {
    let _ = write!(out, "Install now? [y/N] ");
    let _ = out.flush();
    matches!(
        read_answer(input)
            .map(|s| s.to_ascii_lowercase())
            .as_deref(),
        Ok("y" | "yes")
    )
}

/// The directories a toolkit must hold, which are not one-for-one with the skill names: the
/// flow skill keeps the legacy `vibe` path (the parity corpus and the engine read it there),
/// so the root `vibe` skill installs beside it as `vibe-root`. The name each `SKILL.md`
/// declares is what the host shows; this list only proves a directory is a complete toolkit.
const TOOLKIT_DIRS: [&str; 5] = ["vibe", "spec", "review", "task", "config"];

fn is_toolkit(dir: &Path) -> bool {
    TOOLKIT_DIRS
        .iter()
        .all(|name| dir.join(name).join("SKILL.md").is_file())
        && ["flow", "vibe-root"]
            .iter()
            .any(|name| dir.join(name).join("SKILL.md").is_file())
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
    let disabled_errors: Vec<String> = if opts.explicit {
        filter
            .iter()
            .filter(|h| !wanted.contains(h))
            .map(|h| format!("{}: disabled in store", h.id()))
            .collect()
    } else {
        Vec::new()
    };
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
        errors: check.errors.into_iter().chain(disabled_errors).collect(),
        claude_skipped,
    }
}

/// The marketplace choice for `h`: `--only` narrows the resolved set (the CLI choice, else
/// `plugins.install`, else the host default) to the manifest ids this run was asked for;
/// without `--only` the choice passes through unchanged.
fn marketplace_choice(opts: &InstallOpts, store: &Store, h: Harness) -> SetChoice {
    let Some(only) = opts.only.as_deref() else {
        return opts.plugins.clone();
    };
    let mut ids = marketplace::resolve(&opts.plugins, store.config.plugin_install.as_deref(), h);
    ids.retain(|id| only.contains(&id.as_str()));
    SetChoice::Set(ids)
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
        let cwd = std::env::current_dir().ok();
        let repos = match &cwd {
            Some(cwd) if opts.cloud => {
                let repos = vibe_repos(cwd);
                if repos.is_empty() {
                    notes.push(Note::Info(format!(
                        "no vibe instructions block in AGENTS.md under {} \u{2014} commit it from a dev machine with `vibe install --claude --local`",
                        cwd.display()
                    )));
                }
                repos
            }
            _ => Vec::new(),
        };
        for h in harnesses {
            // Vibe's own plugin first: it carries the skills, and the marketplace plugins the
            // flow delegates to are extras on top of it.
            if plugin::has_plugin_cli(*h) {
                proj.merge(plugin::plan_install(&ctx, *h, target));
            }
            let choice = marketplace_choice(opts, ctx.store, *h);
            let observation = if !opts.dry_run
                && marketplace::supports(*h)
                && matches!(target.scope, Scope::Global)
                && marketplace::actionable(*h, ctx.store, ctx.state, &choice, opts.only.as_deref())
            {
                Some(super::doctor::checks::observe(
                    ctx.paths,
                    *h,
                    std::env::var("PATH").ok().as_deref(),
                    None,
                ))
            } else {
                None
            };
            let registration = if !opts.dry_run
                && matches!(*h, Harness::Droid | Harness::Omp)
                && observation.is_some()
            {
                Some(super::doctor::checks::observe_marketplace_registration(
                    ctx.paths,
                    *h,
                    std::env::var("PATH").ok().as_deref(),
                    marketplace::MARKETPLACE,
                ))
            } else {
                None
            };
            proj.merge(marketplace::plan_install_observed(
                &ctx,
                *h,
                target,
                &choice,
                opts.only.as_deref(),
                observation.as_ref(),
                registration.as_ref(),
            ));
            if plugin::has_plugin_cli(*h) {
                if opts.cloud && *h == Harness::Claude {
                    let (block, written) = match &cwd {
                        Some(cwd) => adapters::claude::plan_checkout_parent(&ctx, cwd, &repos),
                        None => (Projection::default(), false),
                    };
                    if written {
                        // The parent block already delivers every repo's AGENTS.md.
                        proj.merge(adapters::claude::plan_setting_reversal(
                            &ctx,
                            adapters::claude::INSTRUCTION_FILES_KEY,
                            false,
                        ));
                    } else {
                        proj.merge(adapters::claude::plan_instruction_files(&ctx, &repos));
                    }
                    proj.merge(block);
                }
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

/// True when `dir/AGENTS.md` is a file inside `dir` with the whole-line vibe block start
/// marker. A symlink whose target leaves `dir` does not count, and nothing is written.
pub(crate) fn holds_vibe_block(dir: &Path) -> bool {
    let file = dir.join("AGENTS.md");
    let (Ok(root), Ok(real)) = (fs::canonicalize(dir), fs::canonicalize(&file)) else {
        return false;
    };
    if !real.starts_with(&root) {
        return false;
    }
    fs::read_to_string(&real)
        .is_ok_and(|text| text.lines().any(|l| l.trim_end() == repoinit::START))
}

/// The vibe repositories a cloud install can see: `cwd` and its immediate subdirectories whose
/// `AGENTS.md` holds the vibe instructions block. Read-only; `cwd` comes first, the rest by name.
pub(crate) fn vibe_repos(cwd: &Path) -> Vec<PathBuf> {
    let mut subs: Vec<PathBuf> = fs::read_dir(cwd)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()))
        .collect();
    subs.sort();
    std::iter::once(cwd.to_path_buf())
        .chain(subs)
        .filter(|d| holds_vibe_block(d))
        .collect()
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
/// planned beside a build-directory binary or in a directory vibe cannot write. `only` narrows
/// the names to the manifest ids the run was asked for. Returns the directory the executor must
/// be allowed to write in.
fn plan_multicall(
    state: &State,
    dry_run: bool,
    only: Option<&[&'static str]>,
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
        if only.is_some_and(|ids| !ids.contains(&name)) {
            continue;
        }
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
fn plan_local(
    paths: &Paths,
    repo: &Path,
    harnesses: &[Harness],
    proj: &mut Projection,
) -> LocalRun {
    let (items, notes) = legacy::plan(repo);
    let removed = legacy::removed_paths(&items);
    proj.merge(Projection {
        items,
        notes,
        ..Projection::default()
    });
    let init = repoinit::plan(paths, repo);
    proj.merge(init.proj);
    let mut expect = init.expect;
    if harnesses.contains(&Harness::Claude) {
        let (setting, record) = adapters::claude::plan_local_instruction_files(paths, repo);
        proj.merge(setting);
        expect.extend(record);
    }
    proj.notes.push(Note::Info(
        "--local: the global store is ensured and projected as well; your own config applies"
            .to_string(),
    ));
    LocalRun { expect, removed }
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

/// Keeps `<repo>/.vibe/run/install-state.json` in step with what holds on disk now: every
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

/// `scoped` plus the one write a cloud install makes outside the configuration roots: the
/// checkout-parent `CLAUDE.md`, the file itself, here and where a recorded block already lives.
/// The rest of the directory stays out of reach.
fn with_cloud_scope(mut scoped: Paths, cwd: Option<&Path>, state: &State) -> Paths {
    if let Some(cwd) = cwd {
        scoped = scoped.with_root(&cwd.join("CLAUDE.md"));
    }
    for rec in state.owned.blocks.values() {
        scoped = scoped.with_root(Path::new(&rec.file));
    }
    scoped
}

fn run(paths: &Paths, opts: &InstallOpts, claude_bin: &str) -> Result<Outcome, String> {
    let mut scoped = paths.clone();
    if let Scope::Local(repo) = &opts.scope {
        scoped = scoped.with_root(repo);
    }
    let Loaded { state, store } = common::load(paths)?;
    // The manifest verdict reads the store as the plan left it (it is moved into the plan).
    let eval_store = store.clone();
    if opts.cloud {
        scoped = with_cloud_scope(scoped, std::env::current_dir().ok().as_deref(), &state);
    }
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
        payload::materialize_with_hub(paths, &bin, version, Some(&state))?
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
    if opts.cloud {
        notes.push(Note::Info(
            "claude-cloud: wired Claude Code only; other cloud clients are not supported yet"
                .to_string(),
        ));
        if !opts.remote {
            let here = std::env::current_dir().map_or_else(
                |_| "this directory".to_string(),
                |d| d.display().to_string(),
            );
            notes.push(Note::Info(format!(
                "claude-cloud: not in a Claude Code on the web session; the checkout-parent CLAUDE.md will also load in local sessions under {here}"
            )));
        }
    }
    let local = match &opts.scope {
        Scope::Local(repo) => Some((
            repo.clone(),
            plan_local(&scoped, repo, &harnesses, &mut proj),
        )),
        Scope::Global => None,
    };
    if let Some(dir) = plan_multicall(
        &state,
        opts.dry_run,
        opts.only.as_deref(),
        &mut proj,
        &mut notes,
    ) {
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
    // The manifest verdict needs to know what this run added, so keep the state it started from.
    let before = state.clone();
    let mut omp_hash = None;
    let (mut outcome, mut new_state) = exec::apply_before_cli(
        &scoped,
        proj,
        state,
        opts.dry_run,
        claude_bin,
        |projected| {
            omp_hash = payload::reconcile_omp(
                paths,
                &bin,
                version,
                projected,
                harnesses.contains(&Harness::Omp),
            )?;
            Ok(())
        },
    );
    if outcome.shared_skills_changed {
        outcome
            .host_changed
            .extend(harnesses.iter().copied().filter(|h| *h != Harness::Claude));
    }
    outcome.notes.extend(
        crate::payload::missing_omp_scopes(&new_state)
            .into_iter()
            .map(Note::Info),
    );
    if let Some(hash) = omp_hash
        && !outcome.host_failed.contains(&Harness::Omp)
        && payload::stamp_omp(&mut new_state, version, &hash)
    {
        exec::save(&scoped, &new_state, &mut outcome);
    }
    for host in &harnesses {
        let prefix = format!("{}:", host.id());
        if outcome
            .notes
            .iter()
            .any(|note| matches!(note, Note::Refused(message) if message.starts_with(&prefix)))
        {
            outcome.host_failed.insert(*host);
        }
    }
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
    // The manifest verdict, read after apply so it states what is on disk now — the same facts
    // `vibe doctor` reads, so the two cannot disagree. A dry run reports nothing: nothing was
    // installed, so every line would be a promise, not a fact.
    if !opts.dry_run {
        let env = Env::from_process();
        let exe = std::env::current_exe().unwrap_or_else(|_| bin.clone());
        // The verdict must read the same plugin set the plan did: `None` keeps the per-host
        // store/default resolution, and a narrowed choice (--only or --plugin) is the union of
        // what each host was actually asked for.
        let eval_choice = if opts.only.is_none() && matches!(opts.plugins, SetChoice::Default) {
            None
        } else {
            let mut ids: Vec<String> = Vec::new();
            for h in Harness::ALL {
                if let SetChoice::Set(wanted) = marketplace_choice(opts, &eval_store, h) {
                    for id in wanted {
                        if !ids.contains(&id) {
                            ids.push(id);
                        }
                    }
                }
            }
            Some(SetChoice::Set(ids))
        };
        let mut rows = tooling::evaluate(
            &new_state,
            &eval_store,
            &harnesses,
            env.var("PATH"),
            &exe,
            eval_choice.as_ref(),
            &tooling::installed_ids(&before, &new_state),
        );
        if matches!(opts.scope, Scope::Global) {
            let observations = harnesses
                .iter()
                .filter(|h| {
                    marketplace::supports(**h)
                        && marketplace::actionable(
                            **h,
                            &eval_store,
                            &new_state,
                            &marketplace_choice(opts, &eval_store, **h),
                            opts.only.as_deref(),
                        )
                })
                .map(|h| {
                    (
                        *h,
                        super::doctor::checks::observe(paths, *h, env.var("PATH"), None),
                    )
                })
                .collect();
            for host in &harnesses {
                let mut host_rows = tooling::evaluate(
                    &new_state,
                    &eval_store,
                    &[*host],
                    env.var("PATH"),
                    &exe,
                    eval_choice.as_ref(),
                    &tooling::installed_ids(&before, &new_state),
                );
                tooling::observe_marketplace(
                    &mut host_rows,
                    &new_state,
                    &eval_store,
                    &observations,
                    eval_choice.as_ref(),
                );
                if let Some(only) = opts.only.as_deref() {
                    tooling::only_not_needed(&mut host_rows, only);
                }
                if !tooling::failed_required(&host_rows).is_empty() {
                    outcome.host_failed.insert(*host);
                }
            }
            tooling::observe_marketplace(
                &mut rows,
                &new_state,
                &eval_store,
                &observations,
                eval_choice.as_ref(),
            );
        }
        // A project-scope run leaves the marketplace plugins to the user-scope install: it
        // plans none of them, so it must not report them missing either.
        if !matches!(opts.scope, Scope::Global) {
            tooling::user_scope_not_needed(&mut rows);
        }
        // `--only` plans a subset: what it leaves out is deliberately not installed.
        if let Some(only) = opts.only.as_deref() {
            tooling::only_not_needed(&mut rows, only);
        }
        outcome.tooling = rows.iter().map(tooling::ToolRow::line).collect();
        outcome.failed.extend(tooling::failed_required(&rows));
    }
    if !opts.dry_run
        && outcome.failed.is_empty()
        && outcome.host_failed.is_empty()
        && opts.harnesses.is_none()
    {
        let store = store::load(paths)?;
        let mcp_hash = if outcome.cli_missing || claude_skipped {
            new_state.mcp_hash.clone()
        } else {
            common::mcp_hash(paths)
        };
        let stamp = common::stamp(paths, &store, mcp_hash);
        exec::record_stamp(&scoped, new_state, stamp, &mut outcome);
    }
    for host in &harnesses {
        let prefix = format!("{}:", host.id());
        if errors.iter().any(|error| error.starts_with(&prefix)) {
            outcome.host_failed.insert(*host);
        }
    }
    if let Some(requested) = opts.harnesses.as_deref() {
        for host in requested {
            let prefix = format!("{}:", host.id());
            if errors.iter().any(|error| error.starts_with(&prefix)) {
                outcome.host_failed.insert(*host);
            }
        }
    }
    outcome.failed.extend(errors);
    let host_global_failure = !outcome.failed.is_empty() && outcome.host_failed.is_empty();
    if !opts.dry_run {
        let env = Env::from_process();
        let detected = detect(paths, &env);
        let requested = opts.harnesses.as_deref().unwrap_or(&detected);
        for host in requested {
            let status = if !harnesses.contains(host) {
                if opts.explicit { "failed" } else { "skipped" }
            } else if outcome.host_failed.contains(host) || host_global_failure {
                "failed"
            } else if outcome.host_changed.contains(host) {
                "updated"
            } else {
                "already configured"
            };
            outcome
                .notes
                .push(Note::Info(format!("host {} {status}", host.id())));
        }
    }
    outcome.notes.extend(notes);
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
    if opts.cloud && matches!(opts.scope, Scope::Local(_)) {
        let _ = writeln!(err, "vibe: --claude-cloud takes no --local scope");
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

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use vibe_core::testscratch::scratch;

    const BLOCK: &str = "<!-- vibe:instructions:start -->\nx\n<!-- vibe:instructions:end -->\n";

    fn tree(dir: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
        let mut names: Vec<_> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        names.sort();
        for p in names {
            let meta = fs::symlink_metadata(&p).unwrap();
            if meta.is_dir() {
                out.push((p.clone(), Vec::new()));
                tree(&p, out);
            } else if meta.file_type().is_symlink() {
                out.push((
                    p.clone(),
                    fs::read_link(&p)
                        .unwrap()
                        .into_os_string()
                        .into_encoded_bytes(),
                ));
            } else {
                out.push((p.clone(), fs::read(&p).unwrap()));
            }
        }
    }

    #[test]
    fn dialogue_defaults_are_the_detected_set_and_the_user_store() {
        let detected = vec![Harness::Claude, Harness::Codex];
        assert_eq!(
            defaults(&detected),
            Answers {
                hosts: detected.clone(),
                scope: Scope::Global,
            }
        );
        // Nothing detected: nothing to narrow, still the user store.
        assert!(defaults(&[]).hosts.is_empty());
        assert_eq!(defaults(&[]).scope, Scope::Global);
    }

    #[test]
    fn dialogue_answers_take_numbers_ids_and_the_two_places() {
        let detected = vec![Harness::Claude, Harness::Codex, Harness::Droid];
        assert_eq!(parse_hosts("", &detected), Ok(detected.clone()));
        assert_eq!(
            parse_hosts("1,3", &detected),
            Ok(vec![Harness::Claude, Harness::Droid])
        );
        assert_eq!(
            parse_hosts("Codex, claude", &detected),
            Ok(vec![Harness::Claude, Harness::Codex])
        );
        assert!(parse_hosts("9", &detected).is_err());
        assert!(parse_hosts("omp", &detected).is_err());
        let root = Path::new("/repo");
        for user in ["", "1", "user", "global", "this machine"] {
            assert_eq!(parse_where(user, root), Ok(Scope::Global), "{user}");
        }
        for repo in ["2", "repo", "local", "this repo"] {
            assert_eq!(
                parse_where(repo, root),
                Ok(Scope::Local(root.to_path_buf())),
                "{repo}"
            );
        }
        assert!(parse_where("3", root).is_err());
    }

    #[test]
    fn the_dialogue_asks_what_and_where_and_enter_is_the_default() {
        let root = scratch("vibe-test", "dialogue");
        let outside = root.join("plain");
        fs::create_dir_all(&outside).unwrap();
        let detected = vec![Harness::Claude, Harness::Codex];
        let mut out = Vec::new();
        let mut input = std::io::Cursor::new(b"\n\n".to_vec());
        let answers = ask(&detected, &outside, &mut input, &mut out).unwrap();
        assert_eq!(answers, defaults(&detected));
        let said = String::from_utf8_lossy(&out).into_owned();
        assert!(said.contains("wire which harnesses?"), "{said}");
        assert!(!said.contains("where should vibe write?"), "{said}");

        // Inside a work tree both questions are asked; `2` picks the repository.
        fs::create_dir_all(root.join("repo/.git")).unwrap();
        let mut out = Vec::new();
        let mut input = std::io::Cursor::new(b"1\n2\n".to_vec());
        let answers = ask(&detected, &root.join("repo"), &mut input, &mut out).unwrap();
        assert_eq!(answers.hosts, vec![Harness::Claude]);
        assert_eq!(answers.scope, Scope::Local(root.join("repo")));
    }

    #[test]
    fn a_second_bad_answer_refuses_the_dialogue() {
        let root = scratch("vibe-test", "dialogue-bad");
        let detected = vec![Harness::Claude, Harness::Codex];
        let mut out = Vec::new();
        let mut input = std::io::Cursor::new(b"nope\nstill-nope\n".to_vec());
        assert!(ask(&detected, &root, &mut input, &mut out).is_err());
    }

    #[test]
    fn cloud_write_scope_is_the_parent_claude_md_alone() {
        let root = scratch("vibe-test", "cloud-write-scope");
        let cwd = root.join("work");
        fs::create_dir_all(cwd.join("a")).unwrap();
        let home = root.join("home");
        fs::create_dir_all(&home).unwrap();
        let env =
            vibe_core::dirs::Env::new([("HOME".to_string(), home.display().to_string())], false);
        let paths = Paths::from_env(&env).unwrap();
        assert!(paths.guard_parent(&cwd.join("CLAUDE.md")).is_err());
        let scoped = with_cloud_scope(paths, Some(&cwd), &State::default());
        assert!(scoped.guard_parent(&cwd.join("CLAUDE.md")).is_ok());
        for outside in [
            "AGENTS.md",
            "a/AGENTS.md",
            "a/CLAUDE.md",
            ".vibe/x",
            "other.md",
        ] {
            assert!(
                scoped.guard_parent(&cwd.join(outside)).is_err(),
                "{outside} must stay out of reach"
            );
        }
    }

    #[test]
    fn vibe_repo_scan_reads_cwd_and_immediate_subdirs_only() {
        let root = scratch("vibe-test", "vibe-repo-scan");
        let cwd = root.join("work");
        let outside = root.join("outside");
        for d in [
            cwd.join("a"),
            cwd.join("prose"),
            cwd.join("linked"),
            cwd.join("deep/inner"),
            outside.clone(),
        ] {
            fs::create_dir_all(&d).unwrap();
        }
        fs::write(cwd.join("AGENTS.md"), BLOCK).unwrap();
        fs::write(cwd.join("a/AGENTS.md"), format!("# a\n{BLOCK}")).unwrap();
        fs::write(cwd.join("deep/inner/AGENTS.md"), BLOCK).unwrap();
        fs::write(
            cwd.join("prose/AGENTS.md"),
            "see `<!-- vibe:instructions:start -->` in prose\n",
        )
        .unwrap();
        fs::write(outside.join("AGENTS.md"), BLOCK).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(outside.join("AGENTS.md"), cwd.join("linked/AGENTS.md"))
            .unwrap();
        let mut before = Vec::new();
        tree(&root, &mut before);
        let found = vibe_repos(&cwd);
        assert_eq!(found, [cwd.clone(), cwd.join("a")]);
        let mut after = Vec::new();
        tree(&root, &mut after);
        assert_eq!(before, after, "the scan wrote something");
    }
}
