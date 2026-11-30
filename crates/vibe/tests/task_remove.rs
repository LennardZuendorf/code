#![allow(clippy::unwrap_used, clippy::expect_used)]
//! `vibe task remove`, end to end through the real binary: real git worktrees made by
//! `vibe task start`, a scratch store and a scratch workspaces root.
mod common;
use std::fs;
use std::path::Path;

use common::git::{commit_all, git};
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
    put(&outside.join("deep/er/notes.md"), "keep\n");
    std::os::unix::fs::symlink(&outside, ws.join("spec/escape")).unwrap();
    std::os::unix::fs::symlink(outside.join("precious.txt"), ws.join("spec/file-link")).unwrap();
    std::os::unix::fs::symlink(&outside, ws.join("api/escape-from-worktree")).unwrap();
    let target_before = snapshot(&outside);
    assert_eq!(target_before.len(), 4, "{target_before:?}");

    let out = fx.vibe(&fx.plain_dir(), &["task", "remove", ID]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(!ws.exists(), "the links went with the workspace");
    // The real property: everything the links pointed at is intact, byte for byte.
    assert_eq!(snapshot(&outside), target_before);
    assert_eq!(
        fs::read_to_string(outside.join("precious.txt")).unwrap(),
        "do not delete\n"
    );
    assert_eq!(
        fs::read_to_string(outside.join("deep/er/notes.md")).unwrap(),
        "keep\n"
    );
}

#[test]
fn ignored_files_are_named_before_removal() {
    let (fx, _main) = idle_workspace("tr-ignored");
    let ws = fx.ws(ID);
    let api = ws.join("api");
    put(&api.join(".gitignore"), ".env\nbuild/\n");
    commit_all(&api, "ignore secrets");
    put(&api.join(".env"), "TOKEN=secret\n");
    put(&api.join("build/out.bin"), "bin\n");
    assert_eq!(
        uncommitted(&api),
        0,
        "ignored files are invisible to status"
    );

    let out = fx.vibe(&fx.plain_dir(), &["task", "remove", ID]);
    assert_eq!(
        out.code, 0,
        "ignored files warn, they do not refuse: {}",
        out.stderr
    );
    assert!(
        out.stderr.contains("warn: api has 2 ignored paths:"),
        "{}",
        out.stderr
    );
    for path in [".env", "build/"] {
        assert!(out.stderr.contains(path), "{path} is named: {}", out.stderr);
    }
    assert!(
        !out.stderr.contains(".vibe/run"),
        "the harness's own run dir is not user data: {}",
        out.stderr
    );
    assert!(!ws.exists());
}

