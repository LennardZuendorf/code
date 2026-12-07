#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Parity of a task workspace's bootstrap with the repo-local install (design §5.4 "Parity").
//!
//! The legacy `install.sh --local` writer is gone (main's `install.sh` only fetches the binary),
//! so the reference is now the repo-local path of the one binary: `vibe install --local` for the
//! ignore stanza and `vibe flow render agents-md --write` for the flow block, both run as real
//! subprocesses on a twin scratch repository.
//!
//! The compared set is exactly two items:
//!
//! 1. the flow "write invariants" block body, which both writers render from the same policy
//!    data, and
//! 2. the ignore line that keeps the mutable run state out of git.
//!
//! Everything else the repo-local install writes (the plugin install calls, the instructions
//! block, the install state) is excluded on purpose.
//!
//! This test needs `git`. It fails loudly when it is missing; a silent skip would let the two
//! writers drift unnoticed.
mod common;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::git::{commit_all, git, init_repo};
use vibe::paths::Paths;
use vibe::workspace::bootstrap;
use vibe::workspace::registry::{Entry, Repo, State};
use vibe_core::dirs::Env;
use vibe_core::markers::{self, Style};
use vibe_core::testscratch::scratch;

fn repo_root() -> PathBuf {
    fs::canonicalize(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap()
}

/// Runs the real `vibe` binary in `dir` with a scrubbed environment; `bin` holds a fake `claude`.
fn run_vibe(dir: &Path, home: &Path, args: &[&str]) {
    let out = Command::new(env!("CARGO_BIN_EXE_vibe"))
        .args(args)
        .current_dir(dir)
        .env_clear()
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", home.join("bin").display()),
        )
        .env("HOME", home)
        .env("LC_ALL", "C")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "vibe {args:?} failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// Installs the repo-local half into `target` with the real binary: `install --local`, then the
/// flow block render over the flow data already in `target`.
fn install_local(target: &Path, home: &Path) {
    let bin = home.join("bin");
    fs::create_dir_all(&bin).unwrap();
    common::write_exec(&bin.join("claude"), "#!/bin/sh\nexit 0\n");
    run_vibe(
        target,
        home,
        &["install", "--local", target.to_str().unwrap(), "--claude"],
    );
    run_vibe(target, home, &["flow", "render", "agents-md", "--write"]);
}

fn copy_tree(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for item in fs::read_dir(src).unwrap() {
        let item = item.unwrap();
        let (from, to) = (item.path(), dst.join(item.file_name()));
        if from.is_dir() {
            copy_tree(&from, &to);
        } else {
            fs::copy(&from, &to).unwrap();
        }
    }
}

#[test]
fn bootstrap_matches_install_sh_on_shared_files() {
    let owner = scratch("vibe", "parity");
    let base = owner.to_path_buf();
    let home = base.join("home");
    fs::create_dir_all(&home).unwrap();

    // Both twins carry this repository's own flow data, without the runtime cursor.
    let flow_src = repo_root().join(".agents/skills/vibe");
    let seed = |repo: &Path| {
        let data = repo.join(".agents/skills/vibe");
        copy_tree(&flow_src, &data);
        let _ = fs::remove_file(data.join("state.json"));
        commit_all(repo, "add flow data");
    };

    // Twin A: the repo-local install.
    let legacy = base.join("legacy");
    init_repo(&legacy);
    seed(&legacy);
    install_local(&legacy, &home);

    // Twin B: a repo carrying the same flow data, bootstrapped as a task workspace.
    let main = base.join("main");
    init_repo(&main);
    seed(&main);

    let ws = base.join("ws/parity");
    fs::create_dir_all(&ws).unwrap();
    let path = ws.join("api");
    git(
        &main,
        &[
            "worktree",
            "add",
            "-b",
            "task/parity",
            path.to_str().unwrap(),
        ],
    );
    let env = Env::new(
        [
            ("HOME".to_string(), home.display().to_string()),
            (
                "VIBE_STORE".to_string(),
                base.join("store").display().to_string(),
            ),
            (
                "VIBE_WORKSPACES".to_string(),
                base.join("ws").display().to_string(),
            ),
        ],
        false,
    );
    let paths = Paths::from_env(&env).unwrap();
    let entry = Entry {
        id: "parity".to_string(),
        root: ws.clone(),
        branch: "task/parity".to_string(),
        created: "2026-11-29T10:00:00Z".to_string(),
        state: State::Creating,
        repos: vec![Repo {
            name: "api".to_string(),
            project: "p-api".to_string(),
            base: "main".to_string(),
            path: path.clone(),
            spec_mode: "repo-first".to_string(),
            main_checkout: main.clone(),
        }],
    };
    bootstrap::run(&env, &paths, &entry, None).unwrap();

    let legacy_agents = fs::read_to_string(legacy.join("AGENTS.md")).unwrap();
    let task_agents = fs::read_to_string(ws.join("AGENTS.md")).unwrap();

    // Item 1: the flow block body, `vibe:flow` in both files. A task workspace is spec-rooted
    // (`.vibe/spec.json` names `spec`), while the repo-local twin has no root, so the
    // repo-state `## Spec mode` preamble may differ; the policy half below it must not.
    let body = |text: &str, who: &str| {
        markers::find(text, Style::Html, "flow")
            .unwrap()
            .unwrap_or_else(|| panic!("{who} AGENTS.md has no vibe:flow block"))
            .body
    };
    let policy = |text: &str| match text.split_once("## Write invariants") {
        Some((_, rest)) => format!("## Write invariants{rest}"),
        None => text.to_string(),
    };
    let task_body = body(&task_agents, "task workspace");
    let legacy_body = body(&legacy_agents, "repo-local install");
    // Population: the compared text carries the rendered rules, not just a heading.
    for (who, text) in [("task", &task_body), ("repo-local", &legacy_body)] {
        assert!(
            text.contains("## Write invariants")
                && text.lines().filter(|l| l.starts_with("- `")).count() >= 5,
            "{who} flow block is not populated:\n{text}"
        );
    }
    assert_eq!(
        policy(&legacy_body).trim_end(),
        policy(&task_body).trim_end(),
        "flow block body diverged between the repo-local install and the task bootstrap"
    );

    // Item 2: the run-state ignore line.
    let gitignore = fs::read_to_string(legacy.join(".gitignore")).unwrap();
    let exclude = git_common_dir(&path).join("info/exclude");
    let task_stanza = fs::read_to_string(&exclude).unwrap();
    let task_stanza = task_stanza
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!task_stanza.is_empty(), "task ignore stanza is empty");
    // By design the two differ in location and width: the repo-local install edits the tracked
    // `.gitignore` and ignores the whole `.vibe/` directory (it holds runtime state only), while
    // the task bootstrap ignores just the run directory through the worktree's `info/exclude`,
    // so it never edits a tracked file. Every path the task excludes must still be covered by
    // the repo-local line, so a runtime file is equally invisible in a task workspace and in the
    // user's clone.
    assert!(
        gitignore.lines().any(|l| l == ".vibe/"),
        "repo-local install does not ignore the .vibe/ directory:\n{gitignore}"
    );
    for line in task_stanza.lines() {
        let probe = format!(
            "{}/probe",
            line.trim_start_matches('/').trim_end_matches('/')
        );
        assert!(
            ignored(&legacy, &probe),
            "repo-local .gitignore does not cover the task exclude {line:?} (probe {probe:?})"
        );
    }
    // And each ignores its own cursor for real.
    assert!(ignored(&legacy, ".vibe/run/flow/state.json"));
    assert!(ignored(&path, ".vibe/run/flow/state.json"));
}

fn git_common_dir(repo: &Path) -> PathBuf {
    let common = git(repo, &["rev-parse", "--git-common-dir"]);
    let common = PathBuf::from(common.trim());
    if common.is_absolute() {
        common
    } else {
        repo.join(common)
    }
}

fn ignored(repo: &Path, rel: &str) -> bool {
    Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["check-ignore", "-q", "--", rel])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .status()
        .unwrap()
        .success()
}
