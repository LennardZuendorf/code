#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(unix)]
//! Per-user config commands are cwd-independent (#105): `store init`, `sync`, `install`,
//! `doctor` and `uninstall` give byte-identical results from a main checkout and from two
//! linked worktrees of one repo, are idempotent, keep user entries, write nothing under the cwd
//! and leave each worktree's `.vibe/run` alone.
mod cmd_support;
mod common;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::git::{git, init_repo};
use common::ws::{Fx, snapshot, write_cursor};
use common::{Home, Out, fake_all, output};

const USER_HOOK: &str = "/opt/thirdparty/bin/hook stop";
const USER_CODEX_HOOK: &str = "orca-hook session-start";
const USER_RULES: &str = "# My own rules\n\nKeep these.\n";
const ALL: &str = "claude,codex,opencode,droid";

/// A repo with a main checkout and two linked worktrees, all outside any scratch home.
struct Repo {
    cwds: Vec<PathBuf>,
}

fn repo(fx: &Fx) -> Repo {
    let main = fx.base.join("main").join("app");
    init_repo(&main);
    let mut cwds = vec![main.clone()];
    for name in ["wt-a", "wt-b"] {
        let at = fx.base.join(name);
        git(
            &main,
            &["worktree", "add", "-q", "-b", name, at.to_str().unwrap()],
        );
        cwds.push(fs::canonicalize(at).unwrap());
    }
    for cwd in &cwds {
        write_cursor(cwd, "feature", "feature.plan", "demo");
        common::ws::put(&cwd.join(".vibe/run/flow/ledger.jsonl"), "{\"n\":1}\n");
    }
    Repo { cwds }
}

/// A scratch home with a store, user-authored harness config in every harness and a fake `claude`.
/// Every call returns the same path (the previous one is replaced): the store block hashes cover
/// the home path, so runs only compare byte for byte when they share it.
fn user_home(fx: &Fx) -> Home {
    let fresh = Home::with_store("cfg-home");
    let fixed = fx.base.join("home");
    let _ = fs::remove_dir_all(&fixed);
    fs::rename(&fresh.dir, &fixed).unwrap();
    let home = Home::at(fixed);
    for dir in [".claude", ".codex", ".factory", ".config/opencode"] {
        fs::create_dir_all(home.path(dir)).unwrap();
    }
    fake_all(&home);
    home.write_json(
        ".claude/settings.json",
        &format!(
            r#"{{"model":"opus","hooks":{{"Stop":[{{"hooks":[{{"type":"command","command":"{USER_HOOK}"}}]}}]}}}}"#
        ),
    );
    home.write_json(
        ".codex/hooks.json",
        &format!(
            r#"{{"hooks":{{"SessionStart":[{{"matcher":"startup","hooks":[{{"type":"command","command":"{USER_CODEX_HOOK}","timeout":10}}]}}]}}}}"#
        ),
    );
    home.write(".codex/AGENTS.md", USER_RULES);
    home.write(
        ".codex/config.toml",
        "model = \"gpt-5\"\n\n[mcp_servers.github]\ncommand = \"github-mcp\"\n",
    );
    home.write_json(
        ".factory/mcp.json",
        r#"{"mcpServers":{"mesh":{"type":"stdio","command":"mesh-mcp","args":["serve"]}}}"#,
    );
    home
}

/// The `vibe` binary in `cwd` with a scrubbed environment pointing every per-user location
/// into `home`.
fn vibe(home: &Home, cwd: &Path, args: &[&str]) -> Out {
    let path = std::env::join_paths([home.bin_dir(), "/usr/bin".into(), "/bin".into()]).unwrap();
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_vibe"));
    cmd.args(args)
        .current_dir(cwd)
        .env_clear()
        .env("PATH", path)
        .env("HOME", &home.dir)
        .env("VIBE_STORE", home.path(".config/vibe"))
        .env("VIBE_STATE", home.path(".local/state/vibe"))
        .env("LC_ALL", "C")
        .env("TZ", "UTC");
    let o = output(&mut cmd).unwrap();
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: o.stdout,
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
    }
}

