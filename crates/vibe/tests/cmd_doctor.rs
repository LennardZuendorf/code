#![allow(clippy::unwrap_used, clippy::expect_used)]
//! `vibe doctor` misrouted-context check (#105): `CLAUDE_PROJECT_DIR` / `VIBE_ROOT` pointing at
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
    cmd.arg("doctor");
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
