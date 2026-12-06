//! Installing the vibe plugin through a host's own plugin CLI (Claude, Codex, Droid, OMP).
//!
//! `vibe install` lays the local marketplace down (see [`crate::payload`]) and then runs, per
//! host, the host's `plugin` commands against that directory. Each run is recorded in the state
//! as a [`PluginAction`]; a changed version, binary path, directory or scope is an upgrade: the
//! recorded plugin and marketplace are removed, then the new ones are added.
use std::path::{Path, PathBuf};

use vibe_core::markers::Style;

use super::{Ctx, shared};
use crate::paths::{Harness, Scope};
use crate::plan::{CliOp, Note, OnFailure, OwnedEdit, PlanItem, Projection, block_item};
use crate::state::{PluginAction, is_host_key, plugin_key};

/// The plugin's name in every marketplace.
const PLUGIN: &str = "vibe";
/// The marketplace name Claude and Codex register (the directory's manifest names it).
const MARKETPLACE: &str = "vibe";
/// Target key prefix of the project-level Codex config block.
pub(crate) const CODEX_PROJECT_KEY: &str = "codex:plugin-project:";

/// What `vibe install` points the host at.
#[derive(Clone, Debug)]
pub struct PluginTarget {
    /// The marketplace directory (`<data>/plugins/<version>`).
    pub dir: PathBuf,
    /// The vibe version that laid it down.
    pub version: String,
    /// User scope, or the project scope of one repository.
    pub scope: Scope,
}

/// The hosts whose plugin vibe installs through the host's CLI.
pub fn has_plugin_cli(h: Harness) -> bool {
    matches!(
        h,
        Harness::Claude | Harness::Codex | Harness::Droid | Harness::Omp
    )
}

/// `user` or `project`, as the host CLIs spell a scope.
fn scope_flag(scope: &Scope) -> &'static str {
    match scope {
        Scope::Global => "user",
        Scope::Local(_) => "project",
    }
}

/// The repository a project scope names; Codex has no project scope in its CLI, so its
/// install is always the user's.
pub(crate) fn project_dir(h: Harness, scope: &Scope) -> Option<&Path> {
    match scope {
        Scope::Local(dir) if h != Harness::Codex => Some(dir),
        _ => None,
    }
}

/// Droid registers a local marketplace under its directory's name; the others (OMP included,
/// verified with omp 19.2.1: it uses the `name` of `.omp-plugin/marketplace.json`) use the name
/// in the marketplace manifest. The one place that names a host's marketplace.
fn marketplace_name(h: Harness, dir: &Path) -> String {
    match h {
        Harness::Droid => dir.file_name().map_or_else(
            || MARKETPLACE.to_string(),
            |n| n.to_string_lossy().into_owned(),
        ),
        _ => MARKETPLACE.to_string(),
    }
}

fn desired(ctx: &Ctx, h: Harness, t: &PluginTarget) -> PluginAction {
    let marketplace = marketplace_name(h, &t.dir);
    PluginAction {
        marketplace_dir: t.dir.display().to_string(),
        plugin: format!("{PLUGIN}@{marketplace}"),
        marketplace,
        version: t.version.clone(),
        vibe_bin: ctx.vibe_bin.display().to_string(),
        scope: match project_dir(h, &t.scope) {
            None => "user".to_string(),
            Some(dir) => format!("project:{}", dir.display()),
        },
        installed: true,
        // Claude's marketplace is the user's whatever the plugin scope; the other hosts take no
        // scope on `marketplace add`, so their records say nothing.
        marketplace_scope: (h == Harness::Claude).then(|| "user".to_string()),
    }
}

/// Splits a recorded scope into the CLI flag value and the repository.
fn parse_scope(scope: &str) -> (&'static str, Option<PathBuf>) {
    match scope.strip_prefix("project:") {
        Some(dir) => ("project", Some(PathBuf::from(dir))),
        None => ("user", None),
    }
}

fn strings(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|s| (*s).to_string()).collect()
}

pub(crate) fn push_cli(
    p: &mut Projection,
    host: Harness,
    args: Vec<String>,
    cwd: Option<PathBuf>,
    on_failure: OnFailure,
) -> usize {
    p.items.push(PlanItem::ClaudeCli {
        op: CliOp::PluginCli {
            host,
            args,
            cwd,
            on_failure,
        },
    });
    p.items.len() - 1
}

