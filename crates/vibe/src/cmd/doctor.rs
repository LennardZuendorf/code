//! `vibe doctor`: harness CLIs, store, state, lock and per-host findings (see [`checks`]).
pub mod checks;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use vibe_core::dirs::Env;
use vibe_core::json::{self, Object, Value};
use vibe_core::lock::STALE;

use super::common;
use crate::localstate;
use crate::paths::{Harness, Paths};
use crate::tooling;
use crate::ui::style::Style;
use crate::workspace::git;
use crate::{state, store};
use checks::{Finding, Severity};

/// Looks `name` up in the directories of `path_var`.
pub fn find_on_path(name: &str, path_var: Option<&str>) -> Option<PathBuf> {
    let dirs = std::env::split_paths(path_var?).collect::<Vec<_>>();
    let exts: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    dirs.iter()
        .filter(|d| !d.as_os_str().is_empty())
        .flat_map(|d| exts.iter().map(move |e| d.join(format!("{name}{e}"))))
        .find(|p| is_executable(p))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

fn lock_line(path: &Path) -> String {
    let Ok(meta) = fs::metadata(path) else {
        return "lock free".to_string();
    };
    let age = meta
        .modified()
        .ok()
        .and_then(|m| SystemTime::now().duration_since(m).ok());
    if age.is_some_and(|a| a > STALE) {
        return format!(
            "lock old; owner liveness unverified: {}; verify the holder stopped before removing this file, then retry",
            path.display()
        );
    }
    let pid = fs::read_to_string(path).unwrap_or_default();
    format!(
        "lock held by {}",
        pid.trim().split(':').next().unwrap_or_default()
    )
}

/// An age as `45s`, `7m` or `3h`; the unit is the largest that fits whole.
fn age_text(age: std::time::Duration) -> String {
    let secs = age.as_secs();
    match secs {
        0..=119 => format!("{secs}s"),
        120..=7199 => format!("{}m", secs / 60),
        _ => format!("{}h", secs / 3600),
    }
}

/// One line per lock file `vibe task` left in the store (`workspaces.lock` and
/// `workspace-<id>.lock`), sorted by name; none when there are none. A run that was killed
/// leaves its lock behind and every later `task start|remove|archive` of that workspace waits
/// on it, so doctor names the file and how old it is. Liveness of the holder cannot be proved
/// from here, so an old lock says to verify before removing it, as [`lock_line`] does.
fn workspace_lock_lines(store: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(store) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n == "workspaces.lock" || (n.starts_with("workspace-") && n.ends_with(".lock")))
        .collect();
    names.sort();
    names
        .into_iter()
        .filter_map(|name| {
            let path = store.join(&name);
            let meta = fs::symlink_metadata(&path).ok().filter(|m| m.is_file())?;
            let age = meta
                .modified()
                .ok()
                .and_then(|m| SystemTime::now().duration_since(m).ok())
                .unwrap_or_default();
            let pid = fs::read_to_string(&path).unwrap_or_default();
            let pid = pid.trim().split(':').next().unwrap_or_default().to_string();
            let shown = format!("workspace lock {} (age {})", path.display(), age_text(age));
            Some(if age > STALE {
                format!(
                    "{shown} old; held by {pid}; owner liveness unverified; verify the holder stopped before removing this file, then retry"
                )
            } else {
                format!("{shown} held by {pid}")
            })
        })
        .collect()
}

/// The git work-tree root of `dir`, canonical; `None` when `dir` is not inside a work tree.
fn worktree_root(dir: &Path) -> Option<PathBuf> {
    let top = git::toplevel(dir).ok()?;
    fs::canonicalize(&top).ok().or(Some(top))
}

/// One message for each of `CLAUDE_PROJECT_DIR` and `VIBE_ROOT` that points into a different
/// git work tree than `cwd`'s. Silent when the variable is unset or empty, when `cwd` is not in
/// git, and when the target is not in git either (a task-workspace root is such a folder and
/// is the intended flow root).
fn misrouted_context(env: &Env, cwd: &Path) -> Vec<String> {
    let Some(here) = worktree_root(cwd) else {
        return Vec::new();
    };
    let mut messages = Vec::new();
    for key in ["CLAUDE_PROJECT_DIR", "VIBE_ROOT"] {
        let Some(target) = env.var(key).filter(|v| !v.is_empty()) else {
            continue;
        };
        let Some(there) = worktree_root(Path::new(target)) else {
            continue;
        };
        if there != here {
            messages.push(format!(
                "{key}={target} is a different worktree than {} \u{2014} flow state will be read from {target}",
                here.display()
            ));
        }
    }
    messages
}

