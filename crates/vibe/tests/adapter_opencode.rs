#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The OpenCode adapter: the plugin file, and the node test of the plugin itself.
mod common;
use common::Home;
use std::path::Path;
use std::process::Command;
use vibe::adapters::opencode::{self, LEGACY_MARKER, PLUGIN_MARKER, plugin_bytes};
use vibe::adapters::{Ctx, Mode};
use vibe::exec::apply;
use vibe::paths::{Harness, Paths, Scope};
use vibe::plan::{Note, PlanItem, Projection};
use vibe::state::State;
use vibe::store;
use vibe_core::dirs::Env;

const BIN: &str = "/opt/vibe/bin/vibe";
const REL: &str = ".config/opencode/plugins/vibe.ts";
const LEGACY: &str = ".config/opencode/plugins/vibe-store.js";

fn paths(home: &Home) -> Paths {
    let vars = [("HOME".to_string(), home.dir.to_string_lossy().into_owned())];
    Paths::from_env(&Env::new(vars, false)).unwrap()
}

fn with<T>(home: &Home, state: &State, bin: &str, f: impl FnOnce(&Ctx) -> T) -> T {
    let paths = paths(home);
    let store = store::load(&paths).unwrap();
    let ctx = Ctx {
        paths: &paths,
        store: &store,
        state,
        vibe_bin: Path::new(bin),
        mode: Mode::Hook,
        harnesses: &[Harness::Opencode],
    };
    f(&ctx)
}

fn with_scope(home: &Home, state: &State, bin: &str, scope: &Scope) -> Projection {
    with(home, state, bin, |c| opencode::plan_install(c, scope))
}

/// What `vibe install --opencode` plans in the global scope.
fn install(home: &Home, state: &State) -> Projection {
    with_scope(home, state, BIN, &Scope::Global)
}

/// What the store projection (`vibe sync`, the session hook) plans.
fn project_bin(home: &Home, state: &State, bin: &str) -> Projection {
    with(home, state, bin, |c| {
        opencode::project(c, Harness::Opencode)
    })
}

fn run(home: &Home, p: Projection, state: State) -> State {
    let (out, state) = apply(
        &paths(home),
        p,
        state,
        false,
        "/nonexistent/vibe-test/claude",
    );
    assert!(out.failed.is_empty(), "{:?}", out.failed);
    state
}

fn writes(p: &Projection) -> usize {
    p.items
        .iter()
        .filter(|i| matches!(i, PlanItem::FileWrite { .. }))
        .count()
}

fn removes(p: &Projection) -> usize {
    p.items
        .iter()
        .filter(|i| matches!(i, PlanItem::FileRemove { .. }))
        .count()
}

#[test]
fn opencode_plugin_written_with_marker_and_bin() {
    let home = Home::new("oc-write");
    let state = run(&home, install(&home, &State::default()), State::default());
    let text = home.read(REL);
    assert_eq!(text.lines().next(), Some(PLUGIN_MARKER));
    assert!(text.contains(&format!("const VIBE = \"{BIN}\";")), "{text}");
    assert!(text.contains("const HOST = \"opencode\";"), "{text}");
    assert!(!text.contains("{{"));
    // The V2 plugin definition and its documented hooks are all there.
    for needle in [
        "id: \"vibe\"",
        "ctx.session.hook(\"context\"",
        "ctx.tool.hook(\"execute.before\"",
        "ctx.tool.hook(\"execute.after\"",
    ] {
        assert!(text.contains(needle), "{needle}");
    }
    let path = home.shown(REL);
    assert_eq!(state.owned.plugins.get("opencode"), Some(&path));
    assert!(state.owned.created.contains(&path));
}

#[test]
fn opencode_plugin_bin_is_quoted_safely() {
    let text = plugin_bytes(Path::new("/odd dir/v\u{e9}/vibe")).unwrap();
    assert!(
        text.contains("const VIBE = \"/odd dir/v\u{e9}/vibe\";"),
        "{text}"
    );
    // A path the payload cannot quote safely is refused, not escaped.
    assert!(plugin_bytes(Path::new("/odd \\ dir/v\"x")).is_none());
    assert!(plugin_bytes(Path::new("relative/vibe")).is_none());
}

