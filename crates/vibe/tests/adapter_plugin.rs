#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The plugin plan for Claude, Codex and Droid: the host CLI calls, the state records and the
//! upgrade path. The calls themselves run in `cmd_install.rs` against fake host CLIs.
mod common;
use common::Home;
use std::path::{Path, PathBuf};
use vibe::adapters::plugin::{PluginTarget, plan_install, plan_uninstall};
use vibe::adapters::{Ctx, Mode};
use vibe::paths::{Harness, Paths, Scope};
use vibe::plan::{CliOp, OnFailure, OwnedEdit, PlanItem, Projection};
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

/// What a current vibe records for the marketplace scope: Claude's marketplace is always the
/// user's; the other hosts take no scope on `marketplace add`.
fn user_market(h: Harness) -> Option<String> {
    (h == Harness::Claude).then(|| "user".to_string())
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
            installed: true,
            marketplace_scope: user_market(h),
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
    // A partial record follows the add (marketplace only); the full one follows the install.
    let records: Vec<(usize, bool)> = p
        .edits
        .iter()
        .filter_map(|(i, e)| match e {
            OwnedEdit::PluginAction {
                action: Some(a), ..
            } => Some((*i, a.installed)),
            _ => None,
        })
        .collect();
    assert_eq!(records, [(0, false), (1, true)]);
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
    // An upgrade's removals carry on after a failure; the add and the install do not.
    let how: Vec<OnFailure> = p
        .items
        .iter()
        .map(|i| match i {
            PlanItem::ClaudeCli {
                op: CliOp::PluginCli { on_failure, .. },
            } => *on_failure,
            _ => OnFailure::Fail,
        })
        .collect();
    assert_eq!(
        how,
        [
            OnFailure::Continue,
            OnFailure::Continue,
            OnFailure::Fail,
            OnFailure::Fail
        ]
    );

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

fn two_scopes(h: Harness, version: &str) -> State {
    let mut state = recorded(h, version, "user");
    let dir = format!("/data/vibe/plugins/{version}");
    let marketplace = if h == Harness::Droid { version } else { "vibe" };
    state.apply(OwnedEdit::PluginAction {
        key: format!("{}@/repo", h.id()),
        action: Some(PluginAction {
            marketplace_dir: dir,
            marketplace: marketplace.to_string(),
            plugin: format!("vibe@{marketplace}"),
            version: version.to_string(),
            vibe_bin: BIN.to_string(),
            scope: "project:/repo".to_string(),
            installed: true,
            marketplace_scope: user_market(h),
        }),
    });
    state
}

#[test]
fn two_scope_uninstall_plans_one_marketplace_removal() {
    let home = Home::with_store("plug-two-uninstall");
    let paths = paths(&home);
    let store = store::load(&paths).unwrap();
    for h in [Harness::Claude, Harness::Droid] {
        let state = two_scopes(h, "0.4.0");
        let ctx = Ctx {
            paths: &paths,
            store: &store,
            state: &state,
            vibe_bin: Path::new(BIN),
            mode: Mode::Sync,
            harnesses: &[h],
        };
        let p = plan_uninstall(&ctx, h);
        let c = calls(&p);
        let removes = c
            .iter()
            .filter(|l| l.contains("marketplace remove"))
            .count();
        assert_eq!(removes, 1, "{h:?}: {c:?}");
        assert_eq!(c.len(), 3, "{h:?}: {c:?}");
        // The shared marketplace goes last, after both plugins.
        assert!(c[2].contains("marketplace remove"), "{h:?}: {c:?}");
        // Both records are dropped.
        let dropped = p
            .edits
            .iter()
            .filter(|(_, e)| matches!(e, OwnedEdit::PluginAction { action: None, .. }))
            .count();
        assert_eq!(dropped, 2);
    }
}

#[test]
fn claude_upgrade_with_two_scopes_keeps_the_shared_registration() {
    // Claude repoints a marketplace name added again with another directory (checked against
    // claude 2.1.332), so the upgrade never removes a registration the other scope needs.
    let home = Home::with_store("plug-two-upgrade");
    let state = two_scopes(Harness::Claude, "0.3.0");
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
            "claude marketplace add /data/vibe/plugins/0.4.0 --scope user",
            "claude install vibe@vibe -s user -y",
        ]
    );
}

#[test]
fn codex_local_plan_carries_the_no_project_scope_note() {
    let home = Home::with_store("plug-codex-note");
    let p = plan(
        &home,
        &State::default(),
        Harness::Codex,
        &target("0.4.0", Scope::Local(home.path("repo"))),
    );
    assert!(p.notes.iter().any(|n| matches!(n, vibe::plan::Note::Info(t)
        if t == "codex: no project scope; plugin installed for the user, project config enables it")));
}

