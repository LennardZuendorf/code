#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Cursor isolation across task workspaces (#44 acceptance): one workspace's cursor, ledger
//! and run state are never read or written through another workspace's root.
mod common;
use std::fs;
use std::path::Path;

use common::ws::{Fx, files_under, snapshot};
use serde_json::Value;

fn cursor_path(ws: &Path) -> std::path::PathBuf {
    ws.join(".vibe/run/flow/state.json")
}

fn cursor(ws: &Path) -> Value {
    serde_json::from_slice(&fs::read(cursor_path(ws)).unwrap()).unwrap()
}

#[test]
fn two_workspaces_on_one_repo_hold_independent_cursors() {
    let fx = Fx::new("ti-two");
    let main = fx.registered("api", "api", true);
    fx.start("a", &["--repo", "api", "--brief", "A"]);
    fx.start("b", &["--repo", "api", "--brief", "B"]);
    let (a, b) = (fx.ws("a"), fx.ws("b"));

    // Distinct files with distinct content, both seeded at the first spec state.
    assert_ne!(cursor_path(&a), cursor_path(&b));
    let (a0, b0) = (
        fs::read(cursor_path(&a)).unwrap(),
        fs::read(cursor_path(&b)).unwrap(),
    );
    assert_ne!(a0, b0, "each cursor names its own feature");
    assert_eq!(cursor(&a)["feature"], "a");
    assert_eq!(cursor(&b)["feature"], "b");
    for ws in [&a, &b] {
        assert_eq!(cursor(ws)["flow"], "feature");
        assert_eq!(cursor(ws)["phase"], "design");
    }
    assert_eq!(fs::read_to_string(a.join("brief.md")).unwrap().trim(), "A");
    assert_eq!(fs::read_to_string(b.join("brief.md")).unwrap().trim(), "B");

    // The repository worktrees keep their own empty run dirs: no cursor lives there.
    for ws in [&a, &b] {
        assert!(ws.join("api/.vibe/run").is_dir());
        assert!(!cursor_path(&ws.join("api")).exists());
    }
    assert!(!cursor_path(&main).exists(), "nor in the main checkout");

    // Advance `a`; `b` does not move.
    let b_before = snapshot(&b);
    let out = fx.vibe(
        &fx.plain_dir(),
        &[
            "flow",
            "--root",
            a.to_str().unwrap(),
            "state",
            "set",
            "feature.plan",
        ],
    );
    assert_eq!(out.code, 0, "{}{}", out.text(), out.stderr);
    assert_eq!(cursor(&a)["phase"], "plan");
    assert_eq!(cursor(&a)["feature"], "a");
    assert_ne!(fs::read(cursor_path(&a)).unwrap(), a0);
    assert_eq!(
        fs::read(cursor_path(&b)).unwrap(),
        b0,
        "b's cursor is byte-identical"
    );
    assert_eq!(
        snapshot(&b),
        b_before,
        "nothing under b changed, ledger included"
    );
    assert_eq!(files_under(&b.join("api/.vibe/run")), Vec::<String>::new());

    // And the other way round.
    let a_after = snapshot(&a);
    let out = fx.vibe(
        &fx.plain_dir(),
        &[
            "flow",
            "--root",
            b.to_str().unwrap(),
            "state",
            "set",
            "feature.plan",
        ],
    );
    assert_eq!(out.code, 0, "{}{}", out.text(), out.stderr);
    assert_eq!(cursor(&b)["phase"], "plan");
    assert_eq!(snapshot(&a), a_after, "advancing b leaves a alone");
}

#[test]
fn claude_project_dir_scrubbed_in_fixture() {
    let fx = Fx::new("ti-scrub");
    let cmd = fx.command(&fx.plain_dir());
    let keys: Vec<String> = cmd
        .get_envs()
        .map(|(k, _)| k.to_string_lossy().into_owned())
        .collect();
    for banned in ["CLAUDE_PROJECT_DIR", "VIBE_ROOT"] {
        assert!(
            !keys.iter().any(|k| k == banned),
            "the harness env must not carry {banned}: {keys:?}"
        );
    }
    // `env_clear` means nothing outside the listed keys is inherited either.
    assert!(keys.iter().any(|k| k == "VIBE_WORKSPACES"), "{keys:?}");
}
