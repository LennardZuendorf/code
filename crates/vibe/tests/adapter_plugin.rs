#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The plugin plan for Claude, Codex and Droid: the host CLI calls, the state records and the
//! upgrade path. The calls themselves run in `cmd_install.rs` against fake host CLIs.
mod common;
use common::Home;
use std::path::{Path, PathBuf};
use vibe::adapters::plugin::{PluginTarget, plan_install, plan_uninstall};
use vibe::adapters::{Ctx, Mode};
use vibe::paths::{Harness, Paths, Scope};
use vibe::plan::{CliOp, OwnedEdit, PlanItem, Projection};
use vibe::state::{PluginAction, State};
use vibe::store;
use vibe_core::dirs::Env;

const BIN: &str = "/opt/vibe/bin/vibe";

fn paths(home: &Home) -> Paths {
    let vars = [("HOME".to_string(), home.dir.to_string_lossy().into_owned())];
    Paths::from_env(&Env::new(vars, false)).unwrap()
}

fn target(version: &str, scope: Scope) -> PluginTarget {
    PluginTarget {
        dir: PathBuf::from(format!("/data/vibe/plugins/{version}")),
        version: version.to_string(),
        scope,
    }
}

fn plan(home: &Home, state: &State, h: Harness, t: &PluginTarget) -> Projection {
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
    plan_install(&ctx, h, t)
}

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

fn recorded(h: Harness, version: &str, scope: &str) -> State {
    let dir = format!("/data/vibe/plugins/{version}");
    let marketplace = if h == Harness::Droid { version } else { "vibe" };
    let mut state = State::default();
    state.apply(OwnedEdit::PluginAction {
        key: h.id().to_string(),
        action: Some(PluginAction {
            marketplace_dir: dir,
            marketplace: marketplace.to_string(),
            plugin: format!("vibe@{marketplace}"),
            version: version.to_string(),
            vibe_bin: BIN.to_string(),
            scope: scope.to_string(),
        }),
    });
    state
}

#[test]
fn fresh_install_plans_add_then_install_and_records_it() {
    let home = Home::with_store("plug-fresh");
    let p = plan(
        &home,
        &State::default(),
        Harness::Claude,
        &target("0.4.0", Scope::Global),
    );
    assert_eq!(
        calls(&p),
        [
            "claude marketplace add /data/vibe/plugins/0.4.0 --scope user",
            "claude install vibe@vibe -s user -y",
        ]
    );
    let record = p
        .edits
        .iter()
        .find(|(_, e)| {
            matches!(
                e,
                OwnedEdit::PluginAction {
                    action: Some(_),
                    ..
                }
            )
        })
        .expect("record");
    assert_eq!(record.0, 1, "tied to the install call");
}

#[test]
fn current_record_plans_nothing() {
    let home = Home::with_store("plug-current");
    for h in [Harness::Claude, Harness::Codex, Harness::Droid] {
        let state = recorded(h, "0.4.0", "user");
        let p = plan(&home, &state, h, &target("0.4.0", Scope::Global));
        assert!(calls(&p).is_empty(), "{h:?}: {:?}", calls(&p));
    }
}

#[test]
fn upgrade_removes_old_marketplace_then_adds_new() {
    let home = Home::with_store("plug-upgrade");
    let state = recorded(Harness::Claude, "0.3.0", "user");
    let p = plan(
        &home,
        &state,
        Harness::Claude,
        &target("0.4.0", Scope::Global),
    );
    assert_eq!(
        calls(&p),
        [
            "claude uninstall vibe@vibe -s user",
            "claude marketplace remove vibe",
            "claude marketplace add /data/vibe/plugins/0.4.0 --scope user",
            "claude install vibe@vibe -s user -y",
        ]
    );
    // Removals are best-effort; the add and the install are not.
    let best: Vec<bool> = p
        .items
        .iter()
        .map(|i| match i {
            PlanItem::ClaudeCli {
                op: CliOp::PluginCli { best_effort, .. },
            } => *best_effort,
            _ => false,
        })
        .collect();
    assert_eq!(best, [true, true, false, false]);

    // Droid names the marketplace after the directory, so the old one is another name.
    let state = recorded(Harness::Droid, "0.3.0", "user");
    let p = plan(
        &home,
        &state,
        Harness::Droid,
        &target("0.4.0", Scope::Global),
    );
    assert_eq!(
        calls(&p),
        [
            "droid uninstall vibe@0.3.0 --scope user",
            "droid marketplace remove 0.3.0",
            "droid marketplace add /data/vibe/plugins/0.4.0",
            "droid install vibe@0.4.0 --scope user",
        ]
    );
}

