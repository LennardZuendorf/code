//! The findings `vibe doctor` reports. Every finding has a stable machine name, a severity
//! and (when it concerns one) a host. Nothing here writes: files are read, and the only
//! programs run are `<host> plugin list` and `<recorded vibe> --version`.
use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use vibe_core::json::{self, Value};
use vibe_core::markers::{self, Style};

use super::find_on_path;
use crate::adapters::marketplace::{self, SetChoice};
use crate::adapters::{hermes, opencode};
use crate::cmd::common;
use crate::paths::{Harness, Paths};
use crate::plan::Note;
use crate::state::{PluginAction, State, plugin_key};
use crate::store::Store;

/// How bad a finding is. Only a failure makes `vibe doctor` exit non-zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    /// Broken wiring.
    Failure,
    /// Something to look at that does not stop vibe working.
    Warning,
    /// A known capability gap or an observation.
    Note,
}

impl Severity {
    /// The name `--json` carries.
    pub fn id(self) -> &'static str {
        match self {
            Severity::Failure => "failure",
            Severity::Warning => "warning",
            Severity::Note => "note",
        }
    }
}

/// One thing doctor found.
#[derive(Clone, Debug)]
pub struct Finding {
    /// The stable machine name.
    pub name: &'static str,
    /// How bad it is.
    pub severity: Severity,
    /// The host it concerns.
    pub host: Option<Harness>,
    /// What to tell the user, with the fix when there is one.
    pub message: String,
}

/// What the checks read.
pub struct Inputs<'a> {
    /// Every path.
    pub paths: &'a Paths,
    /// The recorded state.
    pub state: &'a State,
    /// The repository of `--local`.
    pub repo: Option<&'a Path>,
    /// The hosts the user named (empty when none).
    pub named: &'a [Harness],
    /// The `PATH` host CLIs are looked up in.
    pub path_var: Option<&'a str>,
    /// The loaded store: `plugins.install` decides which marketplace plugins to expect.
    pub store: &'a Store,
}

struct Out {
    list: Vec<Finding>,
    /// The hook binaries found, per host, to check once each.
    bins: BTreeSet<(Harness, String)>,
}

impl Out {
    fn add(
        &mut self,
        name: &'static str,
        severity: Severity,
        host: Option<Harness>,
        message: String,
    ) {
        self.list.push(Finding {
            name,
            severity,
            host,
            message,
        });
    }
    fn fail(&mut self, name: &'static str, host: Harness, message: String) {
        self.add(name, Severity::Failure, Some(host), message);
    }
    fn warn(&mut self, name: &'static str, host: Harness, message: String) {
        self.add(name, Severity::Warning, Some(host), message);
    }
    fn note(&mut self, name: &'static str, host: Harness, message: String) {
        self.add(name, Severity::Note, Some(host), message);
    }
}

/// The version of the running `vibe`.
const RUNNING: &str = env!("CARGO_PKG_VERSION");
const LIST_TIMEOUT: Duration = Duration::from_secs(20);
const VERSION_TIMEOUT: Duration = Duration::from_secs(5);
/// How much of a program's output is kept; the rest is read and dropped.
const KEEP: usize = 1 << 20;

/// `default`, or `VIBE_DOCTOR_TIMEOUT_MS` when that is set (the tests shorten it).
fn limit(default: Duration) -> Duration {
    std::env::var("VIBE_DOCTOR_TIMEOUT_MS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map_or(default, Duration::from_millis)
}

/// What a program printed and how it ended.
struct Ran {
    ok: bool,
    /// The exit status, spelled the way the OS does.
    status: String,
    /// Stdout and stderr, joined.
    text: String,
}

/// Reads `pipe` to its end on its own thread, so a child that writes more than a pipe holds
/// never blocks; keeps the first [`KEEP`] bytes.
fn drain(mut pipe: impl Read + Send + 'static) -> mpsc::Receiver<Vec<u8>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut buf = [0u8; 8192];
        while let Ok(n) = pipe.read(&mut buf) {
            if n == 0 {
                break;
            }
            let room = KEEP.saturating_sub(kept.len());
            kept.extend_from_slice(&buf[..n.min(room)]);
        }
        let _ = tx.send(kept);
    });
    rx
}

