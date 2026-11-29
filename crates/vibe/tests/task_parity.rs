#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Parity of a task workspace's bootstrap with `install.sh --local` (design §5.4 "Parity").
//!
//! The compared set is exactly two items, built on twin scratch repositories:
//!
//! 1. the flow "write invariants" block body, which both writers render from the same policy
//!    data, and
//! 2. the ignore stanza that keeps the mutable run state out of git.
//!
//! Everything else `install.sh` writes (the legacy `.agents/skills/**` copy, `.claude/`, the
//! install manifest, the instructions block) is excluded on purpose: it is the pre-F23 layout.
//!
//! This test needs `bash`, `node` and `install.sh`. It fails loudly when any is missing; a
//! silent skip would let the two writers drift unnoticed.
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

/// Installs the flow half into `target` with the real `install.sh`, failing loudly on any
/// missing prerequisite.
fn install_legacy(target: &Path, home: &Path) {
    let script = repo_root().join("install.sh");
    assert!(
        script.is_file(),
        "install.sh missing at {}",
        script.display()
    );
    let bash = Command::new("bash").arg("--version").output();
    assert!(
        bash.is_ok_and(|o| o.status.success()),
        "bash is required for the parity test"
    );
    let node = Command::new("node").arg("--version").output();
    assert!(
        node.is_ok_and(|o| o.status.success()),
        "node is required for the parity test: install.sh renders the legacy flow block with it"
    );
    let out = Command::new("bash")
        .arg(&script)
        .arg(target)
        .args(["--local", "--yes", "--platform", "claude"])
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", home)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "install.sh failed: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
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

    // Twin A: the legacy install.
    let legacy = base.join("legacy");
    init_repo(&legacy);
    install_legacy(&legacy, &home);

    // Twin B: a repo carrying the same flow data, bootstrapped as a task workspace.
    let main = base.join("main");
    init_repo(&main);
    let data = main.join(".agents/skills/vibe");
    copy_tree(&legacy.join(".agents/skills/vibe"), &data);
    // The legacy copy carries the seeded runtime cursor; a fresh checkout would not.
    let _ = fs::remove_file(data.join("state.json"));
    commit_all(&main, "add flow data");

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

    // Item 1: the flow block body. The task workspace owns it as `vibe:flow`
    // (`vibe-flow render agents-md`); install.sh still renders the same policy-derived
    // text through the legacy node engine into its `vibe:rules` block.
    let task_body = markers::find(&task_agents, Style::Html, "flow")
        .unwrap()
        .expect("task workspace AGENTS.md has no vibe:flow block")
        .body;
    let legacy_body = normalise_legacy_body(&legacy_rules_body(&legacy_agents));
    // Population: the compared text carries the rendered rules, not just a heading.
    assert!(
        task_body.contains("## Write invariants")
            && task_body.lines().filter(|l| l.starts_with("- `")).count() >= 5,
        "task flow block is not populated:\n{task_body}"
    );
    assert!(
        legacy_body.contains("## Write invariants")
            && legacy_body.lines().filter(|l| l.starts_with("- `")).count() >= 5,
        "legacy rules block is not populated:\n{legacy_body}"
    );
    assert_eq!(
        legacy_body.trim_end(),
        task_body.trim_end(),
        "flow block body diverged between install.sh and the task bootstrap"
    );

    // Item 2: the run-state ignore stanza.
    let legacy_stanza =
        legacy_cursor_stanza(&fs::read_to_string(legacy.join(".gitignore")).unwrap());
    let exclude = git_common_dir(&path).join("info/exclude");
    let task_stanza = fs::read_to_string(&exclude).unwrap();
    let task_stanza = task_stanza
        .lines()
        .filter(|l| !l.trim().is_empty() && !l.starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!legacy_stanza.is_empty(), "legacy ignore stanza is empty");
    assert!(!task_stanza.is_empty(), "task ignore stanza is empty");
    // By design the two differ in location and path only: install.sh still keeps the pre-F23
    // cursor `.agents/skills/vibe/state.json` in the tracked `.gitignore`, while the task
    // bootstrap ignores the run directory `/.vibe/run/` (which holds the cursor) through the
    // worktree's `info/exclude`, so it never edits a tracked file. Normalise that one
    // path; the stanza shape (one anchored ignore line, nothing else) must still match.
    assert_eq!(
        legacy_stanza.replace(".agents/skills/vibe/state.json", "/.vibe/run/"),
        task_stanza,
        "run-state ignore stanza diverged"
    );
    // And each ignores its own cursor for real.
    assert!(ignored(&legacy, ".agents/skills/vibe/state.json"));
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

/// The legacy cursor ignore line: the non-comment line after the cursor comment.
fn legacy_cursor_stanza(gitignore: &str) -> String {
    let mut lines = gitignore.lines();
    while let Some(line) = lines.next() {
        if line.starts_with("# vibe mutable flow cursor") {
            return lines.next().unwrap_or_default().to_string();
        }
    }
    String::new()
}

/// The `## Write invariants` section of the legacy block, with the one intentional wording
/// difference mapped onto the Rust text: the enforcer command name (`detect-context.sh decide`
/// vs `vibe-flow policy decide`). The legacy `vibe:rules` block also carries a "managed by"
/// preamble and other channel sections (delegation, workflows) that `vibe-flow render
/// agents-md` does not own; they sit outside the compared section. The rule list in it is
/// compared byte for byte.
fn normalise_legacy_body(body: &str) -> String {
    let start = body.find("## Write invariants").unwrap_or(body.len());
    let section = &body[start..];
    let end = section[2..].find("\n## ").map_or(section.len(), |i| i + 2);
    section[..end]
        .replace(
            "bash .agents/skills/vibe/scripts/detect-context.sh decide <path>",
            "vibe-flow policy decide <path>",
        )
        .replace("`detect-context.sh decide`", "`vibe-flow policy decide`")
}

fn legacy_rules_body(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for line in text.lines() {
        if line.trim() == "<!-- /vibe:rules -->" {
            inside = false;
        }
        if inside {
            out.push_str(line);
            out.push('\n');
        }
        if line.trim() == "<!-- vibe:rules -->" {
            inside = true;
        }
    }
    out
}
