//! The findings `vibe doctor` reports. Every finding has a stable machine name, a severity
//! and (when it concerns one) a host. Nothing here writes: files are read, and the only
//! programs run are `<host> plugin list` and `<recorded vibe> --version`.
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use vibe_core::json::{self, Value};
use vibe_core::markers::{self, Style};

use super::find_on_path;
use crate::adapters::claude::{
    AGENTS_MD_PLUGIN, INSTRUCTION_FILES_POINTER, INSTRUCTION_FILES_VALUE, claude_md_reaches_agents,
    current_setting,
};
use crate::adapters::marketplace::{self, Observation, SetChoice, entries, lists};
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
    /// True when the session is a Claude Code cloud session (the cloud variable, read
    /// once by the caller; no check reads the process environment).
    pub cloud: bool,
    /// The directory doctor runs in, where a repository's own settings are looked up.
    pub cwd: Option<&'a Path>,
    /// One host-native listing per host, shared by every check.
    pub observations: &'a BTreeMap<Harness, Observation>,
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

/// Reads the native host once. A failed query never establishes absence.
pub fn observe(
    paths: &Paths,
    h: Harness,
    path_var: Option<&str>,
    repo: Option<&Path>,
) -> marketplace::Observation {
    if !marketplace::supports(h) {
        return marketplace::Observation::Unsupported;
    }
    if find_on_path(program(h), path_var).is_none() {
        return marketplace::Observation::Unavailable(format!("`{}` is not on PATH", program(h)));
    }
    let mut cmd = Command::new(program(h));
    cmd.args(["plugin", "list"]);
    env_for(paths, h, &mut cmd);
    if let Some(repo) = repo.filter(|r| r.is_dir()) {
        cmd.current_dir(repo);
    }
    match run(&mut cmd, limit(LIST_TIMEOUT)) {
        Ok(ran) if ran.ok => marketplace::Observation::Listed(ran.text),
        Ok(ran) => marketplace::Observation::Unavailable(failed_line(&ran)),
        Err(e) => marketplace::Observation::Unavailable(e),
    }
}

/// Reads a Droid marketplace registration by exact name and returns its native source.
/// Unknown output and failed commands are errors, never evidence of absence.
pub fn observe_marketplace_registration(
    paths: &Paths,
    h: Harness,
    path_var: Option<&str>,
    name: &str,
) -> Result<Option<String>, String> {
    if find_on_path(program(h), path_var).is_none() {
        return Err(format!("`{}` is not on PATH", program(h)));
    }
    let mut cmd = Command::new(program(h));
    cmd.args(["plugin", "marketplace", "list"]);
    env_for(paths, h, &mut cmd);
    let ran = run(&mut cmd, limit(LIST_TIMEOUT))?;
    if !ran.ok {
        return Err(failed_line(&ran));
    }
    if h == Harness::Droid {
        parse_droid_marketplace(&ran.text, name)
    } else if h == Harness::Omp {
        parse_omp_marketplace(&ran.text, name)
    } else {
        Err("unsupported marketplace listing".to_string())
    }
}

fn parse_omp_marketplace(listing: &str, name: &str) -> Result<Option<String>, String> {
    let mut lines = listing
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let Some(header) = lines.next() else {
        return Err("empty OMP marketplace listing".to_string());
    };
    if header == "No marketplaces configured" {
        return match (lines.next(), lines.next()) {
            (None, None) | (Some("Add one with: omp plugin marketplace add <source>"), None) => {
                Ok(None)
            }
            _ => Err("unexpected OMP marketplace listing".to_string()),
        };
    }
    if header != "Configured Marketplaces:" {
        return Err("unrecognized OMP marketplace listing".to_string());
    }
    let mut found = None;
    for line in lines {
        let Some((row_name, source)) = line.split_once("  ") else {
            return Err("unrecognized OMP marketplace row".to_string());
        };
        let source = source.trim();
        if row_name.is_empty() || source.is_empty() {
            return Err("unrecognized OMP marketplace row".to_string());
        }
        if row_name == name && found.replace(source.to_string()).is_some() {
            return Err("duplicate OMP marketplace name".to_string());
        }
    }
    Ok(found)
}