/// Runs `cmd` for at most `limit`, killing it after that.
fn run(cmd: &mut Command, limit: Duration) -> Result<Ran, String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let pipes: Vec<mpsc::Receiver<Vec<u8>>> = [
        child
            .stdout
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
        child
            .stderr
            .take()
            .map(|p| Box::new(p) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    .map(drain)
    .collect();
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("no answer after {}ms", limit.as_millis()));
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    // A grandchild may hold the pipe open; wait for the output only briefly.
    let mut text = String::new();
    for rx in pipes {
        if let Ok(bytes) = rx.recv_timeout(Duration::from_secs(2)) {
            text.push_str(&String::from_utf8_lossy(&bytes));
            text.push('\n');
        }
    }
    Ok(Ran {
        ok: status.success(),
        status: status.to_string(),
        text,
    })
}

/// A failed program as one line: how it ended, then what it said.
fn failed_line(ran: &Ran) -> String {
    let said = common::one_line(&ran.text);
    let said = if said.is_empty() {
        "no output".to_string()
    } else {
        said
    };
    format!("exited with {}: {said}", ran.status)
}

// --- plugin hosts -----------------------------------------------------------------------

/// `major.minor.patch` of `text`: the first word that starts with a digit.
fn parse_version(text: &str) -> Option<(u64, u64, u64)> {
    let word = text
        .split_whitespace()
        .find(|w| w.starts_with(|c: char| c.is_ascii_digit()))?;
    let mut parts = word
        .split(|c: char| !c.is_ascii_digit())
        .map(|p| p.parse::<u64>().ok());
    Some((
        parts.next()??,
        parts.next()??,
        parts.next().flatten().unwrap_or(0),
    ))
}

fn program(h: Harness) -> &'static str {
    h.id()
}

fn env_for(paths: &Paths, h: Harness, cmd: &mut Command) {
    cmd.env("HOME", &paths.home);
    if h == Harness::Codex && paths.codex_dir != paths.home.join(".codex") {
        cmd.env("CODEX_HOME", &paths.codex_dir);
    }
    match &paths.claude_config_env {
        Some(dir) => cmd.env("CLAUDE_CONFIG_DIR", dir),
        None => cmd.env_remove("CLAUDE_CONFIG_DIR"),
    };
}

/// One entry of a plugin listing: the lines that describe the plugin `id`.
///
/// Claude prints a block per plugin (`❯ id`, then indented fields, up to a blank line or the
/// next plugin); Codex, Droid and OMP print one row per plugin, so the entry is that row
/// alone. A line that holds nothing but the id opens a block.
fn entries<'a>(listing: &'a str, id: &str) -> Vec<Vec<&'a str>> {
    let lines: Vec<&str> = listing.lines().collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(at) = line.find(id) else { continue };
        let after = line[at + id.len()..].chars().next();
        if after.is_some_and(|c| c.is_alphanumeric() || c == '-' || c == '_') {
            continue;
        }
        let header = line
            .trim_start_matches(|c: char| !c.is_alphanumeric())
            .trim()
            == id;
        let mut block = vec![*line];
        if header {
            block.extend(
                lines[i + 1..]
                    .iter()
                    .take_while(|l| !l.trim().is_empty() && !l.contains('@'))
                    .take(8),
            );
        }
        out.push(block);
    }
    out
}

/// True when the listing says the plugin `id` is installed but not enabled.
fn listed_disabled(listing: &str, id: &str) -> bool {
    entries(listing, id).iter().any(|b| {
        b.iter().any(|l| {
            let l = l.to_lowercase();
            // Droid lists a disabled plugin under `Inactive:` as `not enabled`.
            l.contains("disabled") || l.contains("not enabled")
        })
    })
}

/// The scopes the listing shows for `id`: Claude's `Scope:` field, Droid's `[scope]`, OMP's
/// last `(scope)`. Codex's listing has none. Only words that are scopes count.
fn listed_scopes(h: Harness, listing: &str, id: &str) -> Vec<String> {
    let word = |s: &str| {
        let s = s.trim().to_lowercase();
        matches!(s.as_str(), "user" | "project" | "local").then_some(s)
    };
    entries(listing, id)
        .iter()
        .filter_map(|block| match h {
            Harness::Claude => block
                .iter()
                .find_map(|l| l.trim().strip_prefix("Scope:"))
                .and_then(word),
            Harness::Droid => {
                let row = block[0];
                let from = row.find(id)? + id.len();
                let (_, rest) = row[from..].split_once('[')?;
                word(rest.split_once(']')?.0)
            }
            Harness::Omp => {
                let row = block[0];
                let from = row.find(id)? + id.len();
                let (_, rest) = row[from..].rsplit_once('(')?;
                word(rest.split_once(')')?.0)
            }
            _ => None,
        })
        .collect()
}