#[test]
fn a_missing_cli_mid_chain_is_one_failure_not_one_per_call() {
    let home = Home::with_store("plug-missing-chain");
    let p = plan(
        &home,
        &State::default(),
        Harness::Claude,
        &target("0.4.0", Scope::Global),
    );
    assert_eq!(calls(&p).len(), 2);
    let (out, _) = vibe::exec::apply(
        &paths(&home),
        p,
        State::default(),
        false,
        "/nonexistent/vibe-test/claude",
    );
    assert_eq!(out.failed.len(), 1, "{:?}", out.failed);
    assert!(out.failed[0].contains("claude"), "{:?}", out.failed);
}

#[test]
fn a_partial_record_plans_only_the_install() {
    let home = Home::with_store("plug-partial");
    for h in [Harness::Claude, Harness::Codex, Harness::Droid] {
        let mut state = recorded(h, "0.4.0", "user");
        state
            .owned
            .plugin_actions
            .get_mut(h.id())
            .unwrap()
            .installed = false;
        let p = plan(&home, &state, h, &target("0.4.0", Scope::Global));
        let c = calls(&p);
        assert_eq!(c.len(), 1, "{h:?}: {c:?}");
        assert!(c[0].contains("install") || c[0].contains(" add "), "{c:?}");
        assert!(!c[0].contains("marketplace"), "{c:?}");
    }
}

#[test]
fn uninstalling_a_partial_record_removes_only_the_marketplace() {
    let home = Home::with_store("plug-partial-uninstall");
    let paths = paths(&home);
    let store = store::load(&paths).unwrap();
    let mut state = recorded(Harness::Droid, "0.4.0", "user");
    state
        .owned
        .plugin_actions
        .get_mut("droid")
        .unwrap()
        .installed = false;
    let ctx = Ctx {
        paths: &paths,
        store: &store,
        state: &state,
        vibe_bin: Path::new(BIN),
        mode: Mode::Sync,
        harnesses: &[Harness::Droid],
    };
    assert_eq!(
        calls(&plan_uninstall(&ctx, Harness::Droid)),
        ["droid marketplace remove 0.4.0"]
    );
}

#[test]
fn a_missing_project_directory_is_its_own_failure_not_a_missing_cli() {
    let home = Home::with_store("plug-gone-dir");
    let repo = home.path("gone-repo");
    let p = plan(
        &home,
        &State::default(),
        Harness::Claude,
        &target("0.4.0", Scope::Local(repo.clone())),
    );
    let (out, _) = vibe::exec::apply(
        &paths(&home),
        p,
        State::default(),
        false,
        "/nonexistent/vibe-test/claude",
    );
    assert_eq!(out.failed.len(), 1, "{:?}", out.failed);
    assert!(
        out.failed[0].contains("no longer exists") && !out.failed[0].contains("CLI not found"),
        "{:?}",
        out.failed
    );
}

fn claude_records(home: &Home, projects: &[(&str, bool)]) -> State {
    let mut state = recorded(Harness::Claude, "0.4.0", "user");
    for (name, live) in projects {
        let dir = home.path(name);
        if *live {
            std::fs::create_dir_all(&dir).unwrap();
        }
        state.apply(OwnedEdit::PluginAction {
            key: format!("claude@{}", dir.display()),
            action: Some(PluginAction {
                marketplace_dir: "/data/vibe/plugins/0.4.0".to_string(),
                marketplace: "vibe".to_string(),
                plugin: "vibe@vibe".to_string(),
                version: "0.4.0".to_string(),
                vibe_bin: BIN.to_string(),
                scope: format!("project:{}", dir.display()),
                installed: true,
                marketplace_scope: user_market(Harness::Claude),
            }),
        });
    }
    state
}

