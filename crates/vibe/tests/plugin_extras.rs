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

// tooling-skill-reliability/2: an unselected missing plugin is retained without repair.
#[test]
fn filtered_observation_does_not_repair_unselected_plugin() {
    let home = home_with_plugins("extras-filter-live", "{}");
    let paths = paths(&home);
    let store = store::load(&paths).unwrap();
    let state = recorded(Harness::Claude, &["feature-dev", "superpowers"]);
    let ctx = Ctx {
        paths: &paths,
        store: &store,
        state: &state,
        vibe_bin: Path::new(BIN),
        mode: Mode::Sync,
        harnesses: &[Harness::Claude],
    };
    let listing = vibe::adapters::marketplace::Observation::Listed(
        "superpowers@claude-plugins-official\n".into(),
    );
    let choice = SetChoice::Set(vec!["superpowers".into()]);
    let p = marketplace::plan_install_observed(
        &ctx,
        Harness::Claude,
        &target(Scope::Global),
        &choice,
        Some(&["superpowers"]),
        Some(&listing),
        None,
    );
    assert!(calls(&p).is_empty(), "{:?}", calls(&p));
    assert!(p.edits.is_empty(), "{:?}", p.edits);
}

// tooling-skill-reliability/3: a listed unowned plugin proves the marketplace is present.
#[test]
fn droid_unowned_listing_avoids_duplicate_marketplace_add() {
    let home = home_with_plugins("extras-droid-existing", "{}");
    let paths = paths(&home);
    let store = store::load(&paths).unwrap();
    let state = State::default();
    let ctx = Ctx {
        paths: &paths,
        store: &store,
        state: &state,
        vibe_bin: Path::new(BIN),
        mode: Mode::Sync,
        harnesses: &[Harness::Droid],
    };
    let listing =
        vibe::adapters::marketplace::Observation::Listed("other@claude-plugins-official\n".into());
    let p = marketplace::plan_install_observed(
        &ctx,
        Harness::Droid,
        &target(Scope::Global),
        &SetChoice::Default,
        None,
        Some(&listing),
        None,
    );
    assert_eq!(
        calls(&p),
        ["droid install superpowers@claude-plugins-official --scope user"]
    );
}