fn hooks_file(h: Harness) -> &'static str {
    match h {
        Harness::Claude => "claude/hooks/hooks.json",
        Harness::Codex => "codex/.codex-plugin/plugin.json",
        Harness::Droid => "droid/hooks/hooks.json",
        _ => "omp/vibe.ts",
    }
}

fn not_installed(c: &Inputs, h: Harness, why: &str, o: &mut Out) {
    let message = format!("{why} \u{2014} run `vibe install --{}`", h.id());
    if c.named.contains(&h) {
        o.fail("plugin-not-installed", h, message);
    } else {
        o.note("plugin-not-installed", h, message);
    }
}

/// Plugin installed through a host CLI (Claude, Codex, Droid, OMP): the record, the
/// marketplace, the hooks file, what the host's own `plugin list` says.
fn plugin_checks(c: &Inputs, h: Harness, key: &str, project: Option<&Path>, o: &mut Out) {
    let Some(action) = c.state.owned.plugin_actions.get(key) else {
        let scope = project.map_or("user scope".to_string(), |r| format!("{}", r.display()));
        not_installed(c, h, &format!("no plugin install recorded for {scope}"), o);
        return;
    };
    o.bins.insert((h, action.vibe_bin.clone()));
    let a: &PluginAction = action;
    if !a.installed {
        o.fail(
            "plugin-install-incomplete",
            h,
            format!(
                "the marketplace is registered but the plugin install did not finish \u{2014} run `vibe install --{}`",
                h.id()
            ),
        );
    }
    let dir = Path::new(&a.marketplace_dir);
    if dir.is_dir() {
        let file = dir.join(hooks_file(h));
        match fs::read_to_string(&file) {
            Ok(text) if text.contains(&a.vibe_bin) => {}
            Ok(_) => o.fail(
                "hooks-not-registered",
                h,
                format!(
                    "{} does not run {} \u{2014} run `vibe install --{}`",
                    file.display(),
                    a.vibe_bin,
                    h.id()
                ),
            ),
            Err(e) => o.fail(
                "hooks-not-registered",
                h,
                format!(
                    "{}: {e} \u{2014} run `vibe install --{}`",
                    file.display(),
                    h.id()
                ),
            ),
        }
    } else {
        o.fail(
            "marketplace-dir-missing",
            h,
            format!(
                "{} is gone \u{2014} run `vibe install --{}`",
                dir.display(),
                h.id()
            ),
        );
    }
    if find_on_path(program(h), c.path_var).is_none() {
        o.warn(
            "host-cli-missing",
            h,
            format!(
                "`{}` is not on PATH: the plugin cannot be checked with the host's own `plugin list`",
                program(h)
            ),
        );
        return;
    }
    let mut cmd = Command::new(program(h));
    cmd.args(["plugin", "list"]);
    env_for(c.paths, h, &mut cmd);
    if let Some(repo) = project.filter(|r| r.is_dir()) {
        cmd.current_dir(repo);
    }
    match run(&mut cmd, limit(LIST_TIMEOUT)) {
        Err(e) => o.fail(
            "plugin-list-failed",
            h,
            format!("`{} plugin list`: {e}", program(h)),
        ),
        Ok(ran) if !ran.ok => o.fail(
            "plugin-list-failed",
            h,
            format!("`{} plugin list` {}", program(h), failed_line(&ran)),
        ),
        Ok(ran) if !ran.text.contains(&a.plugin) => o.fail(
            "plugin-not-listed",
            h,
            format!(
                "`{} plugin list` does not show {} \u{2014} run `vibe install --{}`",
                program(h),
                a.plugin,
                h.id()
            ),
        ),
        Ok(ran) => {
            if listed_disabled(&ran.text, &a.plugin) {
                o.fail(
                    "plugin-disabled",
                    h,
                    format!("{} is installed but disabled in {}", a.plugin, program(h)),
                );
            }
            scope_checks(h, a, &ran.text, o);
        }
    }
}