/// What `vibe doctor` was asked.
pub struct DoctorOpts<'a> {
    /// The hosts named by flags; empty means the recorded and detected ones.
    pub hosts: &'a [Harness],
    /// The repository of `--local`.
    pub local: Option<&'a Path>,
    /// Print JSON.
    pub json: bool,
}

fn number(n: usize) -> Value {
    json::parse(&n.to_string()).unwrap_or(Value::Null)
}

/// The hosts to look at. Named hosts, else every host with a record (or, in a repository,
/// a pointer record there) or a CLI on `PATH`. `None` when nothing is installed: there is
/// nothing to examine, and doctor says so.
fn pick_hosts(
    paths: &Paths,
    state: &state::State,
    opts: &DoctorOpts,
    path_var: Option<&str>,
) -> Option<Vec<Harness>> {
    if !opts.hosts.is_empty() {
        return Some(
            Harness::ALL
                .into_iter()
                .filter(|h| opts.hosts.contains(h))
                .collect(),
        );
    }
    let recorded: Vec<Harness> = match opts.local {
        None => Harness::ALL
            .into_iter()
            .filter(|h| state.host_records(*h))
            .collect(),
        Some(repo) => {
            let local = localstate::load(&paths.with_root(repo), repo)
                .ok()
                .flatten()
                .unwrap_or_default();
            Harness::ALL
                .into_iter()
                .filter(|h| {
                    local
                        .records
                        .iter()
                        .any(|r| r.host.as_deref() == Some(h.id()))
                        // Hermes keeps no project record: it falls back to the global file.
                        || (*h == Harness::Hermes && state.host_records(*h))
                })
                .collect()
        }
    };
    if recorded.is_empty() {
        return None;
    }
    let mut hosts: Vec<Harness> = Harness::ALL
        .into_iter()
        .filter(|h| recorded.contains(h) || find_on_path(h.id(), path_var).is_some())
        .collect();
    hosts.dedup();
    Some(hosts)
}

fn finding_value(f: &Finding) -> Value {
    let mut o = Object::new();
    o.insert("name", Value::str(f.name));
    o.insert("severity", Value::str(f.severity.id()));
    o.insert("host", f.host.map_or(Value::Null, |h| Value::str(h.id())));
    o.insert("message", Value::str(&f.message));
    Value::Object(o)
}

/// One manifest row as `--json` carries it.
fn tooling_value(r: &tooling::ToolRow) -> Value {
    let mut o = Object::new();
    o.insert("id", Value::str(r.id));
    o.insert("mechanism", Value::str(r.mechanism.id()));
    o.insert("required", Value::Bool(r.required));
    o.insert(
        "hosts",
        Value::Array(r.hosts.iter().map(|h| Value::str(h.id())).collect()),
    );
    o.insert("status", Value::str(r.status.id()));
    o.insert("detail", Value::str(&r.detail));
    Value::Object(o)
}

fn text_line(f: &Finding) -> String {
    let word = match f.severity {
        Severity::Failure => "problem",
        Severity::Warning => "warning",
        Severity::Note => "note",
    };
    let who = f.host.map_or(String::new(), |h| format!(" {}", h.id()));
    let sep = if who.is_empty() { "" } else { ":" };
    format!("{word}{who}{sep} {} [{}]", f.message, f.name)
}