fn parse_droid_marketplace(listing: &str, name: &str) -> Result<Option<String>, String> {
    let mut lines = listing
        .lines()
        .map(str::trim_end)
        .filter(|line| !line.trim().is_empty());
    let Some(header) = lines.next() else {
        return Err("empty Droid marketplace listing".to_string());
    };
    if header == "No marketplaces registered." {
        return if lines.next().is_none() {
            Ok(None)
        } else {
            Err("unexpected Droid marketplace listing".to_string())
        };
    }
    let Some(source_at) = header.find("SOURCE") else {
        return Err("unrecognized Droid marketplace listing".to_string());
    };
    let Some(plugins_at) = header.find("PLUGINS") else {
        return Err("unrecognized Droid marketplace listing".to_string());
    };
    let Some(display_at) = header.find("DISPLAY NAME") else {
        return Err("unrecognized Droid marketplace listing".to_string());
    };
    if !(header.starts_with("MARKETPLACE") && source_at < plugins_at && plugins_at < display_at) {
        return Err("unrecognized Droid marketplace listing".to_string());
    }
    let mut found = None;
    let mut previous_target = None;
    for line in lines {
        if line
            .get(..source_at)
            .is_some_and(|prefix| prefix.trim().is_empty())
        {
            if previous_target != Some(false) || line[source_at..].trim().is_empty() {
                return Err("ambiguous Droid marketplace continuation".to_string());
            }
            continue;
        }
        let fields = (
            line.get(..source_at),
            line.get(source_at..plugins_at),
            line.get(plugins_at..display_at),
            line.get(display_at..),
        );
        let (Some(row_name), Some(source), Some(count), Some(_)) = fields else {
            return Err("unrecognized Droid marketplace row".to_string());
        };
        if row_name.trim().is_empty()
            || source.trim().is_empty()
            || count.trim().parse::<usize>().is_err()
        {
            return Err("unrecognized Droid marketplace row".to_string());
        }
        previous_target = Some(row_name.trim() == name);
        if row_name.trim() == name && found.replace(source.trim().to_string()).is_some() {
            return Err("duplicate Droid marketplace name".to_string());
        }
    }
    Ok(found)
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
    match c.observations.get(&h) {
        Some(Observation::Listed(listing)) if !lists(listing, &a.plugin) => o.fail(
            "plugin-not-listed",
            h,
            format!(
                "`{} plugin list` does not show {} — run `vibe install --{}`",
                program(h),
                a.plugin,
                h.id()
            ),
        ),
        Some(Observation::Listed(listing)) => {
            if listed_disabled(listing, &a.plugin) {
                o.fail(
                    "plugin-disabled",
                    h,
                    format!("{} is installed but disabled in {}", a.plugin, program(h)),
                );
            }
            scope_checks(c, h, a, listing, o);
        }
        Some(Observation::Unavailable(e)) => o.fail(
            "plugin-list-failed",
            h,
            format!("`{} plugin list`: {e}", program(h)),
        ),
        _ => {}
    }
}