/// The scope the host lists against the scope vibe recorded. Hosts whose listing shows no
/// scope get a note that says what was recorded.
fn scope_checks(h: Harness, a: &PluginAction, listing: &str, o: &mut Out) {
    let scopes = listed_scopes(h, listing, &a.plugin);
    let want = if a.scope == "user" { "user" } else { "project" };
    if scopes.is_empty() {
        o.note(
            "plugin-scope",
            h,
            format!(
                "recorded scope {}; {}'s plugin listing does not show scope, so it was not checked",
                a.scope,
                program(h)
            ),
        );
    } else if !scopes
        .iter()
        .any(|s| s == want || (want == "project" && s == "local"))
    {
        o.fail(
            "plugin-scope-mismatch",
            h,
            format!(
                "vibe recorded scope {}, but {} lists the plugin at {} scope \u{2014} run `vibe install --{}`",
                a.scope,
                program(h),
                scopes.join(", "),
                h.id()
            ),
        );
    }
}

// --- the hook binary --------------------------------------------------------------------

fn bin_checks(h: Harness, bin: &str, o: &mut Out) {
    let path = Path::new(bin);
    if !path.exists() {
        o.fail(
            "hook-binary-missing",
            h,
            format!("hook binary missing \u{2014} run `vibe install`: {bin}"),
        );
        return;
    }
    let same = std::env::current_exe()
        .ok()
        .and_then(|e| fs::canonicalize(e).ok())
        .zip(fs::canonicalize(path).ok())
        .is_some_and(|(a, b)| a == b);
    let theirs = if same {
        Some(RUNNING.to_string())
    } else {
        match run(Command::new(path).arg("--version"), limit(VERSION_TIMEOUT)) {
            Ok(ran) if ran.ok => Some(ran.text),
            Ok(ran) => {
                o.fail(
                    "hook-binary-unrunnable",
                    h,
                    format!("{bin} --version {}", failed_line(&ran)),
                );
                return;
            }
            Err(e) => {
                o.fail("hook-binary-unrunnable", h, format!("{bin} --version: {e}"));
                return;
            }
        }
    };
    let (Some(mine), Some(theirs)) = (
        parse_version(RUNNING),
        theirs.as_deref().and_then(parse_version),
    ) else {
        o.fail(
            "hook-binary-unrunnable",
            h,
            format!("{bin} --version printed no version"),
        );
        return;
    };
    if (mine.0, mine.1) != (theirs.0, theirs.1) {
        o.fail(
            "hook-binary-version-mismatch",
            h,
            format!(
                "hook binary {bin} is vibe {}.{}.{}, this is {RUNNING} \u{2014} run `vibe install`",
                theirs.0, theirs.1, theirs.2
            ),
        );
    } else if mine.2 != theirs.2 {
        o.note(
            "hook-binary-patch-differs",
            h,
            format!(
                "hook binary {bin} is vibe {}.{}.{}, this is {RUNNING} (patch only)",
                theirs.0, theirs.1, theirs.2
            ),
        );
    }
}

// --- the store --------------------------------------------------------------------------

fn instructions_file(paths: &Paths, h: Harness) -> Option<PathBuf> {
    match h {
        Harness::Claude => Some(paths.claude_dir.join("CLAUDE.md")),
        Harness::Codex => Some(paths.codex_dir.join("AGENTS.md")),
        Harness::Droid => Some(paths.factory_dir.join("AGENTS.md")),
        Harness::Omp => Some(paths.omp_dir.join("AGENTS.md")),
        Harness::Opencode | Harness::Hermes => None,
    }
}

/// The store's instructions block of `h`, when one was recorded: still there, still intact,
/// still what vibe wrote.
fn store_checks(c: &Inputs, h: Harness, o: &mut Out) {
    let (Some(file), Some(recorded)) = (
        instructions_file(c.paths, h),
        c.state.targets.get(&format!("{}:instructions", h.id())),
    ) else {
        return;
    };
    let ok = fs::read_to_string(&file)
        .ok()
        .and_then(|t| markers::find(&t, Style::Html, "store").ok().flatten())
        .is_some_and(|b| markers::intact(&b) && &b.hash == recorded);
    if !ok {
        o.fail(
            "store-not-projected",
            h,
            format!(
                "{}: the store block is missing or was edited \u{2014} run `vibe sync`",
                file.display()
            ),
        );
    }
}

// --- Hermes -----------------------------------------------------------------------------