#[test]
fn missing_worktree_folder_is_pruned_so_start_works_again() {
    let (fx, main) = idle_workspace("tr-missing-wt");
    let ws = fx.ws(ID);
    fs::remove_dir_all(ws.join("api")).unwrap();

    let out = fx.vibe(&fx.plain_dir(), &["task", "remove", ID]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(!ws.exists() && !fx.has_entry(ID));
    assert_eq!(
        worktrees(&main),
        vec![main.display().to_string()],
        "no stale worktree registration is left"
    );

    let again = fx.vibe(&fx.plain_dir(), &["task", "start", ID, "--repo", "api"]);
    assert_eq!(again.code, 0, "{}", again.stderr);
    assert!(ws.join("api/README.md").is_file());
    assert!(fx.has_entry(ID));
}

#[test]
fn hand_edited_registry_entries_are_refused_by_both_commands() {
    type Edit = Box<dyn Fn(&Fx, &mut serde_json::Value, &Path)>;
    let edits: Vec<(&str, Edit)> = vec![
        (
            "root elsewhere",
            Box::new(|_, e, victim| {
                e["root"] = victim.display().to_string().into();
                e["repos"][0]["path"] = victim.join("api").display().to_string().into();
            }),
        ),
        (
            "root with another name",
            Box::new(|fx, e, _| {
                e["root"] = fx.ws_root().join("other-name").display().to_string().into();
                e["repos"][0]["path"] = fx
                    .ws_root()
                    .join("other-name/api")
                    .display()
                    .to_string()
                    .into();
            }),
        ),
        (
            "root one level too deep",
            Box::new(|fx, e, _| {
                let deep = fx.ws_root().join("sub").join(ID);
                e["root"] = deep.display().to_string().into();
                e["repos"][0]["path"] = deep.join("api").display().to_string().into();
            }),
        ),
        (
            "repo path outside the root",
            Box::new(|_, e, victim| {
                e["repos"][0]["path"] = victim.display().to_string().into();
            }),
        ),
        (
            "repo path is not root/name",
            Box::new(|fx, e, _| {
                e["repos"][0]["path"] = fx.ws(ID).join("spec").display().to_string().into();
            }),
        ),
    ];
    for command in ["remove", "archive"] {
        for (n, (label, edit)) in edits.iter().enumerate() {
            let (fx, _main) = idle_workspace(&format!("tr-edited-{command}-{n}"));
            let victim = fx.base.join("victim");
            put(&victim.join("api/important.txt"), "mine\n");
            put(&victim.join("AGENTS.md"), "mine\n");
            put(&fx.ws_root().join("other-name/AGENTS.md"), "mine\n");
            put(
                &fx.ws_root().join("sub").join(ID).join("AGENTS.md"),
                "mine\n",
            );
            fx.edit_entry(ID, |e| edit(&fx, e, &victim));
            let registry_before = fs::read(fx.store().join("workspaces.json")).unwrap();
            let victim_before = snapshot(&victim);
            let ws_before = snapshot(&fx.ws(ID));
            let ws_root_before = snapshot(&fx.ws_root());

            let out = fx.vibe(&fx.plain_dir(), &["task", command, ID]);
            assert_eq!(out.code, 1, "{command} / {label}: {}", out.stderr);
            assert!(out.stderr.starts_with("vibe: "), "{label}: {}", out.stderr);
            assert_eq!(out.stderr.lines().count(), 1, "{label}: {}", out.stderr);
            assert_eq!(snapshot(&victim), victim_before, "{command} / {label}");
            assert_eq!(snapshot(&fx.ws(ID)), ws_before, "{command} / {label}");
            assert_eq!(
                snapshot(&fx.ws_root()),
                ws_root_before,
                "{command} / {label}"
            );
            assert_eq!(
                fs::read(fx.store().join("workspaces.json")).unwrap(),
                registry_before,
                "{command} / {label}"
            );
        }
    }
}

#[test]
fn symlinked_repo_folder_is_refused_and_nothing_is_deleted() {
    let (fx, _main) = idle_workspace("tr-repo-symlink");
    let ws = fx.ws(ID);
    let elsewhere = fx.base.join("elsewhere");
    put(&elsewhere.join("keep.txt"), "mine\n");
    fs::remove_dir_all(ws.join("api")).unwrap();
    std::os::unix::fs::symlink(&elsewhere, ws.join("api")).unwrap();
    let before = snapshot(&ws);
    let elsewhere_before = snapshot(&elsewhere);

    let out = fx.vibe(&fx.plain_dir(), &["task", "remove", ID]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert_eq!(out.stderr.lines().count(), 1, "{}", out.stderr);
    assert!(out.stderr.contains("symlink"), "{}", out.stderr);
    assert_eq!(snapshot(&ws), before);
    assert_eq!(snapshot(&elsewhere), elsewhere_before);
    assert!(fx.has_entry(ID));
}

#[test]
fn failure_on_the_second_repo_leaves_a_state_a_rerun_completes() {
    let fx = Fx::new("tr-second-repo");
    let api = fx.registered("api", "api", true);
    let web = fx.registered("web", "web", false);
    fx.start(ID, &["--repo", "api", "--repo", "web"]);
    let ws = fx.ws(ID);
    // A locked worktree makes `git worktree remove --force` refuse: the second repo fails.
    git(
        &web,
        &[
            "worktree",
            "lock",
            "--reason",
            "test",
            ws.join("web").to_str().unwrap(),
        ],
    );

    let out = fx.vibe(&fx.plain_dir(), &["task", "remove", ID]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert!(out.stderr.contains("web"), "{}", out.stderr);
    assert!(fx.has_entry(ID), "the entry stays for the retry");
    assert!(
        ws.join("web/README.md").is_file(),
        "the failing repo is intact"
    );
    assert!(!ws.join("api").exists(), "the first repo is already gone");
    assert!(
        ws.join("AGENTS.md").is_file(),
        "workspace files wait for the retry"
    );

    git(
        &web,
        &["worktree", "unlock", ws.join("web").to_str().unwrap()],
    );
    let again = fx.vibe(&fx.plain_dir(), &["task", "remove", ID]);
    assert_eq!(again.code, 0, "{}", again.stderr);
    assert!(!ws.exists() && !fx.has_entry(ID));
    assert_eq!(worktrees(&api), vec![api.display().to_string()]);
    assert_eq!(worktrees(&web), vec![web.display().to_string()]);
}

#[test]
fn a_changed_workspaces_root_is_named_as_the_env_mismatch() {
    let (fx, _main) = idle_workspace("tr-env-mismatch");
    let other = fx.base.join("other-ws");
    fs::create_dir_all(&other).unwrap();
    let ws_before = snapshot(&fx.ws(ID));
    let registry_before = fs::read(fx.store().join("workspaces.json")).unwrap();

    let mut cmd = fx.command(&fx.plain_dir());
    cmd.args(["task", "remove", ID])
        .env("VIBE_WORKSPACES", &other);
    let o = common::output(&mut cmd).unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();

    assert_eq!(o.status.code(), Some(1), "{stderr}");
    assert!(stderr.starts_with("vibe: "), "{stderr}");
    assert_eq!(stderr.lines().count(), 1, "{stderr}");
    assert!(
        stderr.contains("VIBE_WORKSPACES") && stderr.contains("HOME"),
        "the message names the env that moved the workspaces root: {stderr}"
    );
    assert!(
        stderr.contains(&fx.ws_root().display().to_string())
            && stderr.contains(&other.display().to_string()),
        "the stored root and the current workspaces root are both shown: {stderr}"
    );
    assert!(
        !stderr.contains("registry entry was edited"),
        "an env change is not an edit: {stderr}"
    );
    assert_eq!(snapshot(&fx.ws(ID)), ws_before, "nothing was deleted");
    assert_eq!(
        fs::read(fx.store().join("workspaces.json")).unwrap(),
        registry_before
    );
}

#[test]
fn ignored_build_folders_are_one_line_each_but_spec_files_stay_per_file() {
    let (fx, _main) = idle_workspace("tr-ignored-big");
    let ws = fx.ws(ID);
    let api = ws.join("api");
    put(
        &api.join(".gitignore"),
        ".env\nbuild/\nnode_modules/\ndocs/spec/features/login-fix/\n",
    );
    commit_all(&api, "ignore build output and local spec");
    put(&api.join(".env"), "TOKEN=secret\n");
    for n in 0..300 {
        put(&api.join(format!("build/deep/f{n}.bin")), "x\n");
        put(&api.join(format!("node_modules/pkg/f{n}.js")), "x\n");
    }
    put(
        &api.join("docs/spec/features/login-fix/spec.md"),
        "# local\n",
    );

    let out = fx.vibe(&fx.plain_dir(), &["task", "remove", ID]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(
        out.stderr.lines().count() < 20,
        "one line per ignored folder, not one per file ({} lines): {}",
        out.stderr.lines().count(),
        out.stderr.lines().take(12).collect::<Vec<_>>().join("\n")
    );
    assert!(
        out.stderr.contains("warn: api has 4 ignored paths"),
        "{}",
        out.stderr
    );
    for named in ["other build/\n", "other node_modules/\n", "other .env\n"] {
        assert!(out.stderr.contains(named), "{named:?}: {}", out.stderr);
    }
    assert!(
        !out.stderr.contains("f0.bin") && !out.stderr.contains("f0.js"),
        "{}",
        out.stderr
    );
    // Spec residue is decided per file, so a wholly ignored spec folder is still named per file.
    assert!(
        out.stderr
            .contains("spec  docs/spec/features/login-fix/spec.md"),
        "{}",
        out.stderr
    );
    assert!(
        out.stderr.contains(&format!("vibe task archive {ID}")),
        "{}",
        out.stderr
    );
    assert!(!ws.exists());
}