/// The scope the host lists against the scope vibe recorded. Hosts whose listing shows no
/// scope get a note that says what was recorded.
fn scope_checks(c: &Inputs, h: Harness, a: &PluginAction, listing: &str, o: &mut Out) {
    let scopes = listed_scopes(h, listing, &a.plugin);
    if c.cloud && h == Harness::Claude && !scopes.is_empty() && !scopes.iter().any(|s| s == "user")
    {
        o.warn(
            "claude-plugin-scope",
            h,
            format!(
                "claude lists the plugin at {} scope, but a cloud session starts from a clean checkout and drops it \u{2014} install at user scope from the environment setup script: `vibe install --claude-cloud`",
                scopes.join(", ")
            ),
        );
    }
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

/// The `vibe` on `PATH` against the binary the hooks run. Said once per distinct hook binary
/// outside a build directory; a hook binary that is gone is `hook-binary-missing` already.
fn path_checks(c: &Inputs, bins: &BTreeSet<(Harness, String)>, o: &mut Out) {
    let hooks: BTreeSet<&str> = bins
        .iter()
        .map(|(_, b)| b.as_str())
        .filter(|b| !common::in_build_dir(Path::new(b)))
        .collect();
    if hooks.is_empty() {
        return;
    }
    let canon = |p: &Path| fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    match find_on_path("vibe", c.path_var) {
        None => o.add(
            "vibe-not-on-path",
            Severity::Warning,
            None,
            "`vibe` is not on PATH: the hooks call their recorded binary, but the `vibe flow` commands the orders name need it \u{2014} put its directory on PATH".to_string(),
        ),
        Some(on_path) => {
            for hook in hooks {
                if Path::new(hook).exists() && canon(&on_path) != canon(Path::new(hook)) {
                    o.add(
                        "hook-binary-mismatch",
                        Severity::Warning,
                        None,
                        format!(
                            "the hooks run {hook} but `vibe` on PATH is {} \u{2014} run `vibe install` from the one you want",
                            on_path.display()
                        ),
                    );
                }
            }
        }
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
    match c.observations.get(&h) {
        Some(Observation::Listed(listing)) => {
            for id in want {
                let plugin = format!("{id}@{}", marketplace::MARKETPLACE);
                if marketplace::lists_user(h, listing, &plugin) {
                    o.note("plugin-installed", h, format!("{plugin} is installed"));
                } else {
                    o.warn(
                        "plugin-missing",
                        h,
                        format!(
                            "`{} plugin list` does not show {plugin} — run `vibe install --{}`",
                            program(h),
                            h.id()
                        ),
                    );
                }
            }
        }
        Some(Observation::Unavailable(e)) if !reported(o, "plugin-list-failed", h) => o.warn(
            "plugin-list-failed",
            h,
            format!("`{} plugin list`: {e}", program(h)),
        ),
        _ => {}
    }
}

/// The repository doctor looks at (`--local`, else the working directory) when its
/// `.claude/settings.json` declares the `vibe` marketplace from a directory that is gone and
/// vibe holds no record for it: [`declaration_checks`] covers the recorded repositories, and
/// `marketplace-dir-missing` the recorded directory. The user's own `HOME` is not a repository.
fn repo_marketplace_checks(c: &Inputs, o: &mut Out) {
    let Some(repo) = c.repo.or(c.cwd) else { return };
    let same = |a: &Path, b: &Path| match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    };
    if same(repo, &c.paths.home)
        || c.state
            .owned
            .plugin_actions
            .contains_key(&plugin_key(Harness::Claude, Some(repo)))
    {
        return;
    }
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
            "repo-marketplace-dead",
            Harness::Claude,
            format!(
                "{} declares the vibe marketplace from {p}, which is gone, and vibe has no record for this repository \u{2014} remove `extraKnownMarketplaces.vibe` from it by hand",
                file.display()
            ),
        );
    }
}

/// What a repository's `CLAUDE.md` and the `instructionFiles` option add up to.
#[derive(Debug, PartialEq, Eq)]
enum Reach {
    /// Nothing to report: no `CLAUDE.md`, a symlink or import that reaches `AGENTS.md`, or the
    /// option set.
    Fine,
    /// A `CLAUDE.md` that does not reach `AGENTS.md`, and the option is not set.
    Unreached,
    /// A text import and the option both load `AGENTS.md`.
    DoubleLoad,
    /// The option or its plugin is not what this vibe knows: the answer cannot be given.
    Unknown(String),
}

/// The other documented `instructionFiles` values. None loads `AGENTS.md` beside `CLAUDE.md`
/// (only [`INSTRUCTION_FILES_VALUE`] does), so each leaves a `CLAUDE.md` that does not reach
/// `AGENTS.md` unreached and can never double-load one that imports it.
const KNOWN_INSTRUCTION_FILES: [&str; 4] = [
    "claude-md-or-agents-md",
    "claude-md",
    "agents-fallback",
    "managed-only",
];

/// What the checkout parent's `CLAUDE.md` says about a repo (D-6).
#[derive(Clone, Copy, PartialEq, Eq)]
enum ParentBlock {
    /// The parent is not a checkout parent, or holds no vibe block.
    None,
    /// The vibe block imports this repo's `AGENTS.md`.
    Imports,
    /// The vibe block exists and omits this repo.
    Omits,
}

/// Reads the vibe block of `<repo>/../CLAUDE.md`, one level up only, when that directory is a
/// checkout parent (neither `.git` nor `.vibe`). Read-only.
fn parent_block(repo: &Path) -> ParentBlock {
    let (Some(parent), Some(name)) = (repo.parent(), repo.file_name().and_then(|n| n.to_str()))
    else {
        return ParentBlock::None;
    };
    if parent.join(".git").exists() || parent.join(".vibe").exists() {
        return ParentBlock::None;
    }
    let Ok(text) = fs::read_to_string(parent.join("CLAUDE.md")) else {
        return ParentBlock::None;
    };
    let Ok(Some(block)) = markers::find(&text, markers::Style::Html, "store") else {
        return ParentBlock::None;
    };
    let line = format!("@{name}/AGENTS.md");
    if block.body.lines().any(|l| l.trim() == line) {
        ParentBlock::Imports
    } else {
        ParentBlock::Omits
    }
}