/// `snapshot(home)` with the home path replaced by `<home>`, so runs in different homes compare.
/// The fake host CLIs' `<id>-cwd.log` files record the directory each call ran in, which is the
/// variable under test, so they are left out.
fn home_shot(home: &Home) -> BTreeMap<String, String> {
    let from = home.dir.display().to_string();
    snapshot(&home.dir)
        .into_iter()
        .filter(|(k, _)| !k.ends_with("-cwd.log"))
        .map(|(k, v)| {
            let v = if k.ends_with("-argv.log") {
                v.lines()
                    .filter(|line| {
                        *line != "plugin\u{1f}list\u{1f}"
                            && *line != "plugin\u{1f}marketplace\u{1f}list\u{1f}"
                    })
                    .map(|line| format!("{line}\n"))
                    .collect()
            } else {
                v
            };
            (k.replace(&from, "<home>"), v.replace(&from, "<home>"))
        })
        .collect()
}

/// What one step produced: exit code, normalised output and the home after it.
#[derive(Debug, PartialEq, Eq)]
struct Step {
    label: String,
    code: i32,
    stdout: String,
    stderr: String,
    home: BTreeMap<String, String>,
}

/// Runs `args` from `cwd`; asserts exit 0 unless `ok` is false; returns the normalised step.
fn step(home: &Home, cwd: &Path, args: &[&str], ok: bool) -> Step {
    let out = vibe(home, cwd, args);
    if ok {
        assert_eq!(out.code, 0, "{args:?}: {}\n{}", out.text(), out.stderr);
    }
    let from = home.dir.display().to_string();
    Step {
        label: args.join(" "),
        code: out.code,
        stdout: out.text().replace(&from, "<home>"),
        stderr: out.stderr.replace(&from, "<home>"),
        home: home_shot(home),
    }
}

/// What a real `claude` leaves in `~/.claude.json` after the step: the servers vibe owns.
fn mirror_claude(home: &Home, command: &str) {
    if command == "uninstall" {
        home.write(".claude.json", "{\"mcpServers\":{}}\n");
    } else if command == "sync" || command == "install" {
        cmd_support::mirror_claude_json(home);
    }
}

/// The full per-user sequence from one cwd; each mutating command is run twice, and the second
/// run must leave the home exactly as the first did.
fn sequence(home: &Home, cwd: &Path, kit: &str) -> Vec<Step> {
    let mut steps = Vec::new();
    for args in [
        vec!["config", "init"],
        vec!["config", "sync", "--harness", ALL],
        vec!["install", "--toolkit", kit, "--harness", ALL],
        vec!["config", "status"],
        vec!["uninstall"],
    ] {
        let first = step(home, cwd, &args, true);
        let verb = if args[0] == "config" {
            args[1]
        } else {
            args[0]
        };
        mirror_claude(home, verb);
        let settled = home_shot(home);
        let before_calls: Vec<_> = ["claude", "codex", "droid"]
            .iter()
            .map(|h| home.host_calls(h).len())
            .collect();
        let again = step(home, cwd, &args, true);
        for (h, n) in ["claude", "codex", "droid"].iter().zip(before_calls) {
            assert!(
                home.host_calls(h)[n..]
                    .iter()
                    .all(|call| matches!(call.as_slice(), [a, b] if a == "plugin" && b == "list")
                        || matches!(call.as_slice(), [a, b, c] if a == "plugin" && b == "marketplace" && c == "list")),
                "{h}: unexpected repeat host call"
            );
        }
        assert_eq!(
            settled,
            again.home,
            "`{}` is not idempotent from {}",
            first.label,
            cwd.display()
        );
        steps.push(first);
        steps.push(again);
    }
    // `doctor` last, on the uninstalled home; it must not write either.
    let before = home_shot(home);
    let doc = step(home, cwd, &["doctor"], false);
    assert_eq!(before, doc.home, "doctor wrote under the home");
    steps.push(doc);
    steps
}

