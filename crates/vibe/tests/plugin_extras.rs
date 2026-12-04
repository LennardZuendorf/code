#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The extras plan: `superpowers` for every plugin host, `feature-dev` for Claude,
//! the CLI and store overrides, the skip for hosts that cannot, and the reversal.
mod common;
use common::Home;
use std::path::{Path, PathBuf};
use vibe::adapters::marketplace::{self, MARKETPLACE, SetChoice};
use vibe::adapters::plugin::PluginTarget;
use vibe::adapters::{Ctx, Mode};
use vibe::paths::{Harness, Paths, Scope};
use vibe::plan::{CliOp, Note, OwnedEdit, PlanItem, Projection};
use vibe::state::State;
use vibe::store;
use vibe_core::dirs::Env;

const BIN: &str = "/opt/vibe/bin/vibe";

fn paths(home: &Home) -> Paths {
    let vars = [("HOME".to_string(), home.dir.to_string_lossy().into_owned())];
    Paths::from_env(&Env::new(vars, false)).unwrap()
}

/// A home whose `store.json` carries `plugins` exactly as given.
fn home_with_plugins(name: &str, plugins: &str) -> Home {
    let home = Home::new(name);
    home.write_json(
        ".config/vibe/store.json",
        &format!(r#"{{"v":1,"harnesses":{{}},"plugins":{plugins}}}"#),
    );
    home
}

fn target(scope: Scope) -> PluginTarget {
    PluginTarget {
        dir: PathBuf::from("/data/vibe/plugins/0.4.0"),
        version: "0.4.0".to_string(),
        scope,
    }
}

fn plan(home: &Home, state: &State, h: Harness, choice: &SetChoice) -> Projection {
    let paths = paths(home);
    let store = store::load(&paths).unwrap();
    let ctx = Ctx {
        paths: &paths,
        store: &store,
        state,
        vibe_bin: Path::new(BIN),
        mode: Mode::Sync,
        harnesses: &[h],
    };
    marketplace::plan_install(&ctx, h, &target(Scope::Global), choice)
}

fn uninstall(home: &Home, state: &State, h: Harness) -> Projection {
    let paths = paths(home);
    let store = store::load(&paths).unwrap();
    let ctx = Ctx {
        paths: &paths,
        store: &store,
        state,
        vibe_bin: Path::new(BIN),
        mode: Mode::Sync,
        harnesses: &[h],
    };
    marketplace::plan_uninstall(&ctx, h)
}

/// `<host> <args after plugin>`, the shape `adapter_plugin.rs` asserts.
fn calls(p: &Projection) -> Vec<String> {
    p.items
        .iter()
        .filter_map(|i| match i {
            PlanItem::ClaudeCli {
                op: CliOp::PluginCli { host, args, .. },
            } => Some(format!("{} {}", host.id(), args.join(" "))),
            _ => None,
        })
        .collect()
}

fn recorded(h: Harness, plugins: &[&str]) -> State {
    let mut state = State::default();
    state.apply(OwnedEdit::ExtraPlugins {
        host: h,
        plugins: plugins
            .iter()
            .map(|id| format!("{id}@{MARKETPLACE}"))
            .collect(),
    });
    state
}

#[test]
fn claude_default_plans_feature_dev_and_superpowers() {
    let home = home_with_plugins("extras-claude", "{}");
    let p = plan(
        &home,
        &State::default(),
        Harness::Claude,
        &SetChoice::Default,
    );
    assert_eq!(
        calls(&p),
        [
            "claude marketplace add anthropics/claude-plugins-official --scope user",
            "claude install feature-dev@claude-plugins-official -s user -y",
            "claude install superpowers@claude-plugins-official -s user -y",
        ]
    );
}

#[test]
fn codex_default_plans_superpowers_only() {
    let home = home_with_plugins("extras-codex", "{}");
    let p = plan(
        &home,
        &State::default(),
        Harness::Codex,
        &SetChoice::Default,
    );
    assert_eq!(
        calls(&p),
        [
            "codex marketplace add https://github.com/anthropics/claude-plugins-official.git",
            "codex add superpowers@claude-plugins-official",
        ]
    );
}

#[test]
fn droid_default_plans_superpowers_only() {
    let home = home_with_plugins("extras-droid", "{}");
    let p = plan(
        &home,
        &State::default(),
        Harness::Droid,
        &SetChoice::Default,
    );
    assert_eq!(
        calls(&p),
        [
            "droid marketplace add https://github.com/anthropics/claude-plugins-official.git",
            "droid install superpowers@claude-plugins-official --scope user",
        ]
    );
}

#[test]
fn omp_default_plans_superpowers_only() {
    let home = home_with_plugins("extras-omp", "{}");
    let p = plan(&home, &State::default(), Harness::Omp, &SetChoice::Default);
    assert_eq!(
        calls(&p),
        [
            "omp marketplace add https://github.com/anthropics/claude-plugins-official.git",
            "omp install superpowers@claude-plugins-official --scope user",
        ]
    );
}

#[test]
fn store_set_replaces_the_default() {
    let home = home_with_plugins("extras-store", r#"{"install":["superpowers"]}"#);
    let p = plan(
        &home,
        &State::default(),
        Harness::Claude,
        &SetChoice::Default,
    );
    assert_eq!(
        calls(&p),
        [
            "claude marketplace add anthropics/claude-plugins-official --scope user",
            "claude install superpowers@claude-plugins-official -s user -y",
        ]
    );
}

#[test]
fn empty_store_set_plans_nothing() {
    let home = home_with_plugins("extras-empty", r#"{"install":[]}"#);
    let p = plan(
        &home,
        &State::default(),
        Harness::Claude,
        &SetChoice::Default,
    );
    assert!(calls(&p).is_empty(), "{:?}", calls(&p));
}

#[test]
fn cli_set_beats_the_store() {
    let home = home_with_plugins("extras-cli", r#"{"install":["superpowers"]}"#);
    let choice = SetChoice::Set(vec!["feature-dev".to_string()]);
    let p = plan(&home, &State::default(), Harness::Claude, &choice);
    assert_eq!(
        calls(&p),
        [
            "claude marketplace add anthropics/claude-plugins-official --scope user",
            "claude install feature-dev@claude-plugins-official -s user -y",
        ]
    );
}

#[test]
fn repeat_install_plans_nothing() {
    let home = home_with_plugins("extras-repeat", "{}");
    let state = recorded(Harness::Claude, &["feature-dev", "superpowers"]);
    let p = plan(&home, &state, Harness::Claude, &SetChoice::Default);
    assert!(calls(&p).is_empty(), "{:?}", calls(&p));
    assert!(p.edits.is_empty(), "{:?}", p.edits);
}

#[test]
fn a_narrowed_set_uninstalls_the_dropped_plugin() {
    let home = home_with_plugins("extras-narrow", r#"{"install":["superpowers"]}"#);
    let state = recorded(Harness::Claude, &["feature-dev", "superpowers"]);
    let p = plan(&home, &state, Harness::Claude, &SetChoice::Default);
    assert_eq!(
        calls(&p),
        ["claude uninstall feature-dev@claude-plugins-official -s user"]
    );
}

#[test]
fn uninstall_removes_extras_and_leaves_the_marketplace() {
    let home = home_with_plugins("extras-uninstall", "{}");
    let state = recorded(Harness::Claude, &["feature-dev", "superpowers"]);
    let p = uninstall(&home, &state, Harness::Claude);
    assert_eq!(
        calls(&p),
        [
            "claude uninstall feature-dev@claude-plugins-official -s user",
            "claude uninstall superpowers@claude-plugins-official -s user",
        ]
    );
    assert!(!calls(&p).iter().any(|c| c.contains("marketplace remove")));
    let cleared = p.edits.iter().any(|(_, e)| {
        matches!(e, OwnedEdit::ExtraPlugins { host, plugins }
            if *host == Harness::Claude && plugins.is_empty())
    });
    assert!(cleared, "the extras record must be dropped: {:?}", p.edits);
}

#[test]
fn hosts_without_a_marketplace_cli_get_a_note() {
    let home = home_with_plugins("extras-skip", "{}");
    for h in [Harness::Opencode, Harness::Hermes] {
        let p = plan(&home, &State::default(), h, &SetChoice::Default);
        assert!(calls(&p).is_empty(), "{h:?}: {:?}", calls(&p));
        assert!(
            p.notes
                .iter()
                .any(|n| matches!(n, Note::Skipped(m) if m.contains("superpowers"))),
            "{h:?}: {:?}",
            p.notes
        );
    }
}