/// Runs `vibe doctor` against the process environment. It reads and never writes: no lock is
/// taken, and the only programs run are each host's `plugin list` and the recorded hook
/// binary's `--version`. Exit 1 when a failure finding is reported; warnings and notes leave
/// it 0. `--json` prints one JSON document and nothing else.
pub fn doctor(paths: &Paths, opts: &DoctorOpts, out: &mut dyn Write, _err: &mut dyn Write) -> u8 {
    let env = Env::from_process();
    let path_var = env.var("PATH");
    let cloud = env.var("CLAUDE_CODE_REMOTE") == Some("true");
    let cwd = std::env::current_dir().ok();
    let mut findings: Vec<Finding> = Vec::new();
    let general = |name: &'static str, severity, message: String| Finding {
        name,
        severity,
        host: None,
        message,
    };
    let (store, store_error) = match store::load(paths) {
        Ok(s) => (s, None),
        Err(e) => (store::Store::empty(), Some(common::one_line(&e))),
    };
    if let Some(e) = &store_error {
        findings.push(general("store-invalid", Severity::Failure, e.clone()));
    }
    let (state, state_error) = match state::load(paths) {
        Ok(s) => (s, None),
        Err(e) => (state::State::default(), Some(common::one_line(&e))),
    };
    if let Some(e) = &state_error {
        findings.push(general("state-invalid", Severity::Failure, e.clone()));
    }
    let mut hosts = Vec::new();
    let mut rows: Vec<tooling::ToolRow> = Vec::new();
    if state_error.is_none() {
        match pick_hosts(paths, &state, opts, path_var) {
            Some(h) => hosts = h,
            None => findings.push(general(
                "nothing-installed",
                Severity::Note,
                match opts.local {
                    Some(repo) => format!("nothing installed in {}", repo.display()),
                    None => "nothing installed \u{2014} run `vibe install`".to_string(),
                },
            )),
        }
        let observations: BTreeMap<_, _> = hosts
            .iter()
            .map(|h| (*h, checks::observe(paths, *h, path_var, opts.local)))
            .collect();
        let inputs = checks::Inputs {
            paths,
            state: &state,
            repo: opts.local,
            named: opts.hosts,
            path_var,
            store: &store,
            cloud,
            cwd: cwd.as_deref(),
            observations: &observations,
        };
        findings.extend(checks::check(&inputs, &hosts));
        // The same verdict `vibe install` reports, from the same declaration: `installed` is
        // empty here, and `choice` is `None` — doctor has no CLI override.
        let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("vibe"));
        rows = tooling::evaluate(
            &state,
            &store,
            &hosts,
            path_var,
            &exe,
            None,
            &BTreeSet::new(),
        );
        tooling::observe_marketplace(&mut rows, &state, &store, &observations, None);
        // In a repository, the marketplace plugins are the user-scope install's business; the
        // project-scope run plans none of them, so doctor does not call them missing there.
        if opts.local.is_some() {
            tooling::user_scope_not_needed(&mut rows);
        }
        for r in rows.iter().filter(|r| r.status == tooling::Status::Missing) {
            findings.push(general(
                "tool-missing",
                if r.required {
                    Severity::Failure
                } else {
                    Severity::Note
                },
                format!("{}: missing \u{2014} {}", r.id, r.detail),
            ));
        }
    }
    if let Some(repo) = opts.local {
        let flow = vibe_flow::paths::FlowPaths::resolve(
            Some(repo),
            None,
            repo,
            &vibe_flow::paths::Process,
        )
        .with_embedded(crate::payload::flow_embedding());
        if flow.data_dir().is_dir() {
            findings.push(general(
                "flow-data-overrides-embedded",
                Severity::Warning,
                format!(
                    "repo-side flow data at {} overrides the binary's; delete it or re-run migration",
                    flow.data_dir().display()
                ),
            ));
        }
        if let Some(why) = vibe_flow::doctor::data_problem(&flow) {
            findings.push(general(
                "flow-data-unresolved",
                Severity::Failure,
                format!(
                    "the flow in {} would do nothing: {}",
                    repo.display(),
                    common::one_line(&why)
                ),
            ));
        }
    }
    let spec_repo = opts.local.map(Path::to_path_buf).or_else(|| {
        std::env::current_dir()
            .ok()
            .and_then(|cwd| worktree_root(&cwd))
    });
    if let Some(repo) = spec_repo {
        let env = std::env::var_os("VIBE_SPEC_ROOT");
        match vibe_spec::discover_root(&repo, None, env.as_deref()) {
            Ok(_) => {}
            Err(vibe_spec::RootMiss::NotFound) => findings.push(general(
                "spec-less",
                Severity::Note,
                "no spec root — spec-less mode: setup and quick flows work; strategy and feature need `vibe spec init`"
                    .to_string(),
            )),
            Err(miss) => findings.push(general(
                "spec-root",
                Severity::Failure,
                miss.message(),
            )),
        }
    }
    let misrouted = cwd
        .as_deref()
        .map(|cwd| misrouted_context(&env, cwd))
        .unwrap_or_default();
    if opts.json {
        findings.extend(
            misrouted
                .iter()
                .map(|m| general("misrouted-context", Severity::Failure, m.clone())),
        );
    }
    let failed = !misrouted.is_empty() || findings.iter().any(|f| f.severity == Severity::Failure);
    let lock = lock_line(&paths.lock_file());
    if opts.json {
        let mut doc = Object::new();
        doc.insert("v", number(1));
        doc.insert("ok", Value::Bool(!failed));
        doc.insert(
            "hosts",
            Value::Array(hosts.iter().map(|h| Value::str(h.id())).collect()),
        );
        doc.insert("lock", Value::str(&lock));
        doc.insert(
            "findings",
            Value::Array(findings.iter().map(finding_value).collect()),
        );
        doc.insert(
            "tooling",
            Value::Array(rows.iter().map(tooling_value).collect()),
        );
        let _ = writeln!(out, "{}", json::to_pretty(&Value::Object(doc)));
        return u8::from(failed);
    }
    let style = Style::stdout();
    if style.rich() {
        return render_rich(
            &style,
            path_var,
            &RichReport {
                store_error: store_error.as_deref(),
                state_error: state_error.as_deref(),
                findings: &findings,
                misrouted: &misrouted,
                lock: &lock,
                workspace_locks: workspace_lock_lines(&paths.store),
                tooling: &rows,
                failed,
            },
            out,
        );
    }
    for name in [
        "claude",
        "codex",
        "opencode",
        "droid",
        "hermes",
        "omp",
        "vibe-spec",
    ] {
        match find_on_path(name, path_var) {
            Some(p) => {
                let _ = writeln!(out, "found {name} {}", p.display());
            }
            None => {
                let _ = writeln!(out, "missing {name}");
            }
        }
    }
    for row in &rows {
        let _ = writeln!(out, "{}", row.line());
    }
    match &store_error {
        None => {
            let _ = writeln!(out, "store ok");
        }
        Some(e) => {
            let _ = writeln!(out, "problem store: {e}");
        }
    }
    match &state_error {
        None => {
            let _ = writeln!(out, "state ok");
        }
        Some(e) => {
            let _ = writeln!(out, "problem state: {e}");
        }
    }
    for f in findings
        .iter()
        .filter(|f| !matches!(f.name, "store-invalid" | "state-invalid"))
    {
        let _ = writeln!(out, "{}", text_line(f));
    }
    for m in &misrouted {
        let _ = writeln!(out, "problem: {m}");
    }
    let _ = writeln!(out, "{lock}");
    for line in workspace_lock_lines(&paths.store) {
        let _ = writeln!(out, "{line}");
    }
    u8::from(failed)
}

