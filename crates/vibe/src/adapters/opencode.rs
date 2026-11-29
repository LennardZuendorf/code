//! OpenCode: the vibe V2 plugin file (`payload/opencode/vibe.ts`).
//!
//! `opencode plugin add` only takes an npm or git specifier (verified with opencode 2.4.1: a
//! local directory or `file://` path is refused), so vibe lays the file down itself:
//!
//! - global: `~/.config/opencode/plugins/vibe.ts`;
//! - local: `<repo>/.opencode/plugins/vibe.ts`, which opencode loads for that repository.
//!
//! The shim carries the hooks and also what the old `vibe-store.js` plugin did (the store's
//! MCP servers and `AGENTS.md`). That legacy file is removed at install (migration).
use std::path::{Path, PathBuf};

use super::Ctx;
use crate::paths::{Harness, Paths, Scope};
use crate::plan::{Note, OwnedEdit, PlanItem, Projection, guard_target};
use crate::state::plugin_key;

/// First line of the shim; a file without it is never overwritten or removed.
pub const PLUGIN_MARKER: &str = "// vibe:opencode-shim v1";
/// First line of the V1 store plugin an earlier vibe wrote as `vibe-store.js`.
pub const LEGACY_MARKER: &str = "// vibe:store-plugin v1";

/// The shim text for the installing binary `bin`; `None` when the path cannot be rendered.
pub fn plugin_bytes(bin: &Path) -> Option<String> {
    crate::payload::shim_text("opencode", bin, env!("CARGO_PKG_VERSION")).ok()
}

/// The global plugin file.
pub fn global_plugin(paths: &Paths) -> PathBuf {
    paths.opencode_dir.join("plugins").join("vibe.ts")
}

/// The plugin file of the repository `repo`.
pub fn local_plugin(repo: &Path) -> PathBuf {
    repo.join(".opencode").join("plugins").join("vibe.ts")
}

fn legacy_plugin(paths: &Paths) -> PathBuf {
    paths.opencode_dir.join("plugins").join("vibe-store.js")
}

/// The state key a plugin file is recorded under: `opencode`, or `opencode@<repo>`.
fn key(scope: &Scope) -> String {
    match scope {
        Scope::Global => plugin_key(Harness::Opencode, None),
        Scope::Local(repo) => plugin_key(Harness::Opencode, Some(repo)),
    }
}

fn record(key: &str, path: Option<String>) -> OwnedEdit {
    OwnedEdit::PluginFile {
        key: key.to_string(),
        path,
    }
}

/// Plans the shim at `path`, recorded under `key`: written when absent or different, left
/// alone when it is not vibe's.
fn place(ctx: &Ctx, key: &str, path: PathBuf) -> Projection {
    let Some(bytes) = plugin_bytes(ctx.vibe_bin) else {
        return Projection::refused(Note::Refused(format!(
            "opencode plugin: {} cannot be written into the shim \u{2014} not written",
            ctx.vibe_bin.display()
        )));
    };
    let current = match guard_target(ctx.paths, &path) {
        Ok(c) => c,
        Err(n) => return Projection::refused(n),
    };
    if let Some(text) = &current
        && text.lines().next() != Some(PLUGIN_MARKER)
    {
        return Projection::refused(Note::Refused(format!(
            "opencode plugin: {} is not vibe-owned (not overwritten); remove or rename it to let vibe install its hooks, or keep it if it already supplies them",
            path.display()
        )));
    }
    let shown = path.display().to_string();
    let mut p = Projection::default();
    if current.as_deref() == Some(bytes.as_str()) {
        if ctx.state.owned.plugins.get(key) != Some(&shown) {
            p.edits.push((usize::MAX, record(key, Some(shown))));
        }
        return p;
    }
    p.items.push(PlanItem::FileWrite {
        harness: Harness::Opencode,
        show: shown.clone(),
        path,
        bytes: bytes.into_bytes(),
    });
    p.edits.push((0, record(key, Some(shown.clone()))));
    if current.is_none() {
        p.edits.push((0, OwnedEdit::Created { path: shown }));
    }
    p
}

/// The legacy `vibe-store.js`, when it is there and still vibe's; `Ok(None)` when absent.
fn legacy_file(ctx: &Ctx) -> Result<Option<PathBuf>, Note> {
    let path = legacy_plugin(ctx.paths);
    Ok(guard_target(ctx.paths, &path)?
        .filter(|text| text.lines().next() == Some(LEGACY_MARKER))
        .map(|_| path))
}

/// Plans the removal of the legacy plugin (migration). Its record is replaced by the new
/// plugin's; a legacy file that is not vibe's is left alone.
fn migrate_legacy(ctx: &Ctx, p: &mut Projection) {
    match legacy_file(ctx) {
        Ok(Some(path)) => {
            p.notes.push(Note::Info(format!(
                "opencode: replaced the legacy plugin {} with plugins/vibe.ts",
                path.display()
            )));
            p.items.push(PlanItem::FileRemove {
                harness: Harness::Opencode,
                show: path.display().to_string(),
                path,
            });
        }
        Ok(None) => {}
        Err(n) => p.notes.push(n),
    }
}