/// Classifies `repo` from its files and the option values found in `settings` (the repo's
/// `.claude/settings{,.local}.json` and the user's `settings.json`). Pure reads.
fn classify_reach(repo: &Path, settings: &[PathBuf], parent: ParentBlock) -> Reach {
    let mut set = false;
    for file in settings {
        let Ok(text) = fs::read_to_string(file) else {
            continue;
        };
        let Ok(doc) = json::parse(&text) else {
            continue;
        };
        if let Some(Value::Object(plugins)) = doc.path(&["pluginConfigs"])
            && let Some((name, _)) = plugins
                .iter()
                .find(|(k, _)| k.starts_with("cc-plugin-agents-md") && *k != AGENTS_MD_PLUGIN)
        {
            return Reach::Unknown(format!(
                "{} configures {name}, not {AGENTS_MD_PLUGIN}: Claude may have renamed the plugin",
                file.display()
            ));
        }
        match current_setting(file, INSTRUCTION_FILES_POINTER) {
            Ok(Some(v)) if v == INSTRUCTION_FILES_VALUE => set = true,
            Ok(Some(v)) if KNOWN_INSTRUCTION_FILES.contains(&v.as_str()) => {}
            Ok(Some(v)) => {
                return Reach::Unknown(format!(
                    "{} sets instructionFiles to {v:?}, a value this vibe does not know",
                    file.display()
                ));
            }
            _ => {}
        }
    }
    let claude = repo.join("CLAUDE.md");
    if fs::symlink_metadata(&claude).is_err() {
        return Reach::Fine;
    }
    if parent == ParentBlock::Imports {
        // The checkout parent's vibe block already loads this repo's `AGENTS.md`.
        return if set { Reach::DoubleLoad } else { Reach::Fine };
    }
    let symlinked = matches!(
        (fs::canonicalize(&claude), fs::canonicalize(repo.join("AGENTS.md"))),
        (Ok(c), Ok(a)) if c == a
    );
    match (claude_md_reaches_agents(repo), symlinked, set) {
        (true, false, true) => Reach::DoubleLoad,
        (false, _, false) => Reach::Unreached,
        _ => Reach::Fine,
    }
}

/// Do the instructions reach Claude: the repository doctor looks at (`--local`, else the
/// working directory) when its `AGENTS.md` holds the vibe block. Settings are read from the
/// repo and from the user's Claude directory (`HOME` / `CLAUDE_CONFIG_DIR`, as pinned in `Paths`).
fn instruction_reach_checks(c: &Inputs, o: &mut Out) {
    let Some(repo) = c.repo.or(c.cwd) else { return };
    if !crate::cmd::install::holds_vibe_block(repo) {
        return;
    }
    let settings = [
        repo.join(".claude").join("settings.json"),
        repo.join(".claude").join("settings.local.json"),
        c.paths.claude_dir.join("settings.json"),
    ];
    let h = Harness::Claude;
    let parent = parent_block(repo);
    match classify_reach(repo, &settings, parent) {
        Reach::Fine => {}
        Reach::Unreached => {
            let again = if parent == ParentBlock::Omits {
                " \u{2014} the checkout parent's vibe block omits this repo: re-run `vibe install --claude-cloud` from the parent"
            } else {
                ""
            };
            o.warn(
                "instructions-unreached",
                h,
                format!(
                    "{}/CLAUDE.md does not load AGENTS.md, so Claude never sees the vibe instructions \u{2014} add a line `@AGENTS.md` to CLAUDE.md, or at user scope run `echo '{{\"instructionFiles\":\"{INSTRUCTION_FILES_VALUE}\"}}' | claude plugin configure {AGENTS_MD_PLUGIN} --values-stdin`{again}",
                    repo.display()
                ),
            );
        }
        Reach::DoubleLoad if parent == ParentBlock::Imports => o.warn(
            "instructions-double-load",
            h,
            format!(
                "the checkout parent's vibe block imports {0}/AGENTS.md and instructionFiles is {INSTRUCTION_FILES_VALUE:?}: AGENTS.md loads twice \u{2014} drop the option, or the parent block",
                repo.display()
            ),
        ),
        Reach::DoubleLoad => o.warn(
            "instructions-double-load",
            h,
            format!(
                "{}/CLAUDE.md imports @AGENTS.md and instructionFiles is {INSTRUCTION_FILES_VALUE:?}: AGENTS.md loads twice \u{2014} drop one of them",
                repo.display()
            ),
        ),
        Reach::Unknown(why) => o.warn(
            "instruction-option-unknown",
            h,
            format!("instruction option unknown: {why}; whether AGENTS.md loads was not checked"),
        ),
    }
}

