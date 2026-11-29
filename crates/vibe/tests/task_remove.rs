#![allow(clippy::unwrap_used, clippy::expect_used)]
//! `vibe task remove`, end to end through the real binary: real git worktrees made by
//! `vibe task start`, a scratch store and a scratch workspaces root.
mod common;
use std::fs;
use std::path::Path;

use common::git::git;
use common::ws::{Fx, put, snapshot, uncommitted, worktrees, write_cursor};

const ID: &str = "login-fix";

fn refusal(ws: &Path, phase: &str) -> String {
    format!(
        "vibe: refused: {ID} is mid-flow ({phase}) — finish with compound or run: vibe flow --root {} state set idle\n",
        ws.display()
    )
}

/// An idle workspace `ID` on one repository with flow data; returns (fx, main checkout).
fn idle_workspace(name: &str) -> (Fx, std::path::PathBuf) {
    let fx = Fx::new(name);
    let main = fx.registered("api", "api", true);
    fx.start(ID, &["--repo", "api"]);
    (fx, main)
}

#[test]
fn idle_remove_deletes_worktrees_root_and_registry_entry() {
    let (fx, main) = idle_workspace("tr-idle");
    let ws = fx.ws(ID);
    assert!(ws.join("api").is_dir() && fx.has_entry(ID));
    assert_eq!(worktrees(&main).len(), 2);

    let out = fx.vibe(&fx.plain_dir(), &["task", "remove", ID]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(out.text(), format!("removed {ID}\n"));
    assert_eq!(out.stderr, "", "a clean workspace warns about nothing");

    assert!(!ws.exists(), "the workspace root is gone");
    assert!(!fx.has_entry(ID), "the registry entry is gone");
    assert_eq!(worktrees(&main), vec![main.display().to_string()]);
    assert!(
        main.join(".agents/skills/vibe/state-machine.json")
            .is_file(),
        "the main checkout is untouched"
    );
    assert!(
        git(&main, &["branch", "--list", &format!("task/{ID}")]).contains(&format!("task/{ID}")),
        "remove keeps the branch"
    );
}

#[test]
fn midflow_refused_and_nothing_deleted() {
    let fx = Fx::new("tr-midflow");
    let main = fx.registered("api", "api", true);
    fx.start(ID, &["--repo", "api", "--brief", "fix the login"]);
    let ws = fx.ws(ID);
    let before = snapshot(&ws);
    let registry_before = fs::read(fx.store().join("workspaces.json")).unwrap();

    let out = fx.vibe(&fx.plain_dir(), &["task", "remove", ID]);
    assert_eq!(out.code, 1);
    assert_eq!(out.stderr, refusal(&ws, "feature.design"));
    assert_eq!(out.text(), "");

    // A naive `rm -rf` would fail every one of these.
    assert_eq!(snapshot(&ws), before, "every workspace path is unchanged");
    for path in [
        "api",
        "api/README.md",
        "AGENTS.md",
        "CLAUDE.md",
        ".agents/flow",
        ".vibe/spec.json",
        ".vibe/run/flow/state.json",
        "brief.md",
        "spec/docs/superpowers/specs/.gitkeep",
    ] {
        assert!(
            fs::symlink_metadata(ws.join(path)).is_ok(),
            "{path} still exists"
        );
    }
    assert!(fx.has_entry(ID));
    assert_eq!(
        fs::read(fx.store().join("workspaces.json")).unwrap(),
        registry_before
    );
    assert!(worktrees(&main).contains(&ws.join("api").display().to_string()));
}

#[test]
fn corrupt_cursor_refused() {
    let (fx, main) = idle_workspace("tr-corrupt");
    let ws = fx.ws(ID);
    put(&ws.join(".vibe/run/flow/state.json"), "{ not json");
    let before = snapshot(&ws);

    let out = fx.vibe(&fx.plain_dir(), &["task", "remove", ID]);
    assert_eq!(out.code, 1);
    assert!(
        out.stderr.starts_with("vibe: refused:") && out.stderr.contains("cursor"),
        "{}",
        out.stderr
    );
    assert_eq!(out.stderr.lines().count(), 1, "one line: {}", out.stderr);
    assert_eq!(snapshot(&ws), before);
    assert!(fx.has_entry(ID));
    assert!(worktrees(&main).contains(&ws.join("api").display().to_string()));
}

#[test]
fn repo_worktree_midflow_also_refuses() {
    let (fx, main) = idle_workspace("tr-repo-midflow");
    let ws = fx.ws(ID);
    write_cursor(&ws.join("api"), "feature", "plan", ID);
    let before = snapshot(&ws);

    let out = fx.vibe(&fx.plain_dir(), &["task", "remove", ID]);
    assert_eq!(out.code, 1);
    assert!(
        out.stderr
            .starts_with("vibe: refused: login-fix is mid-flow (feature.plan)"),
        "{}",
        out.stderr
    );
    assert_eq!(out.stderr.lines().count(), 1);
    // The way out names the root that holds the live cursor.
    assert!(
        out.stderr.contains(&format!(
            "vibe flow --root {} state set idle",
            ws.join("api").display()
        )),
        "{}",
        out.stderr
    );
    assert_eq!(snapshot(&ws), before);
    assert!(fx.has_entry(ID));
    assert!(worktrees(&main).contains(&ws.join("api").display().to_string()));
}

#[test]
fn dirty_remove_warns_names_files_and_proceeds() {
    let (fx, main) = idle_workspace("tr-dirty");
    let ws = fx.ws(ID);
    let api = ws.join("api");
    put(&api.join("src/new.rs"), "fn main() {}\n");
    put(
        &api.join("docs/superpowers/specs/2026-11-29-login-fix-design.md"),
        "# design\n",
    );
    fs::write(api.join("README.md"), "# changed\n").unwrap();
    assert_eq!(uncommitted(&api), 3);

    let out = fx.vibe(&fx.plain_dir(), &["task", "remove", ID]);
    assert_eq!(
        out.code, 0,
        "dirty worktrees warn, they do not refuse: {}",
        out.stderr
    );
    assert!(
        out.stderr.contains("warn: api has 3 uncommitted files:"),
        "{}",
        out.stderr
    );
    for path in [
        "src/new.rs",
        "docs/superpowers/specs/2026-11-29-login-fix-design.md",
        "README.md",
    ] {
        assert!(out.stderr.contains(path), "{path} is named: {}", out.stderr);
    }
    // Spec paths and other paths are told apart, and archive is suggested.
    assert!(
        out.stderr
            .contains("spec  docs/superpowers/specs/2026-11-29-login-fix-design.md"),
        "{}",
        out.stderr
    );
    assert!(out.stderr.contains("other src/new.rs"), "{}", out.stderr);
    assert!(
        out.stderr.contains(&format!("vibe task archive {ID}")),
        "{}",
        out.stderr
    );
    assert!(!ws.exists());
    assert!(!fx.has_entry(ID));
    assert_eq!(worktrees(&main), vec![main.display().to_string()]);
}

#[test]
fn dirty_without_spec_paths_does_not_suggest_archive() {
    let (fx, _main) = idle_workspace("tr-dirty-plain");
    put(&fx.ws(ID).join("api/src/new.rs"), "x\n");
    let out = fx.vibe(&fx.plain_dir(), &["task", "remove", ID]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.stderr.contains("warn: api has 1 uncommitted files:"));
    assert!(!out.stderr.contains("vibe task archive"), "{}", out.stderr);
}

#[test]
fn workspace_spec_files_are_named_before_removal() {
    let (fx, _main) = idle_workspace("tr-ws-spec");
    let ws = fx.ws(ID);
    put(
        &ws.join("spec/docs/superpowers/specs/2026-11-29-design.md"),
        "# design\n",
    );
    let out = fx.vibe(&fx.plain_dir(), &["task", "remove", ID]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(
        out.stderr.contains("warn: workspace spec holds 1 files:")
            && out
                .stderr
                .contains("docs/superpowers/specs/2026-11-29-design.md")
            && out.stderr.contains(&format!("vibe task archive {ID}")),
        "{}",
        out.stderr
    );
    assert!(!ws.exists());
}

#[test]
fn unrecognised_leftover_aborts_and_is_kept() {
    let (fx, main) = idle_workspace("tr-leftover");
    let ws = fx.ws(ID);
    put(&ws.join("notes.txt"), "keep me\n");

    let out = fx.vibe(&fx.plain_dir(), &["task", "remove", ID]);
    assert_eq!(out.code, 1);
    assert_eq!(out.stderr.lines().count(), 1, "{}", out.stderr);
    assert!(out.stderr.contains("notes.txt"), "{}", out.stderr);
    assert_eq!(
        fs::read_to_string(ws.join("notes.txt")).unwrap(),
        "keep me\n"
    );
    assert!(fx.has_entry(ID), "the registry entry stays");
    // Nothing else is touched either: the files stay for the retry.
    assert!(ws.join("api/README.md").is_file());
    assert!(ws.join("AGENTS.md").is_file());
    assert!(worktrees(&main).contains(&ws.join("api").display().to_string()));

    // Once the stray file is dealt with, the retry completes.
    fs::remove_file(ws.join("notes.txt")).unwrap();
    let again = fx.vibe(&fx.plain_dir(), &["task", "remove", ID]);
    assert_eq!(again.code, 0, "{}", again.stderr);
    assert!(!ws.exists());
    assert!(!fx.has_entry(ID));
}

#[test]
fn leftover_inside_agents_dir_is_unrecognised() {
    let (fx, _main) = idle_workspace("tr-agents-leftover");
    let ws = fx.ws(ID);
    put(&ws.join(".agents/mine.txt"), "x\n");
    let out = fx.vibe(&fx.plain_dir(), &["task", "remove", ID]);
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains(".agents/mine.txt"), "{}", out.stderr);
    assert!(ws.join(".agents/mine.txt").is_file());
    assert!(fx.has_entry(ID));
}

#[test]
fn remove_unknown_id_exits_1() {
    let fx = Fx::new("tr-unknown");
    let out = fx.vibe(&fx.plain_dir(), &["task", "remove", "nope"]);
    assert_eq!(out.code, 1);
    assert_eq!(out.stderr, "vibe: no workspace \"nope\"\n");
}

#[test]
fn remove_invalid_id_exits_2_before_touching_anything() {
    let fx = Fx::new("tr-invalid");
    let out = fx.vibe(&fx.plain_dir(), &["task", "remove", "../etc"]);
    assert_eq!(out.code, 2);
    assert!(out.stderr.starts_with("vibe: "), "{}", out.stderr);
}

#[test]
fn symlinks_are_removed_not_followed() {
    let (fx, _main) = idle_workspace("tr-symlink");
    let ws = fx.ws(ID);
    let outside = fx.base.join("outside");
    put(&outside.join("precious.txt"), "do not delete\n");
    std::os::unix::fs::symlink(&outside, ws.join("spec/escape")).unwrap();

    let out = fx.vibe(&fx.plain_dir(), &["task", "remove", ID]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(!ws.exists());
    assert_eq!(
        fs::read_to_string(outside.join("precious.txt")).unwrap(),
        "do not delete\n"
    );
}