/// Keys that appear twice in one mapping of a Hermes `config.yaml`: a top-level key, or a
/// child of `hooks:` / `mcp_servers:`. Hermes keeps the last of two equal keys.
fn duplicate_keys(text: &str) -> Vec<String> {
    fn indent(l: &str) -> usize {
        l.len() - l.trim_start().len()
    }
    fn key(l: &str) -> Option<&str> {
        let t = l.trim_start();
        if t.starts_with('#') || t.starts_with('-') || t.is_empty() {
            return None;
        }
        t.split_once(':').map(|(k, _)| k.trim_matches(['"', '\'']))
    }
    let lines: Vec<&str> = text.lines().collect();
    let mut dups = Vec::new();
    let mut top: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        i += 1;
        if indent(l) != 0 {
            continue;
        }
        let Some(k) = key(l) else { continue };
        if top.contains(&k) {
            dups.push(k.to_string());
        }
        top.push(k);
        if !matches!(k, "hooks" | "mcp_servers") {
            continue;
        }
        let mut seen: Vec<&str> = Vec::new();
        let mut child: Option<usize> = None;
        for l in &lines[i..] {
            if key(l).is_some() && indent(l) == 0 {
                break;
            }
            let Some(name) = key(l) else { continue };
            let at = *child.get_or_insert(indent(l));
            if indent(l) != at {
                continue;
            }
            if seen.contains(&name) {
                dups.push(format!("{k}.{name}"));
            }
            seen.push(name);
        }
    }
    dups.sort();
    dups.dedup();
    dups
}

fn hermes_checks(c: &Inputs, o: &mut Out) {
    let h = Harness::Hermes;
    let Some(cmd) = c.state.owned.hooks.get(h.id()) else {
        not_installed(c, h, "no hook registration recorded", o);
        return;
    };
    let bin = cmd
        .strip_prefix('"')
        .and_then(|r| r.split_once('"'))
        .map_or(cmd.as_str(), |(b, _)| b);
    o.bins.insert((h, bin.to_string()));
    let config = hermes::config_path(c.paths);
    let text = fs::read_to_string(&config).unwrap_or_default();
    let Ok(cmds) = hermes::hook_commands(Path::new(bin)) else {
        return;
    };
    let missing: Vec<&str> = cmds
        .iter()
        .filter(|k| !text.contains(&k.command))
        .map(|k| k.kind)
        .collect();
    if !missing.is_empty() {
        o.fail(
            "hooks-not-registered",
            h,
            format!(
                "{} lacks the vibe hooks ({}) \u{2014} run `vibe install --hermes`",
                config.display(),
                missing.join(", ")
            ),
        );
    }
    let dups = duplicate_keys(&text);
    if !dups.is_empty() {
        o.warn(
            "hermes-duplicate-hook-keys",
            h,
            format!(
                "{} repeats {} \u{2014} Hermes keeps the last copy, so a vibe hook may be ignored; merge them by hand",
                config.display(),
                dups.join(", ")
            ),
        );
    }
    // Consent is the user's: report it, never write it.
    let allow = c.paths.hermes_dir.join("shell-hooks-allowlist.json");
    let approved: BTreeSet<(String, String)> = fs::read_to_string(&allow)
        .ok()
        .and_then(|t| json::parse(&t).ok())
        .and_then(|d| d.path(&["approvals"]).and_then(Value::as_array).cloned())
        .unwrap_or_default()
        .iter()
        .filter_map(|a| {
            Some((
                a.path(&["event"])?.as_str()?.to_string(),
                a.path(&["command"])?.as_str()?.to_string(),
            ))
        })
        .collect();
    let unapproved: Vec<&str> = cmds
        .iter()
        .filter(|k| !approved.contains(&(k.event.to_string(), k.command.clone())))
        .map(|k| k.kind)
        .collect();
    if !unapproved.is_empty() {
        o.warn(
            "hermes-hooks-not-approved",
            h,
            format!(
                "Hermes has not approved the vibe hooks ({}): accept the prompt in `hermes chat`, or start it once with `--accept-hooks`; check with `hermes hooks list`",
                unapproved.join(", ")
            ),
        );
    }
    if let Ok(store) = fs::read_to_string(c.paths.store_agents()) {
        let chars = crate::hookengine::INSTRUCTIONS_PREFIX.chars().count()
            + store.trim_end().chars().count();
        if chars > 10_000 {
            o.warn(
                "hermes-context-spill",
                h,
                format!(
                    "the store's AGENTS.md is {chars} characters with its prefix; Hermes spills hook context above 10000 to a file and keeps a short preview \u{2014} shorten it"
                ),
            );
        }
    }
    o.note(
        "plugin-scope",
        h,
        format!(
            "recorded scope user: {}; Hermes has no project scope and no plugin listing",
            config.display()
        ),
    );
    o.note(
        "hermes-stop-after-edits-only",
        h,
        "the Stop gate fires only after the agent edited code (Hermes `pre_verify`)".into(),
    );
    o.note(
        "hook-cwd-may-differ",
        h,
        "Hermes runs hooks from its own working directory, which can differ from the workspace (gateway, TUI, Desktop)".into(),
    );
    if c.repo.is_some() {
        o.note(
            "hermes-local-falls-back-to-global",
            h,
            "Hermes has no project scope: the hooks and skills are the global ones".into(),
        );
    }
}