/// The cloud hint: in a cloud session, when the Claude plugin is not verified at user scope
/// (not recorded, not listed, unreadable, or listed at another scope).
fn cloud_hint(c: &Inputs, hosts: &[Harness], o: &mut Out) {
    if !c.cloud {
        return;
    }
    let claude_ok = hosts.contains(&Harness::Claude)
        && !o.list.iter().any(|f| {
            f.host == Some(Harness::Claude)
                && matches!(
                    f.name,
                    "claude-plugin-scope"
                        | "plugin-not-installed"
                        | "plugin-not-listed"
                        | "plugin-list-failed"
                        | "plugin-install-incomplete"
                        | "host-cli-missing"
                )
        });
    if !claude_ok {
        o.add(
            "cloud-install-hint",
            Severity::Warning,
            None,
            "in a Claude Code on the web session use `vibe install --claude-cloud` from the environment setup script; see README".to_string(),
        );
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
            if let Some(action) = c.state.owned.plugin_actions.get(&plugin_key(h, c.repo))
                && action.installed
            {
                let plugin = Path::new(&action.marketplace_dir).join("omp/skills");
                for name in ["vibe", "flow", "spec", "review", "task", "config"] {
                    let a = plugin.join(name).join("SKILL.md");
                    let b = c.paths.agents_skills.join(name).join("SKILL.md");
                    if a.is_file() && b.is_file() {
                        o.warn("omp-duplicate-skills", h,
                            format!("OMP sees {name} twice: {} and {}", a.display(), b.display()));
                    }
                }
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
    path_checks(c, &bins, &mut o);
    link_checks(c, &bins, &mut o);
    repo_marketplace_checks(c, &mut o);
    instruction_reach_checks(c, &mut o);
    cloud_hint(c, hosts, &mut o);
    o.list
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod marketplace_registration_tests {
    use super::{parse_droid_marketplace, parse_omp_marketplace};

    #[test]
    fn droid_native_table_distinguishes_name_and_source_with_spaces() {
        let listing = "MARKETPLACE              SOURCE                                     PLUGINS  DISPLAY NAME\na space                  local:/tmp/vibe-droid-native/a space             0  space\nclaude-plugins-official  github:anthropics/claude-plugins-official      316  —\n";
        assert_eq!(
            parse_droid_marketplace(listing, "claude-plugins-official")
                .unwrap()
                .as_deref(),
            Some("github:anthropics/claude-plugins-official")
        );
        assert_eq!(
            parse_droid_marketplace(listing, "a space")
                .unwrap()
                .as_deref(),
            Some("local:/tmp/vibe-droid-native/a space")
        );
        assert_eq!(
            parse_droid_marketplace("No marketplaces registered.\n", "x").unwrap(),
            None
        );
        assert!(parse_droid_marketplace("unrecognized", "x").is_err());
        assert!(
            parse_droid_marketplace("MARKETPLACE  SOURCE  PLUGINS  DISPLAY NAME\nbroken", "x")
                .is_err()
        );
    }

    #[test]
    fn droid_wrapped_unrelated_source_does_not_hide_official_marketplace() {
        let listing = "MARKETPLACE              SOURCE                                                PLUGINS  DISPLAY NAME\n0.5.0                    local:/tmp/vibe-droid-native/clean-home/.local/share        1  vibe\n                         /vibe/plugins/0.5.0\nclaude-plugins-official  github:anthropics/claude-plugins-official                 316  —\n";
        assert_eq!(
            parse_droid_marketplace(listing, "claude-plugins-official")
                .unwrap()
                .as_deref(),
            Some("github:anthropics/claude-plugins-official")
        );
        assert!(parse_droid_marketplace(listing, "0.5.0").is_err());
    }

    #[test]
    fn omp_native_table_preserves_spaces_in_source() {
        assert_eq!(
            parse_omp_marketplace("Configured Marketplaces:\n  name  /tmp/a space\n", "name")
                .unwrap()
                .as_deref(),
            Some("/tmp/a space")
        );
        assert_eq!(
            parse_omp_marketplace("No marketplaces configured\n", "name").unwrap(),
            None
        );
    }
}