#[test]
fn opencode_plugin_foreign_file_refused() {
    let home = Home::new("oc-foreign");
    home.write(REL, "// mine\nexport default {};\n");
    let p = install(&home, &State::default());
    assert!(p.items.is_empty() && p.edits.is_empty());
    assert_eq!(
        p.notes,
        vec![Note::Refused(format!(
            "opencode plugin: {} is not vibe-owned (not overwritten); remove or rename it to let vibe install its hooks, or keep it if it already supplies them",
            home.shown(REL)
        ))]
    );
    assert_eq!(home.read(REL), "// mine\nexport default {};\n");
}

#[test]
fn opencode_plugin_rewritten_when_text_differs() {
    let home = Home::new("oc-rewrite");
    home.write(REL, &format!("{PLUGIN_MARKER}\nold body\n"));
    let p = install(&home, &State::default());
    assert_eq!(writes(&p), 1);
    run(&home, p, State::default());
    assert_eq!(home.read(REL), plugin_bytes(Path::new(BIN)).unwrap());
}

#[test]
fn opencode_plugin_idempotent_and_refreshed_when_the_binary_moves() {
    let home = Home::new("oc-idem");
    let state = run(&home, install(&home, &State::default()), State::default());
    for again in [install(&home, &state), project_bin(&home, &state, BIN)] {
        assert!(
            again.items.is_empty() && again.edits.is_empty(),
            "{again:?}"
        );
    }
    // The store projection keeps the installed plugin current...
    let moved = project_bin(&home, &state, "/elsewhere/vibe");
    assert_eq!(writes(&moved), 1);
    // ...and never creates one from scratch.
    let fresh = Home::new("oc-fresh");
    let none = project_bin(&fresh, &State::default(), BIN);
    assert!(none.items.is_empty() && none.edits.is_empty(), "{none:?}");
}

#[cfg(unix)]
#[test]
fn opencode_plugin_symlink_refused() {
    let home = Home::new("oc-link");
    home.write("real.js", "x");
    std::fs::create_dir_all(home.path(".config/opencode/plugins")).unwrap();
    std::os::unix::fs::symlink(home.path("real.js"), home.path(REL)).unwrap();
    let p = install(&home, &State::default());
    assert!(p.items.is_empty());
    assert_eq!(p.notes.len(), 1);
    assert_eq!(home.read("real.js"), "x");
}

#[test]
fn opencode_local_writes_plugins_file() {
    let home = Home::new("oc-local");
    let repo = home.path("proj");
    std::fs::create_dir_all(&repo).unwrap();
    let scope = Scope::Local(repo.clone());
    let state = run(
        &home,
        with_scope(&home, &State::default(), BIN, &scope),
        State::default(),
    );
    let local = home.read("proj/.opencode/plugins/vibe.ts");
    assert_eq!(local.lines().next(), Some(PLUGIN_MARKER));
    assert!(local.contains(&format!("const VIBE = \"{BIN}\";")));
    // Recorded per repository; the user's global plugin directory is not touched.
    let shown = home.shown("proj/.opencode/plugins/vibe.ts");
    assert_eq!(
        state
            .owned
            .plugins
            .get(&format!("opencode@{}", repo.display())),
        Some(&shown)
    );
    assert!(!state.owned.plugins.contains_key("opencode"));
    assert!(!home.path(REL).exists());
    // Idempotent, and uninstall removes it.
    let again = with_scope(&home, &state, BIN, &scope);
    assert!(
        again.items.is_empty() && again.edits.is_empty(),
        "{again:?}"
    );
    let p = with(&home, &state, BIN, |c| {
        opencode::plan_uninstall(c, Harness::Opencode)
    });
    let state = run(&home, p, state);
    assert!(!home.path("proj/.opencode/plugins/vibe.ts").exists());
    assert!(state.owned.plugins.is_empty());
}