// tooling-skill-reliability/3: each successful action has its own ownership receipt.
#[test]
fn each_extra_action_records_its_own_success() {
    let home = home_with_plugins("extras-independent-receipts", "{}");
    let p = plan(
        &home,
        &State::default(),
        Harness::Claude,
        &SetChoice::Default,
    );
    let edits: Vec<_> = p
        .edits
        .iter()
        .filter_map(|(i, e)| match e {
            OwnedEdit::ExtraPlugins { plugins, .. } => Some((*i, plugins.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(edits.len(), 2);
    assert_ne!(edits[0].0, edits[1].0);
    assert_eq!(edits[0].1, ["feature-dev@claude-plugins-official"]);
    assert_eq!(
        edits[1].1,
        [
            "feature-dev@claude-plugins-official",
            "superpowers@claude-plugins-official"
        ]
    );
}

// tooling-skill-reliability/3: already-absent owned extras do not block other removals.
#[test]
fn confirmed_absent_owned_extra_is_forgotten_without_a_host_call() {
    let home = home_with_plugins("extras-absent-removal", "{}");
    let paths = paths(&home);
    let store = store::load(&paths).unwrap();
    let state = recorded(Harness::Claude, &["feature-dev", "superpowers"]);
    let ctx = Ctx {
        paths: &paths,
        store: &store,
        state: &state,
        vibe_bin: Path::new(BIN),
        mode: Mode::Sync,
        harnesses: &[Harness::Claude],
    };
    let listing = marketplace::Observation::Listed("superpowers@claude-plugins-official\n".into());
    let p = marketplace::plan_install_observed(
        &ctx,
        Harness::Claude,
        &target(Scope::Global),
        &SetChoice::Set(vec![]),
        None,
        Some(&listing),
        None,
    );
    assert_eq!(
        calls(&p),
        ["claude uninstall superpowers@claude-plugins-official -s user"]
    );
    assert!(p.edits.iter().any(|(i,e)| *i == usize::MAX && matches!(e, OwnedEdit::ExtraPlugins { plugins, .. } if plugins == &["superpowers@claude-plugins-official"])));
}

// tooling-skill-reliability/6: only an OMP marketplace registration proven new is owned.
#[test]
fn omp_marketplace_ownership_requires_native_absence() {
    let home = home_with_plugins("omp-own-market", "{}");
    let paths = paths(&home);
    let store = store::load(&paths).unwrap();
    let state = State::default();
    let ctx = Ctx {
        paths: &paths,
        store: &store,
        state: &state,
        vibe_bin: Path::new(BIN),
        mode: Mode::Sync,
        harnesses: &[Harness::Omp],
    };
    let listing = marketplace::Observation::Listed(String::new());
    for (native, owns) in [
        (Ok(None), true),
        (
            Ok(Some(
                "https://github.com/anthropics/claude-plugins-official.git".into(),
            )),
            false,
        ),
        (Err("unavailable".into()), false),
    ] {
        let p = marketplace::plan_install_observed(
            &ctx,
            Harness::Omp,
            &target(Scope::Global),
            &SetChoice::Default,
            None,
            Some(&listing),
            Some(&native),
        );
        assert_eq!(
            p.edits
                .iter()
                .any(|(_, e)| matches!(e, OwnedEdit::OmpOfficialMarketplace { owned: true })),
            owns
        );
        assert_eq!(
            calls(&p).iter().any(|s| s.contains("marketplace add")),
            owns
        );
    }
}

// tooling-skill-reliability/6: preserve legacy, foreign, shared and uncertain OMP registrations.
#[test]
fn omp_cleanup_requires_owned_exclusive_marketplace() {
    let home = home_with_plugins("omp-clean-market", "{}");
    home.write_json(".omp/marketplaces.json", r#"{"marketplaces":[{"name":"claude-plugins-official","sourceUri":"https://github.com/anthropics/claude-plugins-official.git"}]}"#);
    let mut state = recorded(Harness::Omp, &["superpowers"]);
    let has_remove = |s: &State| {
        calls(&uninstall(&home, s, Harness::Omp))
            .iter()
            .any(|c| c.contains("marketplace remove"))
    };
    assert!(!has_remove(&state));
    state.owned.omp_official_marketplace = true;
    assert!(has_remove(&state));
    home.write_json(".omp/plugins/installed_plugins.json", r#"{"plugins":{"superpowers@claude-plugins-official":[],"other@claude-plugins-official":[]}}"#);
    assert!(!has_remove(&state));
    home.write_json(
        ".omp/plugins/installed_plugins.json",
        r#"{"plugins":{"superpowers@claude-plugins-official":[]}}"#,
    );
    let project = home.dir.join("repo/.omp/plugins/installed_plugins.json");
    home.write_json(
        "repo/.omp/plugins/installed_plugins.json",
        r#"{"plugins":{"other@claude-plugins-official":[]}}"#,
    );
    home.write_json(
        ".omp/plugins/project_registries.json",
        &format!(r#"{{"registries":["{}"]}}"#, project.display()),
    );
    assert!(!has_remove(&state));
    home.write_json(
        "repo/.omp/plugins/installed_plugins.json",
        r#"{"plugins":{}}"#,
    );
    assert!(has_remove(&state));
    home.write("repo/.omp/plugins/installed_plugins.json", "broken");
    assert!(!has_remove(&state));
    home.write_json(".omp/marketplaces.json", r#"{"marketplaces":[{"name":"claude-plugins-official","sourceUri":"https://example.com/foreign.git"}]}"#);
    assert!(!has_remove(&state));
}

// tooling-skill-reliability/3: a matching name alone cannot authorize an unknown source.
#[test]
fn droid_refuses_conflicting_or_unavailable_marketplace() {
    let home = home_with_plugins("extras-droid-conflict", "{}");
    let paths = paths(&home);
    let store = store::load(&paths).unwrap();
    let state = State::default();
    let ctx = Ctx {
        paths: &paths,
        store: &store,
        state: &state,
        vibe_bin: Path::new(BIN),
        mode: Mode::Sync,
        harnesses: &[Harness::Droid],
    };
    let listing = marketplace::Observation::Listed(String::new());
    for native in [
        Ok(Some("github:other/claude-plugins-official".to_string())),
        Err("listing failed".to_string()),
    ] {
        let p = marketplace::plan_install_observed(
            &ctx,
            Harness::Droid,
            &target(Scope::Global),
            &SetChoice::Default,
            None,
            Some(&listing),
            Some(&native),
        );
        assert!(calls(&p).is_empty());
        assert!(p.edits.is_empty());
        assert!(
            p.notes
                .iter()
                .any(|n| matches!(n, vibe::plan::Note::Refused(_)))
        );
    }
}

// tooling-skill-reliability/3: project-only extras cannot satisfy a global install.
#[test]
fn global_extras_repair_project_only_entries_for_fresh_and_owned_hosts() {
    let home = home_with_plugins("extras-project-only", "{}");
    let paths = paths(&home);
    let store = store::load(&paths).unwrap();
    let id = "superpowers@claude-plugins-official";
    for (host, listing) in [
        (
            Harness::Claude,
            format!("Installed plugins:\n\n  ❯ {id}\n    Scope: project\n    Status: enabled\n"),
        ),
        (
            Harness::Droid,
            format!("PLUGIN STATUS SOURCE VERSION\n{id} Enabled project abc\n"),
        ),
        (
            Harness::Droid,
            format!("Installed plugins:\nActive:\n  {id} [project] abc\n"),
        ),
        (
            Harness::Omp,
            format!("Marketplace Plugins:\n  {id} (1.0) (project)\n"),
        ),
    ] {
        for state in [State::default(), recorded(host, &["superpowers"])] {
            let ctx = Ctx {
                paths: &paths,
                store: &store,
                state: &state,
                vibe_bin: Path::new(BIN),
                mode: Mode::Sync,
                harnesses: &[host],
            };
            let observation = marketplace::Observation::Listed(listing.clone());
            let registration = Ok(Some(
                match host {
                    Harness::Droid => "github:anthropics/claude-plugins-official",
                    _ => "https://github.com/anthropics/claude-plugins-official.git",
                }
                .to_string(),
            ));
            let p = marketplace::plan_install_observed(
                &ctx,
                host,
                &target(Scope::Global),
                &SetChoice::Set(vec!["superpowers".into()]),
                None,
                Some(&observation),
                Some(&registration),
            );
            assert!(
                calls(&p)
                    .iter()
                    .any(|call| call.contains(&format!("install {id}"))),
                "{host:?}: {:?}",
                calls(&p)
            );
            assert!(!marketplace::lists_user(host, &listing, id));
            let choice = SetChoice::Set(vec!["superpowers".into()]);
            let mut rows = vibe::tooling::evaluate(
                &state,
                &store,
                &[host],
                Some(""),
                Path::new(BIN),
                Some(&choice),
                &std::collections::BTreeSet::new(),
            );
            let observations = [(host, observation.clone())].into_iter().collect();
            vibe::tooling::observe_marketplace(
                &mut rows,
                &state,
                &store,
                &observations,
                Some(&choice),
            );
            let row = rows.iter().find(|row| row.id == "superpowers").unwrap();
            assert_eq!(
                row.status,
                vibe::tooling::Status::Missing,
                "{host:?}: {}",
                row.detail
            );
        }
        let both = match host {
            Harness::Claude => format!("{listing}\n  ❯ {id}\n    Scope: user\n"),
            Harness::Droid => format!("{listing}{id} Enabled user abc\n"),
            _ => format!("{listing}  {id} (1.0) (user)\n"),
        };
        assert!(marketplace::lists_user(host, &both, id));
    }
}
