#![allow(clippy::unwrap_used, clippy::expect_used)]
//! `vibe config doctor` misrouted-context check (#105): `CLAUDE_PROJECT_DIR` / `VIBE_ROOT` pointing at
//! a different git worktree than the one the command runs in. The base doctor cases live in
//! `cmd_status.rs`.
mod common;
use std::fs;
use std::path::{Path, PathBuf};

use common::git::{git, init_repo};
use common::ws::Fx;
use common::{Out, output};

/// A main checkout `<base>/main/app` and a linked worktree `<base>/wt`.
fn two_worktrees(fx: &Fx) -> (PathBuf, PathBuf) {
    let main = fx.base.join("main").join("app");
    init_repo(&main);
    let linked = fx.base.join("wt");
    git(
        &main,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "other",
            linked.to_str().unwrap(),
        ],
    );
    (main, fs::canonicalize(linked).unwrap())
}

fn doctor(fx: &Fx, cwd: &Path, env: &[(&str, &Path)]) -> Out {
    let mut cmd = fx.command(cwd);
    cmd.args(["config", "doctor"]);
    for (k, v) in env {
        cmd.env(k, v);
    }
    let o = output(&mut cmd).unwrap();
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: o.stdout,
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
    }
}

fn misrouted(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| l.contains("is a different worktree than"))
        .collect()
}

#[test]
fn doctor_flags_claude_project_dir_in_other_worktree() {
    let fx = Fx::new("doctor-cpd");
    let (main, linked) = two_worktrees(&fx);
    let out = doctor(&fx, &main, &[("CLAUDE_PROJECT_DIR", &linked)]);
    assert_eq!(out.code, 1, "{}\n{}", out.text(), out.stderr);
    let want = format!(
        "problem: CLAUDE_PROJECT_DIR={p} is a different worktree than {m} \u{2014} flow state will be read from {p}",
        p = linked.display(),
        m = fs::canonicalize(&main).unwrap().display(),
    );
    assert!(out.text().lines().any(|l| l == want), "{}", out.text());
}

#[test]
fn doctor_flags_vibe_root() {
    let fx = Fx::new("doctor-vroot");
    let (main, linked) = two_worktrees(&fx);
    let out = doctor(&fx, &linked, &[("VIBE_ROOT", &main)]);
    assert_eq!(out.code, 1, "{}\n{}", out.text(), out.stderr);
    let want = format!(
        "problem: VIBE_ROOT={p} is a different worktree than {m} \u{2014} flow state will be read from {p}",
        p = main.display(),
        m = linked.display(),
    );
    assert!(out.text().lines().any(|l| l == want), "{}", out.text());
}

#[test]
fn doctor_silent_when_equal_or_unset() {
    let fx = Fx::new("doctor-quiet");
    let (main, linked) = two_worktrees(&fx);
    let sub = main.join("src");
    fs::create_dir_all(&sub).unwrap();
    let cases: Vec<(&Path, Vec<(&str, &Path)>)> = vec![
        (&main, vec![]),
        (&main, vec![("CLAUDE_PROJECT_DIR", &main)]),
        (&sub, vec![("CLAUDE_PROJECT_DIR", &main)]),
        (&main, vec![("CLAUDE_PROJECT_DIR", &sub)]),
        (&linked, vec![("VIBE_ROOT", &linked)]),
    ];
    for (cwd, env) in cases {
        let out = doctor(&fx, cwd, &env);
        assert_eq!(out.code, 0, "{env:?}\n{}\n{}", out.text(), out.stderr);
        assert!(misrouted(&out.text()).is_empty(), "{}", out.text());
    }
}

#[test]
fn doctor_silent_when_cwd_is_not_in_git_or_target_is_not_a_worktree() {
    let fx = Fx::new("doctor-nogit");
    let (main, linked) = two_worktrees(&fx);
    // cwd outside git: nothing to compare against.
    let out = doctor(&fx, &fx.plain_dir(), &[("CLAUDE_PROJECT_DIR", &linked)]);
    assert_eq!(out.code, 0, "{}\n{}", out.text(), out.stderr);
    assert!(misrouted(&out.text()).is_empty(), "{}", out.text());
    // target outside git (a task-workspace root is such a folder): not a different worktree.
    let out = doctor(&fx, &main, &[("CLAUDE_PROJECT_DIR", &fx.plain_dir())]);
    assert_eq!(out.code, 0, "{}\n{}", out.text(), out.stderr);
    assert!(misrouted(&out.text()).is_empty(), "{}", out.text());
}

fn lock_lines(text: &str) -> Vec<&str> {
    text.lines()
        .filter(|l| l.starts_with("workspace lock "))
        .collect()
}

#[test]
fn doctor_lists_workspace_lock_files_with_their_age() {
    let fx = Fx::new("doctor-ws-locks");
    let store = fx.store();
    fs::create_dir_all(&store).unwrap();
    // A killed `task start` leaves its per-workspace lock; a killed registry writer, the registry's.
    fs::write(store.join("workspace-login-fix.lock"), "4242:1:0").unwrap();
    fs::write(store.join("workspaces.lock"), "4243:1:0").unwrap();
    let old = store.join("workspace-old-one.lock");
    fs::write(&old, "4244:1:0").unwrap();
    let hours_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3 * 3600);
    fs::File::options()
        .write(true)
        .open(&old)
        .unwrap()
        .set_modified(hours_ago)
        .unwrap();
    // Not a workspace lock: left out.
    fs::write(store.join("unrelated.lock"), "1:1:1").unwrap();

    let out = doctor(&fx, &fx.plain_dir(), &[]);
    assert_eq!(
        out.code,
        0,
        "a lock file is a report, not a problem: {}",
        out.text()
    );
    let text = out.text();
    let lines = lock_lines(&text);
    assert_eq!(lines.len(), 3, "{text}");
    let find = |name: &str| {
        lines
            .iter()
            .find(|l| l.contains(&store.join(name).display().to_string()))
            .copied()
            .unwrap_or_else(|| panic!("{name} is named: {text}"))
    };
    let fresh = find("workspace-login-fix.lock");
    assert!(
        fresh.contains("held by 4242") && fresh.contains("age "),
        "{fresh}"
    );
    assert!(find("workspaces.lock").contains("held by 4243"), "{text}");
    let stale = find("workspace-old-one.lock");
    assert!(
        stale.contains("old")
            && stale.contains("age 3h")
            && stale.contains("owner liveness unverified")
            && stale.contains("verify the holder stopped"),
        "{stale}"
    );
    assert!(!text.contains("unrelated.lock"), "{text}");
}

#[test]
fn doctor_prints_no_workspace_lock_line_when_there_are_none() {
    let fx = Fx::new("doctor-ws-no-locks");
    let out = doctor(&fx, &fx.plain_dir(), &[]);
    assert_eq!(out.code, 0, "{}", out.text());
    assert!(lock_lines(&out.text()).is_empty(), "{}", out.text());
}
