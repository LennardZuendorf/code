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

/// A host's plugin listing, or why it could not be obtained.
#[derive(Clone, Debug)]
pub enum Observation {
    Listed(String),
    Unavailable(String),
    Unsupported,
}

/// A listing must contain the complete plugin identity, not a lookalike.
pub fn lists(listing: &str, id: &str) -> bool {
    !entries(listing, id).is_empty()
}

/// Whether a user-scope plugin is listed. Scope-bearing project entries do not satisfy
/// global extras; scope-less output retains compatibility with hosts that omit scope.
pub fn lists_user(h: Harness, listing: &str, id: &str) -> bool {
    entries(listing, id).iter().any(|block| {
        let scope = match h {
            Harness::Claude => block
                .iter()
                .find_map(|line| line.trim().strip_prefix("Scope:"))
                .map(str::trim),
            Harness::Droid => {
                let row = block[0];
                let tail = row.find(id).map(|i| &row[i + id.len()..]).unwrap_or("");
                tail.split_once('[')
                    .and_then(|(_, rest)| rest.split_once(']').map(|(scope, _)| scope.trim()))
                    .or_else(|| {
                        tail.split_whitespace()
                            .find(|word| matches!(*word, "user" | "project" | "local"))
                    })
            }
            Harness::Omp => block[0]
                .rsplit_once('(')
                .and_then(|(_, rest)| rest.split_once(')').map(|(scope, _)| scope.trim())),
            _ => None,
        };
        !matches!(
            scope.map(str::to_ascii_lowercase).as_deref(),
            Some("project" | "local")
        )
    })
}

