//! The findings `vibe doctor` reports. Every finding has a stable machine name, a severity
//! and (when it concerns one) a host. Nothing here writes: files are read, and the only
//! programs run are `<host> plugin list` and `<recorded vibe> --version`.
use std::collections::BTreeSet;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use vibe_core::json::{self, Value};
use vibe_core::markers::{self, Style};

use super::find_on_path;
use crate::adapters::{hermes, opencode};
use crate::cmd::common;
use crate::paths::{Harness, Paths};
use crate::state::{PluginAction, State, plugin_key};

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

/// Runs `cmd` for at most `limit`; its stdout and stderr, joined, and whether it succeeded.
fn run(cmd: &mut Command, limit: Duration) -> Result<(bool, String), String> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) if start.elapsed() < limit => std::thread::sleep(Duration::from_millis(15)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("no answer after {}s", limit.as_secs()));
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    let mut text = String::new();
    for pipe in [
        child.stdout.take().map(|p| Box::new(p) as Box<dyn Read>),
        child.stderr.take().map(|p| Box::new(p) as Box<dyn Read>),
    ]
    .into_iter()
    .flatten()
    {
        let mut buf = Vec::new();
        let _ = { pipe }.take(1 << 20).read_to_end(&mut buf);
        text.push_str(&String::from_utf8_lossy(&buf));
        text.push('\n');
    }
    Ok((status.success(), text))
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

/// True when the listing says the plugin `id` is installed but not enabled: the word
/// `disabled` within the entry (its line and the next four, up to a blank line).
fn listed_disabled(listing: &str, id: &str) -> bool {
    let lines: Vec<&str> = listing.lines().collect();
    lines.iter().enumerate().any(|(i, l)| {
        l.contains(id)
            && lines[i..]
                .iter()
                .take(5)
                .enumerate()
                .take_while(|(n, l)| *n == 0 || !l.trim().is_empty())
                .any(|(_, l)| l.to_lowercase().contains("disabled"))
    })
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
    match run(&mut cmd, LIST_TIMEOUT) {
        Err(e) => o.fail(
            "plugin-list-failed",
            h,
            format!("`{} plugin list`: {e}", program(h)),
        ),
        Ok((false, text)) => o.fail(
            "plugin-list-failed",
            h,
            format!(
                "`{} plugin list` failed: {}",
                program(h),
                common::one_line(&text)
            ),
        ),
        Ok((true, text)) if !text.contains(&a.plugin) => o.fail(
            "plugin-not-listed",
            h,
            format!(
                "`{} plugin list` does not show {} \u{2014} run `vibe install --{}`",
                program(h),
                a.plugin,
                h.id()
            ),
        ),
        Ok((true, text)) if listed_disabled(&text, &a.plugin) => o.fail(
            "plugin-disabled",
            h,
            format!("{} is installed but disabled in {}", a.plugin, program(h)),
        ),
        Ok(_) => {}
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
        match run(Command::new(path).arg("--version"), VERSION_TIMEOUT) {
            Ok((true, text)) => Some(text),
            Ok((false, text)) => {
                o.fail(
                    "hook-binary-unrunnable",
                    h,
                    format!("{bin} --version failed: {}", common::one_line(&text)),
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
    if theirs(&global).is_some() {
        o.warn(
            "opencode-user-owned-plugin",
            h,
            format!(
                "{} is not vibe's, so vibe never overwrites it. It already supplies its own hooks (its plugin id is `vibe-flow`), and a vibe plugin in a repository would fire the same hooks twice",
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
            let hub = c.paths.agents_skills.join("spec");
            if fs::symlink_metadata(hub).is_ok() {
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
                "{}'s patch tools are not path-guarded: the spec/flow guard sees edit and write tools only",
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
    }
    let bins = std::mem::take(&mut o.bins);
    for (h, bin) in &bins {
        bin_checks(*h, bin, &mut o);
    }
    link_checks(c, &bins, &mut o);
    o.list
}