// --- OpenCode ---------------------------------------------------------------------------

/// The plugin id a TS plugin file declares (`id: "..."`), when it has one.
fn declared_id(text: &str) -> Option<String> {
    text.lines().find_map(|l| {
        let at = l.find("id:")?;
        if l[..at]
            .chars()
            .last()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
        {
            return None;
        }
        let rest = l[at + 3..].trim_start();
        let quote = rest
            .chars()
            .next()
            .filter(|c| matches!(c, '"' | '\'' | '`'))?;
        let body = &rest[1..];
        Some(body[..body.find(quote)?].to_string())
    })
}

fn opencode_checks(c: &Inputs, o: &mut Out) {
    let h = Harness::Opencode;
    let global = opencode::global_plugin(c.paths);
    let (file, key) = match c.repo {
        Some(repo) => (opencode::local_plugin(repo), plugin_key(h, Some(repo))),
        None => (global.clone(), plugin_key(h, None)),
    };
    let recorded = c.state.owned.plugins.contains_key(&key);
    let theirs = |p: &Path| {
        fs::read_to_string(p)
            .ok()
            .filter(|t| t.lines().next() != Some(opencode::PLUGIN_MARKER))
    };
    if let Some(text) = theirs(&global) {
        let hooks = match declared_id(&text) {
            Some(id) => format!("It registers its own hooks (its plugin id is `{id}`)"),
            None => "It may register hooks of its own".to_string(),
        };
        o.warn(
            "opencode-user-owned-plugin",
            h,
            format!(
                "{} is not vibe's, so vibe never overwrites it. {hooks}; a vibe plugin in a repository could fire the same hooks twice",
                global.display()
            ),
        );
    }
    match fs::read_to_string(&file) {
        Err(_) => not_installed(c, h, &format!("{} is absent", file.display()), o),
        Ok(text) if text.lines().next() != Some(opencode::PLUGIN_MARKER) => {
            if recorded {
                o.fail(
                    "hooks-not-registered",
                    h,
                    format!(
                        "{} is no longer vibe's plugin \u{2014} move it away, then run `vibe install --opencode`",
                        file.display()
                    ),
                );
            } else {
                not_installed(c, h, &format!("{} is not vibe's plugin", file.display()), o);
            }
        }
        Ok(text) => {
            let bin = text
                .lines()
                .find_map(|l| l.strip_prefix("const VIBE = \""))
                .and_then(|r| r.strip_suffix("\";"));
            if let Some(bin) = bin {
                o.bins.insert((h, bin.to_string()));
            }
            o.note(
                "plugin-scope",
                h,
                format!(
                    "recorded scope {}: {}; OpenCode has no plugin listing to compare",
                    if c.repo.is_some() { "project" } else { "user" },
                    file.display()
                ),
            );
            o.note(
                "opencode-no-stop-continue",
                h,
                "OpenCode cannot force the agent to continue at Stop: the stop gate only reports"
                    .into(),
            );
        }
    }
}

// --- the Claude declaration -------------------------------------------------------------

/// Paths named in a JSON value: every string under a `path` key.
fn declared_paths(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(o) => {
            for (k, v) in o.iter() {
                match (k, v) {
                    ("path", Value::String(s)) => out.push(s.clone()),
                    _ => declared_paths(v, out),
                }
            }
        }
        Value::Array(a) => a.iter().for_each(|v| declared_paths(v, out)),
        _ => {}
    }
}