#[test]
fn a_changed_binary_path_is_an_upgrade_too() {
    let home = Home::with_store("plug-binary");
    let mut state = recorded(Harness::Codex, "0.4.0", "user");
    state
        .owned
        .plugin_actions
        .get_mut("codex")
        .unwrap()
        .vibe_bin = "/old/vibe".into();
    let p = plan(
        &home,
        &state,
        Harness::Codex,
        &target("0.4.0", Scope::Global),
    );
    assert_eq!(
        calls(&p),
        [
            "codex remove vibe@vibe",
            "codex marketplace remove vibe",
            "codex marketplace add /data/vibe/plugins/0.4.0",
            "codex add vibe@vibe",
        ]
    );
}

#[test]
fn project_scope_runs_in_the_repository_and_codex_has_no_scope_flag() {
    let home = Home::with_store("plug-project");
    let repo = home.path("repo");
    let t = target("0.4.0", Scope::Local(repo.clone()));
    let p = plan(&home, &State::default(), Harness::Claude, &t);
    assert_eq!(
        calls(&p)[1],
        "claude install vibe@vibe -s project -y".to_string()
    );
    assert!(p.items.iter().all(|i| matches!(
        i,
        PlanItem::ClaudeCli { op: CliOp::PluginCli { cwd: Some(c), .. } } if *c == repo
    )));
    let p = plan(&home, &State::default(), Harness::Codex, &t);
    assert_eq!(
        calls(&p),
        [
            "codex marketplace add /data/vibe/plugins/0.4.0",
            "codex add vibe@vibe"
        ]
    );
    // The project config block comes with it.
    assert!(p.items.iter().any(
        |i| matches!(i, PlanItem::FileWrite { path, .. } if path.ends_with(".codex/config.toml"))
    ));
}

#[test]
fn a_second_scope_shares_the_marketplace_registration() {
    let home = Home::with_store("plug-shared");
    let repo = home.path("repo");
    // The user scope is installed; a project scope adds only its own plugin.
    let state = recorded(Harness::Droid, "0.4.0", "user");
    let t = target("0.4.0", Scope::Local(repo));
    let p = plan(&home, &state, Harness::Droid, &t);
    assert_eq!(calls(&p), ["droid install vibe@0.4.0 --scope project"]);
}

#[test]
fn uninstall_plans_the_recorded_plugin_and_marketplace() {
    let home = Home::with_store("plug-uninstall");
    let paths = paths(&home);
    let store = store::load(&paths).unwrap();
    let state = recorded(Harness::Droid, "0.4.0", "user");
    let ctx = Ctx {
        paths: &paths,
        store: &store,
        state: &state,
        vibe_bin: Path::new(BIN),
        mode: Mode::Sync,
        harnesses: &[Harness::Droid],
    };
    let p = plan_uninstall(&ctx, Harness::Droid);
    assert_eq!(
        calls(&p),
        [
            "droid uninstall vibe@0.4.0 --scope user",
            "droid marketplace remove 0.4.0"
        ]
    );
    assert!(
        p.edits
            .iter()
            .any(|(i, e)| *i == 1 && matches!(e, OwnedEdit::PluginAction { action: None, .. }))
    );
    let none = plan_uninstall(&ctx, Harness::Claude);
    assert!(none.items.is_empty());
}

#[test]
fn plugin_plan_debug_names_the_call() {
    let home = Home::with_store("plug-debug");
    let p = plan(
        &home,
        &State::default(),
        Harness::Claude,
        &target("0.4.0", Scope::Global),
    );
    let text = format!("{p:?}");
    assert!(text.contains("PluginCli"), "{text}");
    assert!(text.contains("marketplace"), "{text}");
}