/// Plans the global plugin and the migration of the legacy one. The legacy file stays when the
/// new file cannot be written.
fn global(ctx: &Ctx) -> Projection {
    let mut p = place(ctx, &key(&Scope::Global), global_plugin(ctx.paths));
    if !p.notes.iter().any(|n| matches!(n, Note::Refused(_))) {
        let mut legacy = Projection::default();
        migrate_legacy(ctx, &mut legacy);
        legacy.merge(p);
        p = legacy;
    }
    p
}

/// Plans the plugin file of `scope` for `vibe install`. Local scope writes the repository's
/// plugin file only; the global file is the user's own and is not touched. A global plugin
/// that is already installed is planned by [`project`], so it is not planned twice.
pub fn plan_install(ctx: &Ctx, scope: &Scope) -> Projection {
    match scope {
        Scope::Global if projects_global(ctx) => Projection::default(),
        Scope::Global => global(ctx),
        Scope::Local(repo) => place(ctx, &key(scope), local_plugin(repo)),
    }
}

/// True when a global plugin of vibe's is already installed (recorded, or the legacy file):
/// the store projection then keeps it current, see [`project`].
pub fn projects_global(ctx: &Ctx) -> bool {
    let recorded = ctx.state.owned.plugins.get(Harness::Opencode.id());
    let ours = global_plugin(ctx.paths).display().to_string();
    recorded == Some(&ours) || matches!(legacy_file(ctx), Ok(Some(_)))
}

/// Keeps an installed global plugin current (`vibe sync`, the session hook): it is rewritten
/// when the binary moved, and a legacy `vibe-store.js` is migrated. Nothing is created from
/// scratch here; `vibe install` creates the plugin.
pub fn project(ctx: &Ctx, _h: Harness) -> Projection {
    if projects_global(ctx) {
        global(ctx)
    } else {
        Projection::default()
    }
}

/// Plans the global plugin, as `vibe install --global` does.
pub fn plan_hook_install(ctx: &Ctx, _h: Harness) -> Projection {
    plan_install(ctx, &Scope::Global)
}

/// Plans the removal of every plugin file recorded for OpenCode, global, local and legacy,
/// each only while it still carries vibe's marker.
pub fn plan_uninstall(ctx: &Ctx, _h: Harness) -> Projection {
    let id = Harness::Opencode.id();
    let mut p = plan_remove_files(ctx, |k| {
        k == id || k.strip_prefix(id).is_some_and(|r| r.starts_with('@'))
    });
    // A legacy file vibe wrote before it was recorded (or whose record was lost).
    if let Ok(Some(path)) = legacy_file(ctx)
        && !p
            .items
            .iter()
            .any(|i| matches!(i, PlanItem::FileRemove { path: q, .. } if *q == path))
    {
        p.items.push(PlanItem::FileRemove {
            harness: Harness::Opencode,
            show: path.display().to_string(),
            path,
        });
    }
    p
}

/// Plans the removal of the plugin file of `repo` (`vibe uninstall --local`), found by its
/// path in the repository, not through the state: the file moves with the repository. It goes
/// only while it carries vibe's marker; the record under `key` is dropped when there is one.
/// The global plugin and the legacy file are not touched.
pub fn plan_uninstall_project(ctx: &Ctx, repo: &Path, key: &str) -> Projection {
    let mut p = Projection::default();
    let path = local_plugin(repo);
    let has_record = ctx.state.owned.plugins.contains_key(key);
    match guard_target(ctx.paths, &path) {
        Err(n) => p.notes.push(n),
        Ok(None) => {
            if has_record {
                p.edits.push((usize::MAX, record(key, None)));
            }
        }
        Ok(Some(text)) if text.lines().next() != Some(PLUGIN_MARKER) => {
            p.notes.push(Note::Kept(format!(
                "opencode plugin: {} is not vibe's \u{2014} kept",
                path.display()
            )));
            if has_record {
                p.edits.push((usize::MAX, record(key, None)));
            }
        }
        Ok(Some(_)) => {
            p.items.push(PlanItem::FileRemove {
                harness: Harness::Opencode,
                show: path.display().to_string(),
                path,
            });
            if has_record {
                p.edits.push((0, record(key, None)));
            }
        }
    }
    p
}

fn plan_remove_files(ctx: &Ctx, keep: impl Fn(&str) -> bool) -> Projection {
    let mut p = Projection::default();
    for (k, recorded) in ctx.state.owned.plugins.iter().filter(|(k, _)| keep(k)) {
        let path = PathBuf::from(recorded);
        match guard_target(ctx.paths, &path) {
            Err(n) => p.notes.push(n),
            Ok(None) => p.edits.push((usize::MAX, record(k, None))),
            Ok(Some(text))
                if !matches!(text.lines().next(), Some(PLUGIN_MARKER | LEGACY_MARKER)) =>
            {
                p.notes.push(Note::Kept(format!(
                    "opencode plugin: {recorded} is not vibe's \u{2014} kept"
                )));
                p.edits.push((usize::MAX, record(k, None)));
            }
            Ok(Some(_)) => {
                let at = p.items.len();
                p.items.push(PlanItem::FileRemove {
                    harness: Harness::Opencode,
                    show: recorded.clone(),
                    path,
                });
                p.edits.push((at, record(k, None)));
            }
        }
    }
    p
}