/// A repository's `.claude/settings.json` that declares the `vibe` marketplace from a
/// directory that is gone (a removed version, a moved data directory).
fn declaration_checks(repo: &Path, o: &mut Out) {
    let file = repo.join(".claude").join("settings.json");
    let Some(doc) = fs::read_to_string(&file)
        .ok()
        .and_then(|t| json::parse(&t).ok())
    else {
        return;
    };
    let mut paths = Vec::new();
    if let Some(v) = doc.path(&["extraKnownMarketplaces", "vibe"]) {
        declared_paths(v, &mut paths);
    }
    for p in paths.iter().filter(|p| !Path::new(p).exists()) {
        o.warn(
            "claude-stale-marketplace-declaration",
            Harness::Claude,
            format!(
                "{} declares the vibe marketplace from {p}, which is gone \u{2014} remove the `extraKnownMarketplaces.vibe` entry or run `vibe install --claude --local {}`",
                file.display(),
                repo.display()
            ),
        );
    }
}

// --- marketplace plugins vibe did not write -----------------------------------------------

/// True when `o` already holds a finding called `name` for `h`.
fn reported(o: &Out, name: &str, h: Harness) -> bool {
    o.list.iter().any(|f| f.name == name && f.host == Some(h))
}

/// The official marketplace's plugins, per host: installed or missing, from the host's own
/// `plugin list`. A host that cannot take them gets one note with the reason, so the omission
/// is never silent.
fn extras_checks(c: &Inputs, h: Harness, o: &mut Out) {
    if !marketplace::supports(h) {
        if let Some(Note::Skipped(why)) = marketplace::skip_note(h) {
            o.note("plugin-unsupported", h, why);
        }
        return;
    }
    let want = marketplace::resolve(
        &SetChoice::Default,
        c.store.config.plugin_install.as_deref(),
        h,
    );
    if want.is_empty() {
        return;
    }
    if find_on_path(program(h), c.path_var).is_none() {
        if !reported(o, "host-cli-missing", h) {
            o.warn(
                "host-cli-missing",
                h,
                format!(
                    "`{}` is not on PATH: the marketplace plugins cannot be checked",
                    program(h)
                ),
            );
        }
        return;
    }
    let mut cmd = Command::new(program(h));
    cmd.args(["plugin", "list"]);
    env_for(c.paths, h, &mut cmd);
    match run(&mut cmd, limit(LIST_TIMEOUT)) {
        Ok(ran) if ran.ok => {
            for id in want {
                let plugin = format!("{id}@{}", marketplace::MARKETPLACE);
                if ran.text.contains(&plugin) {
                    o.note("plugin-installed", h, format!("{plugin} is installed"));
                } else {
                    o.warn(
                        "plugin-missing",
                        h,
                        format!(
                            "`{} plugin list` does not show {plugin} \u{2014} run `vibe install --{}`",
                            program(h),
                            h.id()
                        ),
                    );
                }
            }
        }
        Ok(ran) => o.warn(
            "plugin-list-failed",
            h,
            format!("`{} plugin list` {}", program(h), failed_line(&ran)),
        ),
        Err(e) => o.warn(
            "plugin-list-failed",
            h,
            format!("`{} plugin list`: {e}", program(h)),
        ),
    }
}

// --- one host ---------------------------------------------------------------------------