struct RichReport<'a> {
    store_error: Option<&'a str>,
    state_error: Option<&'a str>,
    findings: &'a [Finding],
    misrouted: &'a [String],
    lock: &'a str,
    workspace_locks: Vec<String>,
    tooling: &'a [tooling::ToolRow],
    failed: bool,
}

/// The glyph layout of the text report: one row per tool and check, then a summary.
fn render_rich(style: &Style, path_var: Option<&str>, r: &RichReport, out: &mut dyn Write) -> u8 {
    let tools = [
        "claude",
        "codex",
        "opencode",
        "droid",
        "hermes",
        "omp",
        "vibe-spec",
    ];
    for name in tools {
        match find_on_path(name, path_var) {
            Some(p) => {
                let _ = writeln!(
                    out,
                    "{}",
                    style.ok(&format!(
                        "{name:<10}{}",
                        style.smoke(&p.display().to_string())
                    ))
                );
            }
            None => {
                let _ = writeln!(out, "{}", style.mute(&format!("{name:<10}not found")));
            }
        }
    }
    for row in r.tooling {
        let line = row.line();
        let _ = writeln!(
            out,
            "{}",
            match row.status {
                tooling::Status::Installed | tooling::Status::Present => style.ok(&line),
                tooling::Status::NotNeeded | tooling::Status::Skipped => style.mute(&line),
                tooling::Status::Missing | tooling::Status::Unknown => style.warn(&line),
            }
        );
    }
    let mut errors = r.misrouted.len();
    let mut warnings = 0;
    match r.store_error {
        None => {
            let _ = writeln!(out, "{}", style.ok("store"));
        }
        Some(e) => {
            errors += 1;
            let _ = writeln!(out, "{}", style.err(&format!("store: {e}")));
        }
    }
    match r.state_error {
        None => {
            let _ = writeln!(out, "{}", style.ok("state"));
        }
        Some(e) => {
            errors += 1;
            let _ = writeln!(out, "{}", style.err(&format!("state: {e}")));
        }
    }
    for f in r
        .findings
        .iter()
        .filter(|f| !matches!(f.name, "store-invalid" | "state-invalid"))
    {
        let who = f.host.map_or(String::new(), |h| format!("{}: ", h.id()));
        let line = format!(
            "{who}{} {}",
            f.message,
            style.smoke(&format!("[{}]", f.name))
        );
        let _ = writeln!(
            out,
            "{}",
            match f.severity {
                Severity::Failure => {
                    errors += 1;
                    style.err(&line)
                }
                Severity::Warning => {
                    warnings += 1;
                    style.warn(&line)
                }
                Severity::Note => style.mute(&line),
            }
        );
    }
    for m in r.misrouted {
        let _ = writeln!(out, "{}", style.err(m));
    }
    let _ = writeln!(out, "{}", style.mute(r.lock));
    for line in &r.workspace_locks {
        let _ = writeln!(out, "{}", style.mute(line));
    }
    if errors + warnings > 0 {
        let plural = |n: usize, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
        let _ = writeln!(
            out,
            "\n{}",
            style.smoke(&format!(
                "{}, {}",
                plural(errors, "error"),
                plural(warnings, "warning")
            ))
        );
    }
    u8::from(r.failed)
}