/// Claude's marketplace is always registered at user scope: a project-scope add would declare a
/// machine-local `directory` source in the repository's `.claude/settings.json`.
pub(crate) fn add_marketplace_args(h: Harness, dir: &str) -> Vec<String> {
    match h {
        Harness::Claude => strings(&["marketplace", "add", dir, "--scope", "user"]),
        _ => strings(&["marketplace", "add", dir]),
    }
}

pub(crate) fn install_args(h: Harness, plugin: &str, flag: &str) -> Vec<String> {
    match h {
        Harness::Claude => strings(&["install", plugin, "-s", flag, "-y"]),
        Harness::Codex => strings(&["add", plugin]),
        _ => strings(&["install", plugin, "--scope", flag]),
    }
}

pub(crate) fn uninstall_args(h: Harness, plugin: &str, flag: &str) -> Vec<String> {
    match h {
        Harness::Claude => strings(&["uninstall", plugin, "-s", flag]),
        Harness::Codex => strings(&["remove", plugin]),
        _ => strings(&["uninstall", plugin, "--scope", flag]),
    }
}

/// `--scope` is left out on purpose: with it Claude drops only the settings declaration and
/// keeps the registry entry (`known_marketplaces.json`), so the marketplace stays listed.
fn remove_marketplace_args(name: &str) -> Vec<String> {
    strings(&["marketplace", "remove", name])
}

/// Another recorded action of `h` that registered the marketplace `name`. Every host keeps one
/// registration per user, whatever the plugin scope, so two scopes share it: it is removed
/// with its last user.
fn name_in_use(ctx: &Ctx, h: Harness, key: &str, name: &str) -> bool {
    ctx.state
        .owned
        .plugin_actions
        .iter()
        .any(|(k, a)| k != key && is_host_key(k, h) && a.marketplace == name)
}

/// The scope Claude's marketplace was registered at: what the record says, or, for a record
/// from before that was recorded, `user` when the plugin is user-scope too (a global install
/// always registered it for the user).
fn effective_marketplace_scope(h: Harness, a: &PluginAction) -> Option<String> {
    match (&a.marketplace_scope, h) {
        (None, Harness::Claude) if a.scope == "user" => Some("user".to_string()),
        (scope, _) => scope.clone(),
    }
}

/// True when the repository's `.claude/settings.json` declares a marketplace `vibe`.
fn declares_marketplace(repo: &Path) -> bool {
    std::fs::read_to_string(repo.join(".claude").join("settings.json"))
        .ok()
        .and_then(|t| vibe_core::json::parse(&t).ok())
        .is_some_and(|doc| doc.path(&["extraKnownMarketplaces", MARKETPLACE]).is_some())
}

/// Another recorded action of `h` that registered `name` from `dir`: adding it again would be
/// refused (Droid) or pointless.
fn registered_elsewhere(ctx: &Ctx, h: Harness, key: &str, name: &str, dir: &str) -> bool {
    ctx.state.owned.plugin_actions.iter().any(|(k, a)| {
        k != key && is_host_key(k, h) && a.marketplace == name && a.marketplace_dir == dir
    })
}

fn push_uninstall(
    h: Harness,
    old: &PluginAction,
    on_failure: OnFailure,
    p: &mut Projection,
) -> Option<usize> {
    let (flag, repo) = parse_scope(&old.scope);
    old.installed
        .then(|| push_cli(p, h, uninstall_args(h, &old.plugin, flag), repo, on_failure))
}

/// The repository of a Claude project record that still exists. Claude declares the
/// marketplace in the repository's `.claude/settings.json`, and only a removal run there
/// clears that declaration. A deleted repository has nothing to clear and no directory to
/// run in, so it never carries a removal.
fn live_project(h: Harness, a: &PluginAction) -> Option<PathBuf> {
    let (_, repo) = parse_scope(&a.scope);
    repo.filter(|d| h == Harness::Claude && d.is_dir())
}