/// `(call, cwd)` of every Claude plugin call in the uninstall plan.
fn uninstall_calls(home: &Home, state: &State) -> Vec<(String, Option<PathBuf>)> {
    let paths = paths(home);
    let store = store::load(&paths).unwrap();
    let ctx = Ctx {
        paths: &paths,
        store: &store,
        state,
        vibe_bin: Path::new(BIN),
        mode: Mode::Sync,
        harnesses: &[Harness::Claude],
    };
    plan_uninstall(&ctx, Harness::Claude)
        .items
        .iter()
        .filter_map(|i| match i {
            PlanItem::ClaudeCli {
                op: CliOp::PluginCli {
                    host, args, cwd, ..
                },
            } => Some((format!("{} {}", host.id(), args.join(" ")), cwd.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn claude_marketplace_removal_reaches_every_live_project_declaration() {
    let home = Home::with_store("plug-live-projects");
    let removes = |state: &State| -> Vec<Option<PathBuf>> {
        uninstall_calls(&home, state)
            .into_iter()
            .filter(|(c, _)| c.contains("marketplace remove"))
            .map(|(_, cwd)| cwd)
            .collect()
    };
    // User scope only: one removal, no directory.
    assert_eq!(removes(&claude_records(&home, &[])), [None]);
    // One live project: one removal, run in that repository.
    assert_eq!(
        removes(&claude_records(&home, &[("p1", true)])),
        [Some(home.path("p1"))]
    );
    // Two live projects: one removal per repository (the second finds the registry empty
    // and the host says so, which counts as gone).
    assert_eq!(
        removes(&claude_records(&home, &[("p1", true), ("p2", true)])),
        [Some(home.path("p1")), Some(home.path("p2"))]
    );
    // The first project deleted: the live one carries the removal; a deleted one never does.
    assert_eq!(
        removes(&claude_records(&home, &[("gone1", false), ("p2", true)])),
        [Some(home.path("p2"))]
    );
    // Only deleted projects: a removal without a directory.
    assert_eq!(removes(&claude_records(&home, &[("gone2", false)])), [None]);
}

#[cfg(unix)]
#[test]
fn an_unreadable_project_directory_is_not_reported_as_gone() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::with_store("plug-eacces");
    let outer = home.path("locked");
    let repo = outer.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let p = plan(
        &home,
        &State::default(),
        Harness::Claude,
        &target("0.4.0", Scope::Local(repo)),
    );
    std::fs::set_permissions(&outer, std::fs::Permissions::from_mode(0o000)).unwrap();
    let (out, _) = vibe::exec::apply(
        &paths(&home),
        p,
        State::default(),
        false,
        "/nonexistent/vibe-test/claude",
    );
    std::fs::set_permissions(&outer, std::fs::Permissions::from_mode(0o755)).unwrap();
    assert!(!out.failed.is_empty());
    assert!(
        out.failed.iter().all(|l| !l.contains("no longer exists")),
        "{:?}",
        out.failed
    );
}

// cloud-install/2
#[test]
fn claude_local_plans_user_marketplace_then_project_install() {
    let home = Home::with_store("plug-local-user-market");
    let repo = home.path("repo");
    let p = plan(
        &home,
        &State::default(),
        Harness::Claude,
        &target("0.4.0", Scope::Local(repo.clone())),
    );
    assert_eq!(
        calls(&p),
        [
            "claude marketplace add /data/vibe/plugins/0.4.0 --scope user",
            "claude install vibe@vibe -s project -y",
        ]
    );
    let key = format!("claude@{}", repo.display());
    let recorded: Vec<&PluginAction> = p
        .edits
        .iter()
        .filter_map(|(_, e)| match e {
            OwnedEdit::PluginAction {
                key: k,
                action: Some(a),
            } if *k == key => Some(a),
            _ => None,
        })
        .collect();
    assert_eq!(recorded.len(), 2, "{recorded:?}");
    assert!(
        recorded
            .iter()
            .all(|a| a.marketplace_scope.as_deref() == Some("user")),
        "{recorded:?}"
    );
}

// cloud-install/3
#[test]
fn legacy_record_counts_as_changed() {
    let home = Home::with_store("plug-legacy-scope");
    let repo = home.path("repo");
    let project = format!("project:{}", repo.display());
    let key = format!("claude@{}", repo.display());
    let t = target("0.4.0", Scope::Local(repo.clone()));
    let with_scope = |scope: Option<&str>| {
        let mut state = State::default();
        state.apply(OwnedEdit::PluginAction {
            key: key.clone(),
            action: Some(PluginAction {
                marketplace_dir: "/data/vibe/plugins/0.4.0".to_string(),
                marketplace: "vibe".to_string(),
                plugin: "vibe@vibe".to_string(),
                version: "0.4.0".to_string(),
                vibe_bin: BIN.to_string(),
                scope: project.clone(),
                installed: true,
                marketplace_scope: scope.map(str::to_string),
            }),
        });
        state
    };
    for legacy in [None, Some("project")] {
        let p = plan(&home, &with_scope(legacy), Harness::Claude, &t);
        assert_eq!(
            calls(&p),
            [
                "claude uninstall vibe@vibe -s project",
                "claude marketplace remove vibe",
                "claude marketplace add /data/vibe/plugins/0.4.0 --scope user",
                "claude install vibe@vibe -s project -y",
            ],
            "marketplace_scope {legacy:?}"
        );
        // The removal runs in the repository: only there is the declaration cleared.
        assert!(
            p.items.iter().any(|i| matches!(
                i,
                PlanItem::ClaudeCli { op: CliOp::PluginCli { args, cwd: Some(c), .. } }
                    if args.first().is_some_and(|a| a == "marketplace")
                        && args.get(1).is_some_and(|a| a == "remove")
                        && *c == repo
            )) || !repo.is_dir(),
            "marketplace removal not run in the repo"
        );
    }
    let p = plan(&home, &with_scope(Some("user")), Harness::Claude, &t);
    assert!(calls(&p).is_empty(), "{:?}", calls(&p));
}