/// One entry of a plugin listing: the lines that describe the plugin `id`.
///
/// Claude prints a block per plugin (`❯ id`, then indented fields, up to a blank line or the
/// next plugin); Codex, Droid and OMP print one row per plugin, so the entry is that row
/// alone. A line that holds nothing but the id opens a block.
pub(crate) fn entries<'a>(listing: &'a str, id: &str) -> Vec<Vec<&'a str>> {
    let lines: Vec<&str> = listing.lines().collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(at) = line.find(id) else { continue };
        let before = line[..at].chars().next_back();
        let after = line[at + id.len()..].chars().next();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '-' || c == '_')
            || after.is_some_and(|c| c.is_alphanumeric() || c == '-' || c == '_')
        {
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

/// True when the selected scope includes a desired or owned marketplace plugin.
pub fn actionable(
    h: Harness,
    store: &crate::store::Store,
    state: &crate::state::State,
    choice: &SetChoice,
    only: Option<&[&str]>,
) -> bool {
    if !resolve(choice, store.config.plugin_install.as_deref(), h).is_empty() {
        return true;
    }
    state.owned.extra_plugins.get(h.id()).is_some_and(|ids| {
        ids.iter().any(|id| {
            only.is_none_or(|selected| {
                id.strip_suffix(&format!("@{MARKETPLACE}"))
                    .is_some_and(|name| selected.contains(&name))
            })
        })
    })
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
    plan_install_observed(ctx, h, t, choice, None, None, None)
}

/// Reconciles against a live observation when the host can provide one.
pub fn plan_install_observed(
    ctx: &Ctx,
    h: Harness,
    t: &PluginTarget,
    choice: &SetChoice,
    only: Option<&[&str]>,
    observation: Option<&Observation>,
    native_marketplace: Option<&Result<Option<String>, String>>,
) -> Projection {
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
    let mut want: Vec<String> = resolve(choice, ctx.store.config.plugin_install.as_deref(), h)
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
    if let Some(only) = only {
        want.extend(
            have.iter()
                .filter(|id| {
                    !id.strip_suffix(&format!("@{MARKETPLACE}"))
                        .is_some_and(|name| only.contains(&name))
                })
                .cloned(),
        );
        want.sort();
        want.dedup();
    }
    if let Some(Observation::Unavailable(reason)) = observation {
        return Projection {
            notes: vec![Note::Refused(format!(
                "{}: plugin listing failed; extras left pending: {reason}",
                h.id()
            ))],
            ..Projection::default()
        };
    }
    let dropped: Vec<&String> = have.iter().filter(|id| !want.contains(id)).collect();
    let added: Vec<&String> = want
        .iter()
        .filter(|id| {
            let selected = only.is_none_or(|only| {
                id.strip_suffix(&format!("@{MARKETPLACE}"))
                    .is_some_and(|name| only.contains(&name))
            });
            selected
                && match observation {
                    Some(Observation::Listed(listing)) => !lists_user(h, listing, id),
                    _ => !have.contains(id),
                }
        })
        .collect();
    if dropped.is_empty() && added.is_empty() {
        return Projection::default();
    }
    let mut p = Projection::default();
    // Droid refuses a marketplace it already has, so the add is planned only when no record
    // says this host was pointed at the marketplace before.
    let marketplace_visible = matches!(observation, Some(Observation::Listed(listing)) if listing.split_whitespace().any(|token| {
        let token = token.trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '@' | '-' | '_' | '.'));
        token.strip_suffix(&format!("@{MARKETPLACE}")).is_some_and(|id| !id.is_empty() && id.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_'))
    }));
    let native_absent = matches!(native_marketplace, Some(Ok(None)));
    if h == Harness::Droid && !added.is_empty() {
        match native_marketplace {
            Some(Ok(None)) => {}
            Some(Ok(Some(source))) if source == "github:anthropics/claude-plugins-official" => {}
            Some(Ok(Some(_))) => return Projection::refused(Note::Refused(
                "droid: official marketplace name is registered to a different source; extras left pending".into(),
            )),
            Some(Err(reason)) => return Projection::refused(Note::Refused(format!(
                "droid: marketplace listing failed; extras left pending: {reason}"
            ))),
            None => {}
        }
    }
    if h == Harness::Omp && !added.is_empty() {
        match native_marketplace {
            Some(Ok(None)) => {}
            Some(Ok(Some(source))) if source == SOURCE_URL => {}
            Some(Ok(Some(_))) => return Projection::refused(Note::Refused("omp: official marketplace name is registered to a different source; extras left pending".into())),
            Some(Err(reason)) => return Projection::refused(Note::Refused(format!("omp: marketplace listing failed; extras left pending: {reason}"))),
            None => {}
        }
    }
    let should_add = if matches!(h, Harness::Omp | Harness::Droid) && native_marketplace.is_some() {
        native_absent
    } else {
        !ctx.state.owned.extra_plugins.contains_key(h.id()) && !marketplace_visible
    };
    if should_add && !added.is_empty() {
        let at = push_cli(
            &mut p,
            h,
            add_marketplace_args(h, source(h)),
            None,
            OnFailure::Fail,
        );
        p.edits
            .push((at, OwnedEdit::ExtraMarketplaceRegistered { host: h }));
        if h == Harness::Omp && native_absent {
            p.edits
                .push((at, OwnedEdit::OmpOfficialMarketplace { owned: true }));
        }
    }
    let mut owned = have.clone();
    let (absent, dropped): (Vec<_>, Vec<_>) = dropped.into_iter().partition(
        |id| matches!(observation, Some(Observation::Listed(listing)) if !lists_user(h, listing, id)),
    );
    if !absent.is_empty() {
        owned.retain(|id| !absent.contains(&id));
        p.edits.push((
            usize::MAX,
            OwnedEdit::ExtraPlugins {
                host: h,
                plugins: owned.clone(),
            },
        ));
    }
    for id in dropped {
        let at = push_cli(
            &mut p,
            h,
            uninstall_args(h, id, "user"),
            None,
            OnFailure::Fail,
        );
        owned.retain(|entry| entry != id);
        p.edits.push((
            at,
            OwnedEdit::ExtraPlugins {
                host: h,
                plugins: owned.clone(),
            },
        ));
    }
    for id in added {
        let at = push_cli(
            &mut p,
            h,
            install_args(h, id, "user"),
            None,
            OnFailure::Fail,
        );
        if !owned.contains(id) {
            owned.push(id.clone());
            owned.sort();
        }
        p.edits.push((
            at,
            OwnedEdit::ExtraPlugins {
                host: h,
                plugins: owned.clone(),
            },
        ));
    }
    p
}

/// Plans removal of recorded extras. Marketplaces normally stay because they may be shared.
/// OMP removes its official registration only when vibe owns it and no other plugin uses it.
pub fn plan_uninstall(ctx: &Ctx, h: Harness) -> Projection {
    let mut p = Projection::default();
    let plugins = ctx
        .state
        .owned
        .extra_plugins
        .get(h.id())
        .cloned()
        .unwrap_or_default();
    let mut last = None;
    for id in &plugins {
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
    if h == Harness::Omp && ctx.state.owned.omp_official_marketplace {
        match super::omp::official_marketplace_exclusive(ctx, &plugins) {
            Ok(Some(true)) => {
                let at = push_cli(
                    &mut p,
                    h,
                    vec!["marketplace".into(), "remove".into(), MARKETPLACE.into()],
                    None,
                    OnFailure::Fail,
                );
                p.edits
                    .push((at, OwnedEdit::OmpOfficialMarketplace { owned: false }));
            }
            Ok(Some(false)) => p.notes.push(Note::Kept(
                "omp: official marketplace stays because another plugin uses it".into(),
            )),
            Ok(None) => {
                p.notes.push(Note::Info(
                    "omp: original official marketplace registration is absent or replaced".into(),
                ));
                p.edits.push((
                    usize::MAX,
                    OwnedEdit::OmpOfficialMarketplace { owned: false },
                ));
            }
            Err(reason) => p.notes.push(Note::Kept(format!(
                "omp: official marketplace stays: {reason}"
            ))),
        }
    }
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