fn push_market_remove(
    h: Harness,
    old: &PluginAction,
    on_failure: OnFailure,
    cwd: Option<PathBuf>,
    p: &mut Projection,
) -> usize {
    push_cli(
        p,
        h,
        remove_marketplace_args(&old.marketplace),
        cwd,
        on_failure,
    )
}

fn drop_record(key: &str, at: Option<usize>, p: &mut Projection) {
    p.edits.push((
        at.unwrap_or(usize::MAX),
        OwnedEdit::PluginAction {
            key: key.to_string(),
            action: None,
        },
    ));
}

/// Plans the removal of the recorded action `old` for an upgrade: its plugin (when the install
/// ran), then its marketplace when `market` says nobody else needs it. The record is dropped
/// when the last call ran.
fn plan_removal(h: Harness, key: &str, old: &PluginAction, market: bool, p: &mut Projection) {
    let mut last = push_uninstall(h, old, OnFailure::Continue, p);
    if market {
        last = Some(push_market_remove(
            h,
            old,
            OnFailure::Continue,
            live_project(h, old),
            p,
        ));
    }
    drop_record(key, last, p);
}

pub(crate) fn codex_block_key(repo: &Path) -> String {
    format!("{CODEX_PROJECT_KEY}{}", repo.display())
}

const CODEX_ENABLE: &str = "[plugins.\"vibe@vibe\"]\nenabled = true\n";

/// The project-level Codex config: `plugins."vibe@vibe".enabled = true`, in a vibe block.
fn codex_project_config(ctx: &Ctx, h: Harness, repo: &Path) -> Projection {
    let path = repo.join(".codex").join("config.toml");
    let text = match crate::plan::guard_target(ctx.paths, &path) {
        Ok(t) => t.unwrap_or_default(),
        Err(n) => return Projection::refused(n),
    };
    let found = vibe_core::markers::find(&text, Style::Hash, "store")
        .ok()
        .flatten();
    let outside = match &found {
        Some(b) => format!("{}{}", &text[..b.range.start], &text[b.range.end..]),
        None => text.clone(),
    };
    if outside.contains("[plugins.\"vibe@vibe\"]") {
        return Projection {
            notes: vec![Note::Kept(format!(
                "codex: {} already configures vibe@vibe",
                path.display()
            ))],
            ..Projection::default()
        };
    }
    if let Some(b) = &found
        && !text[b.range.end..]
            .lines()
            .map(str::trim)
            .take_while(|t| !t.starts_with('['))
            .all(|t| t.is_empty() || t.starts_with('#'))
    {
        return Projection::refused(Note::Refused(format!(
            "{} has content after the vibe block \u{2014} fix by hand",
            path.display()
        )));
    }
    block_item(
        ctx,
        h,
        &codex_block_key(repo),
        &path,
        Style::Hash,
        Some(CODEX_ENABLE),
    )
}

/// The hooks file an earlier vibe wired a `session-start` entry into; OMP never had one.
fn legacy_hook_path(ctx: &Ctx, h: Harness) -> Option<PathBuf> {
    match h {
        Harness::Claude => Some(ctx.paths.claude_dir.join("settings.json")),
        Harness::Codex => Some(ctx.paths.codex_dir.join("hooks.json")),
        Harness::Droid => Some(ctx.paths.factory_dir.join("hooks.json")),
        _ => None,
    }
}

/// True when the repository's `.claude/settings.json` declares a `directory` marketplace
/// `vibe` whose path no longer exists: what a project-scope marketplace add left behind.
fn declares_dead_marketplace(repo: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(repo.join(".claude").join("settings.json")) else {
        return false;
    };
    let Ok(doc) = vibe_core::json::parse(&text) else {
        return false;
    };
    let Some(source) = doc.path(&["extraKnownMarketplaces", MARKETPLACE, "source"]) else {
        return false;
    };
    source.path(&["source"]).and_then(|v| v.as_str()) == Some("directory")
        && source
            .path(&["path"])
            .and_then(|v| v.as_str())
            .is_some_and(|dir| !Path::new(dir).exists())
}

