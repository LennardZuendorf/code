//! The official marketplace's plugins: `superpowers` on every plugin host, `feature-dev` on
//! Claude. Planning only — `vibe install` runs the argv at apply time.
//!
//! The ids, the marketplace name and the source below were read from the catalogue in
//! `~/.claude/plugins/marketplaces/claude-plugins-official/.claude-plugin/marketplace.json`;
//! the argv forms were run against each host CLI. See `docs/spec/features/plugin-defaults/`.
use super::Ctx;
use super::plugin::{PluginTarget, add_marketplace_args, install_args, push_cli, uninstall_args};
use crate::paths::{Harness, Scope};
use crate::plan::{Note, OnFailure, OwnedEdit, Projection};

/// The marketplace Anthropic publishes, and the name every host registers it under.
pub const MARKETPLACE: &str = "claude-plugins-official";
/// What Claude's and Codex's CLIs accept: `owner/repo`.
const SOURCE_REPO: &str = "anthropics/claude-plugins-official";
/// What Droid's CLI requires: a git URL.
const SOURCE_URL: &str = "https://github.com/anthropics/claude-plugins-official.git";

/// The plugins to install when nothing overrides the choice.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum SetChoice {
    /// `vibe install` without `--plugin` or `--no-plugins`.
    #[default]
    Default,
    /// `--plugin ID` (repeatable) or `--no-plugins` (empty).
    Set(Vec<String>),
}

/// True when `h` can install a plugin from a marketplace.
pub fn supports(h: Harness) -> bool {
    matches!(
        h,
        Harness::Claude | Harness::Codex | Harness::Droid | Harness::Omp
    )
}

/// The plugins `vibe install` gives `h` when nothing overrides it.
pub fn defaults(h: Harness) -> &'static [&'static str] {
    match h {
        Harness::Claude => &["feature-dev", "superpowers"],
        _ => &["superpowers"],
    }
}

/// Why `h` cannot take these plugins; `None` when it can.
pub fn skip_note(h: Harness) -> Option<Note> {
    match h {
        Harness::Opencode => Some(Note::Skipped(
            "opencode: superpowers not installed \u{2014} `opencode plugin add` takes an npm or git JS plugin, not a marketplace plugin".to_string(),
        )),
        Harness::Hermes => Some(Note::Skipped(
            "hermes: superpowers not installed \u{2014} Hermes needs plugin.yaml or a portable plugin.json; obra/superpowers ships neither".to_string(),
        )),
        _ => None,
    }
}

/// The set to install for `h`: the CLI choice, else the store's `plugins.install`, else the
/// host default. Sorted and deduplicated, so the record does not churn on ordering.
pub fn resolve(choice: &SetChoice, configured: Option<&[String]>, h: Harness) -> Vec<String> {
    let mut ids: Vec<String> = match choice {
        SetChoice::Set(ids) => ids.clone(),
        SetChoice::Default => match configured {
            Some(ids) => ids.to_vec(),
            None => defaults(h).iter().map(|s| (*s).to_string()).collect(),
        },
    };
    ids.retain(|id| !id.trim().is_empty());
    ids.sort();
    ids.dedup();
    ids
}

/// The source `h`'s marketplace add takes.
fn source(h: Harness) -> &'static str {
    match h {
        Harness::Claude => SOURCE_REPO,
        _ => SOURCE_URL,
    }
}

/// Plans the marketplace calls that bring `h` to `choice`. Extras are user-scope: a project
/// install leaves them to the global run.
pub fn plan_install(ctx: &Ctx, h: Harness, t: &PluginTarget, choice: &SetChoice) -> Projection {
    if let Some(note) = skip_note(h) {
        return Projection {
            notes: vec![note],
            ..Projection::default()
        };
    }
    if !matches!(t.scope, Scope::Global) {
        return Projection {
            notes: vec![Note::Skipped(format!(
                "{}: marketplace plugins are user-scope \u{2014} the global run installs them",
                h.id()
            ))],
            ..Projection::default()
        };
    }
    let want: Vec<String> = resolve(choice, ctx.store.config.plugin_install.as_deref(), h)
        .iter()
        .map(|id| format!("{id}@{MARKETPLACE}"))
        .collect();
    let have = ctx
        .state
        .owned
        .extra_plugins
        .get(h.id())
        .cloned()
        .unwrap_or_default();
    let dropped: Vec<&String> = have.iter().filter(|id| !want.contains(id)).collect();
    let added: Vec<&String> = want.iter().filter(|id| !have.contains(id)).collect();
    if dropped.is_empty() && added.is_empty() {
        return Projection::default();
    }
    let mut p = Projection::default();
    // Droid refuses a marketplace it already has, so the add is planned only when no record
    // says this host was pointed at the marketplace before.
    if have.is_empty() && !added.is_empty() {
        push_cli(
            &mut p,
            h,
            add_marketplace_args(h, source(h), "user"),
            None,
            OnFailure::Fail,
        );
    }
    let mut last = None;
    for id in dropped {
        last = Some(push_cli(
            &mut p,
            h,
            uninstall_args(h, id, "user"),
            None,
            OnFailure::Continue,
        ));
    }
    for id in &added {
        last = Some(push_cli(
            &mut p,
            h,
            install_args(h, id, "user"),
            None,
            OnFailure::Fail,
        ));
    }
    p.edits.push((
        last.unwrap_or(usize::MAX),
        OwnedEdit::ExtraPlugins {
            host: h,
            plugins: want,
        },
    ));
    p
}

/// Plans the removal of what [`plan_install`] recorded for `h`. The marketplace itself stays:
/// it may predate vibe, and other plugins depend on it.
pub fn plan_uninstall(ctx: &Ctx, h: Harness) -> Projection {
    let mut p = Projection::default();
    let Some(plugins) = ctx.state.owned.extra_plugins.get(h.id()) else {
        return p;
    };
    let mut last = None;
    for id in plugins {
        last = Some(push_cli(
            &mut p,
            h,
            uninstall_args(h, id, "user"),
            None,
            OnFailure::GoneIfAbsent,
        ));
    }
    p.edits.push((
        last.unwrap_or(usize::MAX),
        OwnedEdit::ExtraPlugins {
            host: h,
            plugins: Vec::new(),
        },
    ));
    p
}

/// The plugins `vibe install` would give `h` now, resolved from `ctx` alone.
pub fn wanted(ctx: &Ctx, h: Harness) -> Vec<String> {
    resolve(
        &SetChoice::Default,
        ctx.store.config.plugin_install.as_deref(),
        h,
    )
}