#[test]
fn opencode_legacy_plugin_migrated() {
    let home = Home::new("oc-legacy");
    home.write(LEGACY, &format!("{LEGACY_MARKER}\nold store plugin\n"));
    let mut state = State::default();
    state
        .owned
        .plugins
        .insert("opencode".into(), home.shown(LEGACY));
    // The store projection migrates it; `install` leaves that plan to it (one plan, not two).
    let plan = project_bin(&home, &state, BIN);
    assert_eq!((removes(&plan), writes(&plan)), (1, 1), "{plan:?}");
    assert!(install(&home, &state).items.is_empty());
    let migrated = run(&home, plan, state.clone());
    assert!(!home.path(LEGACY).exists());
    assert_eq!(home.read(REL), plugin_bytes(Path::new(BIN)).unwrap());
    assert_eq!(
        migrated.owned.plugins.get("opencode"),
        Some(&home.shown(REL))
    );
    // Unrecorded legacy file (an older state): still vibe's by its marker.
    let home2 = Home::new("oc-legacy2");
    home2.write(LEGACY, &format!("{LEGACY_MARKER}\nold\n"));
    let plan = project_bin(&home2, &State::default(), BIN);
    assert_eq!((removes(&plan), writes(&plan)), (1, 1));
    // A file named like the legacy plugin that is not vibe's stays.
    let home3 = Home::new("oc-legacy3");
    home3.write(LEGACY, "// mine\n");
    let plan = install(&home3, &State::default());
    assert_eq!((removes(&plan), writes(&plan)), (0, 1));
    run(&home3, plan, State::default());
    assert_eq!(home3.read(LEGACY), "// mine\n");
    // Uninstall removes a recorded legacy file too.
    home.write(LEGACY, &format!("{LEGACY_MARKER}\nold store plugin\n"));
    let p = with(&home, &state, BIN, |c| {
        opencode::plan_uninstall(c, Harness::Opencode)
    });
    assert_eq!(removes(&p), 1);
}

#[test]
fn opencode_legacy_stays_when_the_new_plugin_is_refused() {
    let home = Home::new("oc-legacy-keep");
    home.write(LEGACY, &format!("{LEGACY_MARKER}\nold\n"));
    home.write(REL, "// the user's own vibe.ts\n");
    let plan = project_bin(&home, &State::default(), BIN);
    assert_eq!((removes(&plan), writes(&plan)), (0, 0));
    assert!(plan.notes.iter().any(|n| matches!(n, Note::Refused(_))));
}

#[test]
fn opencode_uninstall_removes_own_plugin_only() {
    let home = Home::new("oc-un");
    let state = run(&home, install(&home, &State::default()), State::default());
    let p = with(&home, &state, BIN, |c| {
        opencode::plan_uninstall(c, Harness::Opencode)
    });
    let state = run(&home, p, state.clone());
    assert!(!home.path(REL).exists());
    assert!(state.owned.plugins.is_empty());

    let foreign = Home::new("oc-un2");
    foreign.write(REL, "// mine\n");
    let mut st = State::default();
    st.owned
        .plugins
        .insert("opencode".into(), foreign.path(REL).display().to_string());
    let p = with(&foreign, &st, BIN, |c| {
        opencode::plan_uninstall(c, Harness::Opencode)
    });
    assert!(p.items.is_empty());
    assert_eq!(foreign.read(REL), "// mine\n");
}

/// Runs `node --test` over the shim tests (mocked `vibe` binary, fake host contexts).
#[test]
fn shim_node_tests() {
    if Command::new("node").arg("--version").output().is_err() {
        assert!(
            std::env::var("VIBE_REQUIRE_NODE").as_deref() != Ok("1"),
            "node is required (VIBE_REQUIRE_NODE=1) but not found"
        );
        eprintln!("skipping shim_node_tests: node not found on PATH");
        return;
    }
    let test = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/shim.test.mjs");
    let out = Command::new("node")
        .arg("--test")
        .arg(test)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}