/// Plans installing (or upgrading) the plugin in `h`. Does nothing for a host without a plugin
/// CLI. A user-scope install also removes vibe's own old `hook session-start` entry: the
/// plugin's hooks replace it.
pub fn plan_install(ctx: &Ctx, h: Harness, t: &PluginTarget) -> Projection {
    let mut p = Projection::default();
    if !has_plugin_cli(h) {
        return p;
    }
    let key = plugin_key(h, project_dir(h, &t.scope));
    let want = desired(ctx, h, t);
    let current = ctx.state.owned.plugin_actions.get(&key);
    let same = current.is_some_and(|c| {
        PluginAction {
            installed: true,
            marketplace_scope: effective_marketplace_scope(h, c),
            ..c.clone()
        } == want
    });
    let done = same && current.is_some_and(|c| c.installed);
    if !done {
        let repo = project_dir(h, &t.scope).map(Path::to_path_buf);
        let flag = scope_flag(&t.scope);
        // `same` and not installed: an earlier install registered the marketplace and stopped
        // before the plugin; only the install call is left.
        if !same {
            if let Some(old) = current {
                let market = !name_in_use(ctx, h, &key, &old.marketplace);
                // A project-scope marketplace add declared a machine-local directory in the
                // repo. While another record keeps the marketplace, only that declaration goes:
                // `--scope project` leaves the user's registration alone.
                if !market
                    && h == Harness::Claude
                    && effective_marketplace_scope(h, old).as_deref() != Some("user")
                    && let Some(dir) = live_project(h, old)
                    && declares_marketplace(&dir)
                {
                    push_cli(
                        &mut p,
                        h,
                        strings(&[
                            "marketplace",
                            "remove",
                            &old.marketplace,
                            "--scope",
                            "project",
                        ]),
                        Some(dir),
                        OnFailure::Continue,
                    );
                }
                plan_removal(h, &key, old, market, &mut p);
            }
            if !registered_elsewhere(ctx, h, &key, &want.marketplace, &want.marketplace_dir) {
                let at = push_cli(
                    &mut p,
                    h,
                    add_marketplace_args(h, &want.marketplace_dir),
                    repo.clone(),
                    OnFailure::Fail,
                );
                // Only the marketplace is registered once this call succeeds: record that, so
                // an uninstall or a retry sees it even if the install call fails.
                p.edits.push((
                    at,
                    OwnedEdit::PluginAction {
                        key: key.clone(),
                        action: Some(PluginAction {
                            installed: false,
                            ..want.clone()
                        }),
                    },
                ));
            }
        }
        let at = push_cli(
            &mut p,
            h,
            install_args(h, &want.plugin, flag),
            repo,
            OnFailure::Fail,
        );
        p.edits.push((
            at,
            OwnedEdit::PluginAction {
                key,
                action: Some(want),
            },
        ));
        if h == Harness::Codex {
            p.notes.push(Note::Info(
                "codex: trust the new hook with /hooks".to_string(),
            ));
        }
    }
    // A declaration no record owns is the user's to remove: with no record, or one made after
    // vibe stopped declaring project marketplaces. An older record owns it, and the upgrade's
    // removal above clears it.
    if h == Harness::Claude
        && current.is_none_or(|c| effective_marketplace_scope(h, c).as_deref() == Some("user"))
        && let Scope::Local(repo) = &t.scope
        && declares_dead_marketplace(repo)
    {
        p.notes.push(Note::Info(format!(
            ".claude/settings.json declares marketplace `{MARKETPLACE}` at a dead path \u{2014} remove `extraKnownMarketplaces.{MARKETPLACE}` by hand"
        )));
    }
    if h == Harness::Codex && matches!(t.scope, Scope::Local(_)) {
        p.notes.push(Note::Info(
            "codex: no project scope; plugin installed for the user, project config enables it"
                .to_string(),
        ));
    }
    match &t.scope {
        Scope::Global => {
            if let Some(path) = legacy_hook_path(ctx, h) {
                p.merge(shared::hook_uninstall(ctx, h, &path));
            }
        }
        Scope::Local(repo) if h == Harness::Codex => {
            p.merge(codex_project_config(ctx, h, repo));
        }
        Scope::Local(_) => {}
    }
    p
}