#[test]
fn store_sync_install_uninstall_doctor_are_cwd_independent() {
    let fx = Fx::new("cfg-matrix");
    let repo = repo(&fx);
    let before: Vec<_> = repo.cwds.iter().map(|c| snapshot(c)).collect();

    let mut runs = Vec::new();
    for cwd in &repo.cwds {
        let home = user_home(&fx);
        let kit = common_kit(&home);
        let steps = sequence(&home, cwd, &kit);
        // User-authored entries survive install and are still there after uninstall.
        let settings = home.read(".claude/settings.json");
        assert!(settings.contains(USER_HOOK), "{settings}");
        assert!(settings.contains("\"model\""), "{settings}");
        assert!(home.read(".codex/hooks.json").contains(USER_CODEX_HOOK));
        assert!(home.read(".codex/AGENTS.md").contains("Keep these."));
        assert!(home.read(".codex/config.toml").contains("github-mcp"));
        assert!(home.read(".factory/mcp.json").contains("mesh-mcp"));
        runs.push(steps);
    }

    // Byte-identical results from every cwd, step for step.
    let (first, rest) = runs.split_first().unwrap();
    for (n, other) in rest.iter().enumerate() {
        assert_eq!(first.len(), other.len());
        for (a, b) in first.iter().zip(other) {
            assert_eq!(
                a,
                b,
                "`{}` differs between cwd 0 and cwd {}",
                a.label,
                n + 1
            );
        }
    }
    // The install step really projected something (the comparison is not vacuous).
    let install = first
        .iter()
        .find(|s| s.label.starts_with("install"))
        .unwrap();
    assert!(
        install.home.contains_key(".codex/hooks.json"),
        "{:?}",
        install.home.keys().collect::<Vec<_>>()
    );
    assert!(
        install
            .home
            .iter()
            .any(|(_, v)| v.contains("plugin\u{1f}install\u{1f}vibe@vibe")),
        "install did not install the plugin into claude"
    );
    // User entries are intact while vibe is installed, not just after uninstall.
    for needle in [
        USER_HOOK,
        USER_CODEX_HOOK,
        "Keep these.",
        "github-mcp",
        "mesh-mcp",
    ] {
        assert!(
            install.home.values().any(|v| v.contains(needle)),
            "install lost the user entry {needle}"
        );
    }
    // Nothing was written under any cwd.
    let after: Vec<_> = repo.cwds.iter().map(|c| snapshot(c)).collect();
    assert_eq!(before, after, "a per-user command wrote under a cwd");
}

#[test]
fn worktree_run_state_untouched() {
    let fx = Fx::new("cfg-run");
    let repo = repo(&fx);
    let runs: Vec<_> = repo
        .cwds
        .iter()
        .map(|c| snapshot(&c.join(".vibe/run")))
        .collect();
    assert!(
        runs.iter()
            .all(|r| r.values().any(|v| v.contains("feature.plan")))
    );
    for cwd in &repo.cwds {
        let home = user_home(&fx);
        let kit = common_kit(&home);
        sequence(&home, cwd, &kit);
    }
    let after: Vec<_> = repo
        .cwds
        .iter()
        .map(|c| snapshot(&c.join(".vibe/run")))
        .collect();
    assert_eq!(
        runs, after,
        "a per-user command touched a worktree's .vibe/run"
    );
}

fn common_kit(home: &Home) -> String {
    for (dir, name) in [
        ("vibe", "flow"),
        ("vibe-root", "vibe"),
        ("spec", "spec"),
        ("review", "review"),
        ("task", "task"),
        ("config", "config"),
    ] {
        home.write(
            &format!("kit/{dir}/SKILL.md"),
            &format!("---\nname: {name}\ndescription: Toolkit {name}.\n---\n"),
        );
    }
    home.path("kit").display().to_string()
}
