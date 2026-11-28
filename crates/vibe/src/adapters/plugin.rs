//! Installing the vibe plugin through a host's own plugin CLI (Claude, Codex, Droid).
//!
//! `vibe install` lays the local marketplace down (see [`crate::payload`]) and then runs, per
//! host, the host's `plugin` commands against that directory. Each run is recorded in the state
//! as a [`PluginAction`]; a changed version, binary path, directory or scope is an upgrade: the
//! recorded plugin and marketplace are removed, then the new ones are added.
use std::path::{Path, PathBuf};

use vibe_core::markers::Style;

use super::{Ctx, shared};
use crate::paths::{Harness, Scope};
use crate::plan::{CliOp, Note, OwnedEdit, PlanItem, Projection, block_item};
use crate::state::{PluginAction, plugin_key};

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
    matches!(h, Harness::Claude | Harness::Codex | Harness::Droid)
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
fn project_dir(h: Harness, scope: &Scope) -> Option<&Path> {
    match scope {
        Scope::Local(dir) if h != Harness::Codex => Some(dir),
        _ => None,
    }
}

/// Droid registers a local marketplace under its directory's name; the others use the name in
/// the marketplace manifest.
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

fn push_cli(
    p: &mut Projection,
    host: Harness,
    args: Vec<String>,
    cwd: Option<PathBuf>,
    best_effort: bool,
) -> usize {
    p.items.push(PlanItem::ClaudeCli {
        op: CliOp::PluginCli {
            host,
            args,
            cwd,
            best_effort,
        },
    });
    p.items.len() - 1
}

fn add_marketplace_args(h: Harness, dir: &str, flag: &str) -> Vec<String> {
    match h {
        Harness::Claude => strings(&["marketplace", "add", dir, "--scope", flag]),
        _ => strings(&["marketplace", "add", dir]),
    }
}

fn install_args(h: Harness, plugin: &str, flag: &str) -> Vec<String> {
    match h {
        Harness::Claude => strings(&["install", plugin, "-s", flag, "-y"]),
        Harness::Codex => strings(&["add", plugin]),
        _ => strings(&["install", plugin, "--scope", flag]),
    }
}

fn uninstall_args(h: Harness, plugin: &str, flag: &str) -> Vec<String> {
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

/// Another recorded action of `h` that uses the marketplace registration of `name`. Every
/// host registers a marketplace once for the user, whatever the plugin scope, so two scopes
/// share one registration: it is added once and removed with the last user.
fn used_elsewhere(ctx: &Ctx, h: Harness, key: &str, name: &str, dir: &str) -> bool {
    ctx.state.owned.plugin_actions.iter().any(|(k, a)| {
        k != key && is_host_key(k, h) && a.marketplace == name && a.marketplace_dir == dir
    })
}

fn is_host_key(key: &str, h: Harness) -> bool {
    key == h.id()
        || key
            .strip_prefix(h.id())
            .is_some_and(|rest| rest.starts_with('@'))
}

/// Plans the removal of the recorded action `old`: the plugin, then its marketplace. Each
/// call is best-effort (the user may have removed it), and the record is dropped when the
/// last one ran.
fn plan_removal(ctx: &Ctx, h: Harness, key: &str, old: &PluginAction, p: &mut Projection) {
    let (flag, repo) = parse_scope(&old.scope);
    push_cli(
        p,
        h,
        uninstall_args(h, &old.plugin, flag),
        repo.clone(),
        true,
    );
    let mut last = p.items.len() - 1;
    if !used_elsewhere(ctx, h, key, &old.marketplace, &old.marketplace_dir) {
        last = push_cli(p, h, remove_marketplace_args(&old.marketplace), repo, true);
    }
    p.edits.push((
        last,
        OwnedEdit::PluginAction {
            key: key.to_string(),
            action: None,
        },
    ));
}

fn codex_block_key(repo: &Path) -> String {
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

fn legacy_hook_path(ctx: &Ctx, h: Harness) -> PathBuf {
    match h {
        Harness::Claude => ctx.paths.claude_dir.join("settings.json"),
        Harness::Codex => ctx.paths.codex_dir.join("hooks.json"),
        _ => ctx.paths.factory_dir.join("hooks.json"),
    }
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
    if current != Some(&want) {
        if let Some(old) = current {
            plan_removal(ctx, h, &key, old, &mut p);
        }
        let repo = project_dir(h, &t.scope).map(Path::to_path_buf);
        let flag = scope_flag(&t.scope);
        let registered = used_elsewhere(ctx, h, &key, &want.marketplace, &want.marketplace_dir);
        if !registered {
            push_cli(
                &mut p,
                h,
                add_marketplace_args(h, &want.marketplace_dir, flag),
                repo.clone(),
                false,
            );
        }
        let at = push_cli(&mut p, h, install_args(h, &want.plugin, flag), repo, false);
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
    match &t.scope {
        Scope::Global => {
            p.merge(shared::hook_uninstall(ctx, h, &legacy_hook_path(ctx, h)));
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
    for (key, action) in ctx
        .state
        .owned
        .plugin_actions
        .iter()
        .filter(|(k, _)| is_host_key(k, h))
    {
        plan_removal(ctx, h, key, action, &mut p);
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
    p
}