/// Plans the removal of every plugin action recorded for `h` and, for Codex, the project
/// config blocks.
pub fn plan_uninstall(ctx: &Ctx, h: Harness) -> Projection {
    let mut p = Projection::default();
    let records: Vec<(&String, &PluginAction)> = ctx
        .state
        .owned
        .plugin_actions
        .iter()
        .filter(|(k, _)| is_host_key(k, h))
        .collect();
    // Every record goes, so the marketplace its scopes share is removed once, after every
    // plugin: the last record using a marketplace carries its removal and answers for it.
    let owner = |name: &str| records.iter().rposition(|(_, a)| a.marketplace == name);
    for (i, (key, action)) in records.iter().enumerate() {
        let at = push_uninstall(h, action, OnFailure::GoneIfAbsent, &mut p);
        if owner(&action.marketplace) != Some(i) {
            drop_record(key, at, &mut p);
        }
    }
    for (i, (key, action)) in records.iter().enumerate() {
        if owner(&action.marketplace) != Some(i) {
            continue;
        }
        // One removal per live project (the first clears the registry, the others find it
        // empty and the host says so), or one without a directory when none is live.
        let mut dirs: Vec<PathBuf> = Vec::new();
        for (_, a) in records
            .iter()
            .filter(|(_, a)| a.marketplace == action.marketplace)
        {
            if let Some(d) = live_project(h, a)
                && !dirs.contains(&d)
            {
                dirs.push(d);
            }
        }
        let cwds: Vec<Option<PathBuf>> = if dirs.is_empty() {
            vec![None]
        } else {
            dirs.into_iter().map(Some).collect()
        };
        let mut at = 0;
        for cwd in cwds {
            at = push_market_remove(h, action, OnFailure::GoneIfAbsent, cwd, &mut p);
        }
        drop_record(key, Some(at), &mut p);
    }
    if h == Harness::Codex {
        for key in ctx
            .state
            .targets
            .keys()
            .filter(|k| k.starts_with(CODEX_PROJECT_KEY))
        {
            let repo = Path::new(&key[CODEX_PROJECT_KEY.len()..]);
            let path = repo.join(".codex").join("config.toml");
            let removal = block_item(ctx, h, key, &path, Style::Hash, None);
            p.merge(shared::drop_empty_created(ctx, removal, |bytes| {
                String::from_utf8_lossy(bytes).trim().is_empty()
            }));
        }
    }
    p.merge(super::marketplace::plan_uninstall(ctx, h));
    p
}

/// Plans the removal of the project-scope plugin action recorded under `key` for `h`
/// (`vibe uninstall --local`): that one plugin, and its marketplace only when no other
/// recorded action still needs it. The caller has checked that the action exists. Codex has
/// no project scope: its plugin is the user's and stays; only the project config block of
/// `repo` goes, found by its markers.
pub fn plan_uninstall_project(ctx: &Ctx, h: Harness, repo: &Path, key: &str) -> Projection {
    let mut p = Projection::default();
    if h == Harness::Codex {
        let key = codex_block_key(repo);
        let path = repo.join(".codex").join("config.toml");
        let removal = block_item(ctx, h, &key, &path, Style::Hash, None);
        p.merge(shared::drop_empty_created(ctx, removal, |bytes| {
            String::from_utf8_lossy(bytes).trim().is_empty()
        }));
        p.notes.push(Note::Info(format!(
            "{}: the user-scope plugin stays installed (Codex has no project scope); remove it with `vibe uninstall --codex`",
            h.id()
        )));
        return p;
    }
    let Some(action) = ctx.state.owned.plugin_actions.get(key) else {
        return p;
    };
    let mut last = push_uninstall(h, action, OnFailure::GoneIfAbsent, &mut p);
    if name_in_use(ctx, h, key, &action.marketplace) {
        if h == Harness::Claude {
            p.notes.push(Note::Kept(format!(
                "{}: marketplace {} stays (another install uses it); the repo's .claude/settings.json marketplace declaration remains",
                h.id(),
                action.marketplace
            )));
        }
    } else {
        last = Some(push_market_remove(
            h,
            action,
            OnFailure::GoneIfAbsent,
            live_project(h, action),
            &mut p,
        ));
    }
    drop_record(key, last, &mut p);
    p
}