fn host_checks(c: &Inputs, h: Harness, o: &mut Out) {
    // Legacy records: a hook command an earlier vibe wired into the host's own settings.
    if h != Harness::Hermes
        && let Some(cmd) = c.state.owned.hooks.get(h.id())
        && let Some(bin) = cmd.strip_prefix('"').and_then(|r| r.split_once('"'))
    {
        o.bins.insert((h, bin.0.to_string()));
    }
    match h {
        Harness::Claude | Harness::Droid | Harness::Omp => {
            let project = c.repo;
            plugin_checks(c, h, &plugin_key(h, project), project, o);
        }
        Harness::Codex => {
            plugin_checks(c, h, &plugin_key(h, None), None, o);
            if let Some(repo) = c.repo {
                o.note(
                    "codex-no-project-scope",
                    h,
                    "Codex has no project-scope plugins: the plugin is the user's, and the repository's .codex/config.toml enables it".into(),
                );
                let cfg = repo.join(".codex").join("config.toml");
                let enabled =
                    fs::read_to_string(&cfg).is_ok_and(|t| t.contains("[plugins.\"vibe@vibe\"]"));
                if !enabled {
                    o.fail(
                        "plugin-not-installed",
                        h,
                        format!(
                            "{} does not enable vibe@vibe \u{2014} run `vibe install --codex --local {}`",
                            cfg.display(),
                            repo.display()
                        ),
                    );
                }
            }
        }
        Harness::Opencode => opencode_checks(c, o),
        Harness::Hermes => hermes_checks(c, o),
    }
    store_checks(c, h, o);
    if h == Harness::Claude {
        match c.repo {
            Some(repo) => declaration_checks(repo, o),
            None => {
                for key in c.state.owned.plugin_actions.keys() {
                    if let Some(repo) = key.strip_prefix("claude@") {
                        declaration_checks(Path::new(repo), o);
                    }
                }
            }
        }
    }
    let installed = !o
        .list
        .iter()
        .any(|f| f.host == Some(h) && f.name == "plugin-not-installed");
    if !installed {
        return;
    }
    match h {
        Harness::Codex => o.warn(
            "codex-hook-trust-required",
            h,
            "Codex runs a plugin's hooks only after you trust them: open `/hooks` in Codex and trust the vibe hooks".into(),
        ),
        Harness::Droid => o.note(
            "droid-matchers-unverified",
            h,
            "the Droid tool matchers (Edit|Create|ApplyPatch|Execute) come from its docs and were not verified against a live run".into(),
        ),
        Harness::Omp => {
            // Both copies must be visible: the plugin's own skills, and a hub link vibe made.
            let own = c
                .state
                .owned
                .plugin_actions
                .get(&plugin_key(h, c.repo))
                .is_some_and(|a| a.installed && Path::new(&a.marketplace_dir).join("omp/skills").is_dir());
            let hub = c.state.owned.links.iter().any(|(p, _)| {
                Path::new(p).parent() == Some(c.paths.agents_skills.as_path())
                    && fs::symlink_metadata(p).is_ok()
            });
            if own && hub {
                o.warn(
                    "omp-duplicate-skills",
                    h,
                    "OMP sees vibe's skills twice: from the plugin and from the shared ~/.agents/skills hub".into(),
                );
            }
        }
        _ => {}
    }
    if matches!(h, Harness::Claude | Harness::Codex | Harness::Droid) {
        o.note(
            "apply-patch-guard-gap",
            h,
            format!(
                "{}'s patch tool is guarded by reading its patch text from the `command`, `input` and `patch` fields; the real field name is unverified until a live Codex probe, and a patch in any other field is not path-guarded",
                h.id()
            ),
        );
    }
}

// --- the multicall links ----------------------------------------------------------------

const LINKS: [&str; 2] = ["vibe-spec", "vibe-flow"];

fn link_checks(c: &Inputs, bins: &BTreeSet<(Harness, String)>, o: &mut Out) {
    let mut expected: BTreeSet<PathBuf> = c
        .state
        .owned
        .links
        .iter()
        .map(|(p, _)| PathBuf::from(p))
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| LINKS.contains(&n))
        })
        .collect();
    for (_, bin) in bins {
        let bin = Path::new(bin);
        if common::in_build_dir(bin) {
            continue;
        }
        if let Some(dir) = bin.parent() {
            expected.extend(LINKS.iter().map(|n| dir.join(n)));
        }
    }
    for link in expected {
        if fs::metadata(&link).is_err() {
            o.add(
                "multicall-links-missing",
                Severity::Failure,
                None,
                format!(
                    "{} is missing or dangling \u{2014} run `vibe install`",
                    link.display()
                ),
            );
        }
    }
}

/// Every finding for `hosts`. The caller has decided which hosts to look at.
pub fn check(c: &Inputs, hosts: &[Harness]) -> Vec<Finding> {
    let mut o = Out {
        list: Vec::new(),
        bins: BTreeSet::new(),
    };
    for h in hosts {
        host_checks(c, *h, &mut o);
        extras_checks(c, *h, &mut o);
    }
    let bins = std::mem::take(&mut o.bins);
    for (h, bin) in &bins {
        bin_checks(*h, bin, &mut o);
    }
    link_checks(c, &bins, &mut o);
    o.list
}
