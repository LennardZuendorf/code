#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(unix)]
//! `vibe uninstall` end to end.
mod cmd_support;
mod common;
use std::fs;

use cmd_support::*;
use common::{Home, Out};

fn assert_ok(out: &Out) {
    assert_eq!(out.code, 0, "{}\n{}", out.text(), out.stderr);
}

/// A store home with the official marketplace's plugins switched off: these fixtures pin the
/// reversal of vibe's own plugin. `uninstall_removes_the_marketplace_plugins` covers the rest.
fn store_home(name: &str) -> Home {
    let home = Home::with_store(name);
    home.write_json(
        ".config/vibe/store.json",
        r#"{"v":1,"harnesses":{"codex":{"enabled":true}},"skills":{"sources":[]},"plugins":{"install":[]}}"#,
    );
    home
}

fn is_link(home: &Home, rel: &str) -> bool {
    fs::symlink_metadata(home.path(rel)).is_ok_and(|m| m.file_type().is_symlink())
}

#[test]
fn uninstall_restores_pre_install_bytes() {
    let home = Home::real_shaped("uninstall-restore");
    common::fake_claude(&home);
    let kit = toolkit(&home);
    let before = snapshot(&home);
    assert_ok(&install(&home, &kit, &[]));
    let out = home.vibe(&["uninstall"], &[]);
    assert_ok(&out);
    let after = snapshot(&home);
    for (rel, entry) in &before {
        match (entry, after.get(rel)) {
            (Entry::File(a, _), Some(Entry::File(b, _))) => {
                assert_eq!(a, b, "{rel} differs: {}", String::from_utf8_lossy(b));
            }
            (a, Some(b)) => assert_eq!(a, b, "{rel}"),
            (_, None) => panic!("{rel} is gone"),
        }
    }
    for rel in after.keys() {
        if before.contains_key(rel) || rel.starts_with(".config/vibe") || rel.starts_with(".local")
        {
            continue;
        }
        panic!("{rel} was created and not removed");
    }
    assert!(home.path(".config/vibe/store.json").is_file());
    assert!(home.path(".config/vibe/AGENTS.md").is_file());
    assert!(!state_path(&home).exists());
}

#[test]
fn uninstall_removes_created_directories_and_links() {
    let home = store_home("uninstall-fresh");
    common::fake_claude(&home);
    let kit = toolkit(&home);
    let before = snapshot(&home);
    assert_ok(&install(&home, &kit, &[]));
    mirror_claude_json(&home);
    let out = home.vibe(&["uninstall"], &[]);
    assert_ok(&out);
    let text = out.text();
    assert!(text.lines().any(|l| l.starts_with("unlinked ")), "{text}");
    assert!(text.contains("claude mcp remove local"), "{text}");
    for rel in [
        ".claude",
        ".codex",
        ".factory",
        ".agents",
        ".config/opencode",
    ] {
        assert!(!home.path(rel).exists(), "{rel} left behind");
    }
    let after = snapshot(&home);
    for rel in after.keys() {
        assert!(
            before.contains_key(rel) || rel.starts_with(".local") || rel == ".claude.json",
            "{rel} was created and not removed"
        );
    }
    let calls = home.claude_calls();
    assert!(calls.iter().any(|c| c[1] == "remove"), "{calls:?}");
}

#[test]
fn uninstall_keeps_edited_claude_mcp() {
    let home = store_home("uninstall-edited");
    common::fake_claude(&home);
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &[]));
    mirror_claude_json(&home);
    replace_in(&home, ".claude.json", "some-server", "hand-edited");
    clear_claude_log(&home);
    let out = home.vibe(&["uninstall"], &[]);
    assert_ok(&out);
    let text = out.text();
    assert!(
        text.lines()
            .any(|l| l == "kept claude: local edited outside vibe \u{2014} kept"),
        "{text}"
    );
    assert!(text.contains("claude mcp remove remote"), "{text}");
    let calls = home.claude_calls();
    assert_eq!(calls.len(), 3, "{calls:?}");
    assert_eq!(
        calls[0][..5],
        ["mcp", "remove", "--scope", "user", "remote"]
    );
    // The plugin goes through the host's own CLI, then its marketplace.
    assert_eq!(calls[1], ["plugin", "uninstall", "vibe@vibe", "-s", "user"]);
    assert_eq!(calls[2], ["plugin", "marketplace", "remove", "vibe"]);
}

#[test]
fn uninstall_keeps_replaced_links() {
    let home = store_home("uninstall-links");
    common::fake_claude(&home);
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &[]));
    mirror_claude_json(&home);
    fs::remove_file(home.path(".claude/skills/spec")).unwrap();
    fs::create_dir_all(home.path(".claude/skills/spec")).unwrap();
    home.write(".claude/skills/spec/SKILL.md", "mine\n");
    let out = home.vibe(&["uninstall"], &[]);
    assert_ok(&out);
    let text = out.text();
    let dir = home.path(".claude/skills/spec");
    assert!(
        text.lines()
            .any(|l| l.starts_with("kept ") && l.contains(&dir.display().to_string())),
        "{text}"
    );
    assert_eq!(home.read(".claude/skills/spec/SKILL.md"), "mine\n");
    assert!(!is_link(&home, ".claude/skills/vibe"));
    assert!(!is_link(&home, ".agents/skills/spec"));
}

#[test]
fn uninstall_without_state_is_noop() {
    let home = store_home("uninstall-nostate");
    common::fake_claude(&home);
    let before = snapshot(&home);
    let out = home.vibe(&["uninstall"], &[]);
    assert_ok(&out);
    assert_eq!(out.text(), "note nothing installed\n");
    assert_eq!(snapshot(&home), before);
}

#[test]
fn uninstall_dry_run_changes_nothing() {
    let home = store_home("uninstall-dry");
    common::fake_claude(&home);
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &[]));
    mirror_claude_json(&home);
    clear_claude_log(&home);
    let before = snapshot(&home);
    let out = home.vibe(&["uninstall", "--dry-run"], &[]);
    assert_ok(&out);
    let text = out.text();
    assert!(text.lines().any(|l| l.starts_with("would ")), "{text}");
    assert!(
        text.lines()
            .all(|l| l.starts_with("would ") || l.starts_with("note ")),
        "{text}"
    );
    assert_eq!(snapshot(&home), before);
    assert!(home.claude_calls().is_empty());
}

#[test]
fn uninstall_refused_target_keeps_state_and_rerun_finishes() {
    let home = store_home("uninstall-refused");
    common::fake_all(&home);
    let kit = toolkit(&home);
    assert_ok(&install(
        &home,
        &kit,
        &["--harness", "claude,codex,opencode,droid"],
    ));
    mirror_claude_json(&home);
    let good = home.read(".factory/mcp.json");
    home.write(".factory/mcp.json", "{ nope");
    let out = home.vibe(&["uninstall"], &[]);
    assert_eq!(out.code, 1, "{}\n{}", out.text(), out.stderr);
    assert!(
        out.text()
            .lines()
            .any(|l| l.starts_with("refused ") && l.contains("mcp.json")),
        "{}",
        out.text()
    );
    assert!(state_path(&home).exists());
    assert!(home.path(".factory").is_dir());

    home.write(".factory/mcp.json", &good);
    let out = home.vibe(&["uninstall"], &[]);
    assert_ok(&out);
    assert!(!state_path(&home).exists());
    assert!(!home.path(".factory").exists());
    assert!(!home.path(".claude").exists());
}

#[test]
fn uninstall_keeps_preexisting_empty_config_dir() {
    let home = store_home("uninstall-empty-dir");
    common::fake_claude(&home);
    fs::create_dir_all(home.path(".factory")).unwrap();
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &[]));
    mirror_claude_json(&home);
    assert_ok(&home.vibe(&["uninstall"], &[]));
    assert!(home.path(".factory").is_dir());
    assert_eq!(fs::read_dir(home.path(".factory")).unwrap().count(), 0);
    assert!(!home.path(".codex").exists());
}

// global-store Task 9: recorded ownership does not authorize an escaped physical path.
#[test]
fn uninstall_refuses_plugin_parent_escape() {
    use std::os::unix::fs::symlink;
    let home = store_home("uninstall-plugin-escape");
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &["--harness", "opencode"]));
    fs::rename(home.path(".config/opencode/plugins"), home.path("outside")).unwrap();
    symlink(home.path("outside"), home.path(".config/opencode/plugins")).unwrap();
    let before = home.read("outside/vibe.ts");
    let out = home.vibe(&["uninstall"], &[]);
    assert_eq!(out.code, 1, "{} {}", out.text(), out.stderr);
    assert_eq!(home.read("outside/vibe.ts"), before);
    assert!(state_path(&home).exists());
}

#[test]
fn uninstall_removes_recorded_plugins_through_the_host_clis() {
    let home = store_home("uninstall-plugins");
    common::fake_all(&home);
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &["--codex", "--droid"]));
    let _ = fs::remove_file(home.path("codex-argv.log"));
    let _ = fs::remove_file(home.path("droid-argv.log"));
    assert_ok(&home.vibe(&["uninstall"], &[]));
    let verbs =
        |id: &str| -> Vec<String> { home.host_calls(id).iter().map(|c| c.join(" ")).collect() };
    assert_eq!(
        verbs("codex"),
        ["plugin remove vibe@vibe", "plugin marketplace remove vibe"]
    );
    let droid = format!(
        "plugin uninstall vibe@{} --scope user",
        env!("CARGO_PKG_VERSION")
    );
    assert_eq!(verbs("droid")[0], droid);
    assert!(!state_path(&home).exists());
}

fn repo(home: &Home) -> std::path::PathBuf {
    let dir = home.path("repo");
    fs::create_dir_all(dir.join(".git")).unwrap();
    dir
}

#[test]
fn uninstall_drops_the_record_and_says_so_when_a_plugin_cli_is_missing() {
    let home = store_home("uninstall-plugin-nocli");
    common::fake_all(&home);
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &["--codex"]));
    fs::remove_file(home.path("bin/codex")).unwrap();
    let out = home.vibe(&["uninstall"], &[]);
    assert_ok(&out);
    let note = "note codex: CLI not found: plugin record dropped, remove manually if still present";
    assert_eq!(
        out.text().lines().filter(|l| *l == note).count(),
        1,
        "one note, not one per call: {}",
        out.text()
    );
    assert!(!state_path(&home).exists());
}

#[test]
fn two_scope_uninstall_removes_the_marketplace_once() {
    for host in ["claude", "droid"] {
        let home = store_home(&format!("uninstall-two-scope-{host}"));
        common::fake_host(&home, host);
        let kit = toolkit(&home);
        let repo = repo(&home);
        let flag = format!("--{host}");
        assert_ok(&install(&home, &kit, &[&flag]));
        assert_ok(&install(
            &home,
            &kit,
            &[&flag, "--local", repo.to_str().unwrap()],
        ));
        let st = state(&home);
        assert_eq!(
            st.path(&["owned", "plugin_actions"])
                .unwrap()
                .as_object()
                .unwrap()
                .iter()
                .count(),
            2
        );
        let log = home.path(&format!("{host}-argv.log"));
        let _ = fs::remove_file(&log);
        assert_ok(&home.vibe(&["uninstall"], &[]));
        let calls: Vec<String> = if host == "claude" {
            home.claude_calls()
        } else {
            home.host_calls(host)
        }
        .iter()
        .map(|c| c.join(" "))
        .collect();
        let removes = calls
            .iter()
            .filter(|c| c.starts_with("plugin marketplace remove"))
            .count();
        let uninstalls = calls
            .iter()
            .filter(|c| c.starts_with("plugin uninstall"))
            .count();
        assert_eq!((uninstalls, removes), (2, 1), "{host}: {calls:?}");
        assert!(!state_path(&home).exists(), "{host}");
    }
}

#[test]
fn a_real_plugin_uninstall_failure_keeps_the_record_and_exits_1() {
    let home = store_home("uninstall-plugin-fails");
    common::fake_host(&home, "claude");
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &["--claude"]));
    let out = home.vibe(&["uninstall"], &[("FAKE_FAIL_MATCH", "uninstall")]);
    assert_eq!(out.code, 1, "{}\n{}", out.text(), out.stderr);
    assert!(
        out.stderr.contains("claude plugin uninstall vibe@vibe"),
        "{}",
        out.stderr
    );
    assert!(state_path(&home).exists());
    assert!(
        state(&home)
            .path(&["owned", "plugin_actions", "claude"])
            .is_some()
    );
    // The host's own "not found" answer means it is already gone: the record goes.
    let out = home.vibe(
        &["uninstall"],
        &[
            ("FAKE_FAIL_MATCH", "uninstall"),
            (
                "FAKE_FAIL_TEXT",
                "Plugin \"vibe@vibe\" not found in installed plugins",
            ),
        ],
    );
    assert_ok(&out);
    assert!(!state_path(&home).exists());
}

#[test]
fn a_deleted_project_repository_is_dropped_alone() {
    let home = store_home("uninstall-deleted-project");
    common::fake_host(&home, "claude");
    let kit = toolkit(&home);
    let a = home.path("repo-a");
    let b = home.path("repo-b");
    for d in [&a, &b] {
        fs::create_dir_all(d.join(".git")).unwrap();
    }
    assert_ok(&install(&home, &kit, &["--claude"]));
    for d in [&a, &b] {
        assert_ok(&install(
            &home,
            &kit,
            &["--claude", "--local", d.to_str().unwrap()],
        ));
    }
    fs::remove_dir_all(&a).unwrap();
    let _ = fs::remove_file(home.path("claude-argv.log"));
    let out = home.vibe(&["uninstall"], &[]);
    assert_ok(&out);
    let calls: Vec<String> = home.claude_calls().iter().map(|c| c.join(" ")).collect();
    // The other records still go, and the shared marketplace is removed once.
    assert_eq!(
        calls,
        [
            "plugin uninstall vibe@vibe -s user",
            "plugin uninstall vibe@vibe -s project",
            "plugin marketplace remove vibe"
        ],
        "{}",
        out.text()
    );
    let note = format!(
        "note claude: project {} no longer exists; project-scope plugin record dropped",
        a.display()
    );
    assert!(out.text().lines().any(|l| l == note), "{}", out.text());
    assert!(!out.text().contains("CLI not found"), "{}", out.text());
    assert!(!state_path(&home).exists());
}

#[test]
fn text_that_is_not_about_the_plugin_does_not_drop_a_record() {
    for text in ["node: command not found", "settings file not found", "boom"] {
        let home = store_home("uninstall-generic-text");
        common::fake_host(&home, "claude");
        let kit = toolkit(&home);
        assert_ok(&install(&home, &kit, &["--claude"]));
        let out = home.vibe(
            &["uninstall"],
            &[("FAKE_FAIL_MATCH", "uninstall"), ("FAKE_FAIL_TEXT", text)],
        );
        assert_eq!(out.code, 1, "{text}: {}\n{}", out.text(), out.stderr);
        assert!(
            state(&home)
                .path(&["owned", "plugin_actions", "claude"])
                .is_some(),
            "{text}"
        );
    }
}

#[test]
fn a_project_only_claude_uninstall_removes_the_marketplace_from_the_repository() {
    let home = store_home("uninstall-project-only");
    common::fake_host(&home, "claude");
    let kit = toolkit(&home);
    let repo = repo(&home);
    assert_ok(&install(
        &home,
        &kit,
        &["--claude", "--local", repo.to_str().unwrap()],
    ));
    let _ = fs::remove_file(home.path("claude-argv.log"));
    let _ = fs::remove_file(home.path("claude-cwd.log"));
    assert_ok(&home.vibe(&["uninstall"], &[]));
    let calls: Vec<String> = home.claude_calls().iter().map(|c| c.join(" ")).collect();
    assert_eq!(
        calls,
        [
            "plugin uninstall vibe@vibe -s project",
            "plugin marketplace remove vibe"
        ]
    );
    // Both ran in the repository: that is where its declaration lives.
    assert_eq!(home.host_cwds("claude"), [repo.clone(), repo]);
}

// --- Task 10: host-aware uninstall --------------------------------------------------------

const HOSTS: [&str; 6] = ["claude", "codex", "droid", "opencode", "hermes", "omp"];

/// A home shaped like the owner's machine, with every fake host CLI and a toolkit.
fn host_home(name: &str) -> (Home, std::path::PathBuf) {
    let home = Home::real_shaped(name);
    common::fake_all(&home);
    let kit = toolkit(&home);
    (home, kit)
}

/// Everything in `before` is as it was; what is new is only the store, the state directory
/// (it keeps its lock file) and nothing else. In particular `<data>` is gone.
fn assert_restored(home: &Home, before: &std::collections::BTreeMap<String, Entry>, what: &str) {
    let after = snapshot(home);
    for (rel, entry) in before {
        match (entry, after.get(rel)) {
            (Entry::File(a, _), Some(Entry::File(b, _))) => {
                assert_eq!(
                    a,
                    b,
                    "{what}: {rel} differs: {}",
                    String::from_utf8_lossy(b)
                );
            }
            (a, Some(b)) => assert_eq!(a, b, "{what}: {rel}"),
            (_, None) => panic!("{what}: {rel} is gone"),
        }
    }
    for rel in after.keys() {
        let allowed = before.contains_key(rel)
            || rel.starts_with(".config/vibe")
            || matches!(
                rel.as_str(),
                ".local" | ".local/state" | ".local/state/vibe" | ".local/state/vibe/lock"
            );
        assert!(allowed, "{what}: {rel} was created and not removed");
    }
}

#[test]
fn uninstall_restores_pre_install_bytes_per_host() {
    for host in HOSTS {
        let (home, kit) = host_home(&format!("uninstall-per-host-{host}"));
        let before = snapshot(&home);
        let flag = format!("--{host}");
        assert_ok(&install(&home, &kit, &[&flag]));
        assert!(state_path(&home).exists(), "{host}: no state after install");
        let out = home.vibe(&["uninstall", &flag], &[]);
        assert_ok(&out);
        assert!(
            !state_path(&home).exists(),
            "{host}: state kept\n{}",
            out.text()
        );
        assert!(
            !home.path(".local/share/vibe/plugins").exists(),
            "{host}: the materialized marketplace is still there"
        );
        assert_restored(&home, &before, host);
    }
}

#[test]
fn uninstall_with_empty_records_fails_loudly() {
    let home = store_home("uninstall-empty-records");
    common::fake_all(&home);
    let empty = "{\"v\":1,\"store_hash\":\"\",\"mcp_hash\":\"\",\"targets\":{},\"owned\":{}}";
    home.write(".local/state/vibe/state.json", empty);
    for args in [&["uninstall"][..], &["uninstall", "--codex"][..]] {
        let out = home.vibe(args, &[]);
        assert_eq!(out.code, 1, "{args:?}: {}\n{}", out.text(), out.stderr);
        let said = format!("{}{}", out.text(), out.stderr);
        assert!(said.contains("no records"), "{args:?}: {said}");
        assert!(said.contains("state.json"), "{args:?}: {said}");
    }
    assert_eq!(home.read(".local/state/vibe/state.json"), empty);
    // No state file at all is a plain "nothing installed".
    fs::remove_file(home.path(".local/state/vibe/state.json")).unwrap();
    let out = home.vibe(&["uninstall"], &[]);
    assert_ok(&out);
    assert_eq!(out.text(), "note nothing installed\n");
}

#[test]
fn uninstall_after_reinstall_under_other_selection_strands_nothing() {
    // Install A, install B, then one plain uninstall.
    let (home, kit) = host_home("uninstall-strands-plain");
    let before = snapshot(&home);
    assert_ok(&install(&home, &kit, &["--claude"]));
    assert_ok(&install(&home, &kit, &["--codex", "--hermes"]));
    assert_ok(&install(&home, &kit, &["--claude"]));
    assert_ok(&home.vibe(&["uninstall"], &[]));
    assert_restored(&home, &before, "plain uninstall");

    // Install A and B, then uninstall A, then B: the second run finishes the job.
    let (home, kit) = host_home("uninstall-strands-split");
    let before = snapshot(&home);
    assert_ok(&install(&home, &kit, &["--claude"]));
    assert_ok(&install(&home, &kit, &["--codex", "--opencode"]));
    let out = home.vibe(&["uninstall", "--claude"], &[]);
    assert_ok(&out);
    // Codex and OpenCode are untouched: their records, their files, the shared skills hub
    // and the marketplace they still point at.
    assert!(state_path(&home).exists(), "{}", out.text());
    let st = state(&home);
    assert!(st.path(&["owned", "plugin_actions", "codex"]).is_some());
    assert!(st.path(&["owned", "plugin_actions", "claude"]).is_none());
    assert!(home.read(".codex/AGENTS.md").contains("vibe:"));
    assert!(is_link(&home, ".agents/skills/spec"));
    assert!(!is_link(&home, ".claude/skills/spec"));
    assert!(home.path(".config/opencode/plugins/vibe.ts").is_file());
    assert!(
        home.path(&format!(
            ".local/share/vibe/plugins/{}/.claude-plugin/marketplace.json",
            env!("CARGO_PKG_VERSION")
        ))
        .is_file(),
        "the marketplace codex uses was removed"
    );
    let out = home.vibe(&["uninstall", "--codex"], &[]);
    assert_ok(&out);
    // OpenCode alone is left: the shared hub stays with it.
    assert!(state_path(&home).exists());
    assert!(is_link(&home, ".agents/skills/spec"));
    assert_ok(&home.vibe(&["uninstall", "--opencode"], &[]));
    assert!(!state_path(&home).exists());
    assert_restored(&home, &before, "split uninstall");
}

#[test]
fn a_named_host_without_records_is_a_note_and_changes_nothing() {
    let (home, kit) = host_home("uninstall-unrecorded-host");
    assert_ok(&install(&home, &kit, &["--claude"]));
    let before = snapshot(&home);
    let out = home.vibe(&["uninstall", "--omp"], &[]);
    assert_ok(&out);
    assert!(
        out.text().contains("nothing installed for omp"),
        "{}",
        out.text()
    );
    assert_eq!(snapshot(&home), before);
    assert!(state_path(&home).exists());
}

#[test]
fn uninstall_removes_stale_marketplace_versions_and_says_so_on_a_dry_run() {
    let (home, kit) = host_home("uninstall-plugin-dirs");
    assert_ok(&install(&home, &kit, &["--codex"]));
    // An upgrade leaves the old version's directory behind.
    let old = ".local/share/vibe/plugins/0.0.1";
    home.write(&format!("{old}/.claude-plugin/marketplace.json"), "{}\n");
    let now = format!(".local/share/vibe/plugins/{}", env!("CARGO_PKG_VERSION"));
    let before = snapshot(&home);
    let out = home.vibe(&["uninstall", "--dry-run"], &[]);
    assert_ok(&out);
    for dir in [&old.to_string(), &now] {
        let line = format!("would remove {}", home.shown(dir));
        assert!(
            out.text().lines().any(|l| l == line),
            "{line}\n{}",
            out.text()
        );
    }
    assert_eq!(snapshot(&home), before, "a dry run changed something");
    assert_ok(&home.vibe(&["uninstall"], &[]));
    assert!(!home.path(".local/share").exists());
}

#[test]
fn a_failed_marketplace_add_leaves_nothing_behind_after_uninstall() {
    let (home, kit) = host_home("uninstall-failed-add");
    let before = snapshot(&home);
    let out = home.vibe(
        &["install", "--toolkit", kit.to_str().unwrap(), "--codex"],
        &[("FAKE_FAIL_HOSTS", "codex")],
    );
    assert_eq!(out.code, 1, "{}\n{}", out.text(), out.stderr);
    assert!(home.path(".local/share/vibe/plugins").is_dir());
    assert_ok(&home.vibe(&["uninstall"], &[]));
    assert_restored(&home, &before, "failed add");
}

#[test]
fn local_uninstall_reverses_only_the_named_hosts() {
    let (home, kit) = host_home("uninstall-local-hosts");
    let repo = repo(&home);
    let r = repo.to_str().unwrap();
    assert_ok(&install(
        &home,
        &kit,
        &["--claude", "--opencode", "--local", r],
    ));
    assert!(repo.join(".opencode/plugins/vibe.ts").is_file());
    let out = home.vibe(&["uninstall", "--opencode", "--local", r], &[]);
    assert_ok(&out);
    assert!(!repo.join(".opencode/plugins/vibe.ts").exists());
    // Claude's pointer and the repository's own init stay until the last host goes.
    let recs = fs::read_to_string(repo.join(".vibe/run/install-state.json")).unwrap();
    assert!(recs.contains("\"claude\""), "{recs}");
    assert!(!recs.contains("\"opencode\""), "{recs}");
    assert!(repo.join("AGENTS.md").is_file());
    let out = home.vibe(&["uninstall", "--claude", "--local", r], &[]);
    assert_ok(&out);
    assert!(!repo.join(".vibe/run/install-state.json").exists());
    assert!(!repo.join("AGENTS.md").exists());
    // A host with no pointer here is a note, not a failure.
    let out = home.vibe(&["uninstall", "--omp", "--local", r], &[]);
    assert_ok(&out);
}

#[test]
fn uninstall_removes_the_marketplace_plugins() {
    let home = Home::with_store("uninstall-extras");
    common::fake_all(&home);
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &["--claude"]));
    let _ = fs::remove_file(home.path("claude-argv.log"));
    assert_ok(&home.vibe(&["uninstall", "--claude"], &[]));
    let calls: Vec<String> = home.claude_calls().iter().map(|c| c.join(" ")).collect();
    assert!(
        calls.contains(&"plugin uninstall feature-dev@claude-plugins-official -s user".to_string()),
        "{calls:?}"
    );
    assert!(
        calls.contains(&"plugin uninstall superpowers@claude-plugins-official -s user".to_string()),
        "{calls:?}"
    );
    // The official marketplace is Anthropic's; vibe never removes it.
    assert!(
        !calls
            .iter()
            .any(|c| c.contains("marketplace remove claude-plugins-official")),
        "{calls:?}"
    );
}

// cloud-install/15: `vibe uninstall --claude` reverses a cloud install.
const SETTINGS: &str = ".claude/settings.json";

fn cloud_home(name: &str) -> (Home, std::path::PathBuf, std::path::PathBuf) {
    let home = Home::with_store(name);
    common::fake_claude_with_stdin(&home);
    let kit = toolkit(&home);
    let work = home.path("work");
    fs::create_dir_all(&work).unwrap();
    let out = home.vibe_in(
        &work,
        &[
            "install",
            "--toolkit",
            kit.to_str().unwrap(),
            "--claude-cloud",
        ],
        &[],
    );
    assert_ok(&out);
    (home, kit, work)
}

/// What the real `claude plugin configure` leaves behind, beside a key of the user's own.
fn user_settings(home: &Home, value: &str) {
    home.write_json(
        SETTINGS,
        &format!(
            r#"{{"theme":"dark","pluginConfigs":{{"cc-plugin-agents-md@builtin":{{"options":{{"instructionFiles":"{value}"}}}}}}}}"#
        ),
    );
}

fn calls(home: &Home) -> Vec<String> {
    home.claude_calls().iter().map(|c| c.join(" ")).collect()
}

#[test]
fn uninstall_claude_reverses_a_cloud_install_in_order() {
    let (home, _kit, _work) = cloud_home("uninstall-cloud-order");
    user_settings(&home, "claude-md-and-agents-md");
    clear_claude_log(&home);
    let out = home.vibe(&["uninstall", "--claude"], &[]);
    assert_ok(&out);
    assert_eq!(
        calls(&home),
        [
            // The plugins vibe installed are removed too, in reverse order of install; the
            // official marketplace itself is Anthropic's and is never removed.
            "plugin uninstall vibe@vibe -s user",
            "plugin marketplace remove vibe",
            "plugin uninstall feature-dev@claude-plugins-official -s user",
            "plugin uninstall superpowers@claude-plugins-official -s user"
        ]
    );
    let doc = vibe_core::json::parse(&home.read(SETTINGS)).unwrap();
    assert!(doc.path(&["pluginConfigs"]).is_none(), "{doc:?}");
    assert_eq!(
        doc.path(&["theme"])
            .and_then(vibe_core::json::Value::as_str),
        Some("dark")
    );
    let claude_md = home.path(".claude/CLAUDE.md");
    assert!(
        !claude_md.exists() || !home.read(".claude/CLAUDE.md").contains("vibe:store"),
        "store block must go"
    );
    assert!(home.path(".config/vibe/store.json").is_file());
    assert!(!state_path(&home).exists());
}

#[test]
fn uninstall_claude_keeps_an_edited_cloud_setting() {
    let (home, _kit, _work) = cloud_home("uninstall-cloud-edited");
    user_settings(&home, "claude-md");
    let out = home.vibe(&["uninstall", "--claude"], &[]);
    assert_ok(&out);
    assert!(out.text().contains("instructionFiles"), "{}", out.text());
    assert!(out.text().contains("kept"), "{}", out.text());
    assert!(home.read(SETTINGS).contains("\"claude-md\""));
    assert!(!state_path(&home).exists());
}

#[test]
fn uninstall_claude_fails_on_a_symlinked_settings_file() {
    let (home, _kit, _work) = cloud_home("uninstall-cloud-symlink");
    user_settings(&home, "claude-md-and-agents-md");
    fs::rename(home.path(SETTINGS), home.path("dotfiles-settings.json")).unwrap();
    std::os::unix::fs::symlink(home.path("dotfiles-settings.json"), home.path(SETTINGS)).unwrap();
    let before = home.read("dotfiles-settings.json");
    clear_claude_log(&home);
    let out = home.vibe(&["uninstall", "--claude"], &[]);
    assert_eq!(out.code, 1, "{}\n{}", out.text(), out.stderr);
    assert_eq!(calls(&home), Vec::<String>::new(), "no plugin CLI call");
    assert!(out.text().contains("settings.json"), "{}", out.text());
    assert_eq!(home.read("dotfiles-settings.json"), before);
    assert!(state_path(&home).exists(), "the record stays for a re-run");
}

#[test]
fn uninstall_keeps_the_marketplace_while_a_global_record_uses_it() {
    let (home, kit, _work) = cloud_home("uninstall-cloud-shared");
    let repo = repo(&home);
    let r = repo.to_str().unwrap();
    assert_ok(&install(&home, &kit, &["--claude", "--local", r]));
    clear_claude_log(&home);
    let out = home.vibe(&["uninstall", "--claude", "--local", r], &[]);
    assert_ok(&out);
    assert_eq!(calls(&home), ["plugin uninstall vibe@vibe -s project"]);
    assert!(
        state(&home)
            .path(&["owned", "plugin_actions", "claude"])
            .is_some()
    );
    clear_claude_log(&home);
    assert_ok(&home.vibe(&["uninstall", "--claude"], &[]));
    assert_eq!(
        calls(&home),
        [
            // The plugins vibe installed are removed too, in reverse order of install; the
            // official marketplace itself is Anthropic's and is never removed.
            "plugin uninstall vibe@vibe -s user",
            "plugin marketplace remove vibe",
            "plugin uninstall feature-dev@claude-plugins-official -s user",
            "plugin uninstall superpowers@claude-plugins-official -s user"
        ]
    );
}

// cloud-install/7: `vibe uninstall --local` reverses the repo-scope `instructionFiles` key.
fn local_setting_repo(name: &str) -> (Home, std::path::PathBuf) {
    let home = Home::with_store(name);
    common::fake_claude(&home);
    let kit = toolkit(&home);
    let r = repo(&home);
    fs::write(r.join("CLAUDE.md"), "# mine\n").unwrap();
    assert_ok(&install(
        &home,
        &kit,
        &["--claude", "--local", r.to_str().unwrap()],
    ));
    assert!(
        fs::read_to_string(r.join(SETTINGS))
            .unwrap()
            .contains("claude-md-and-agents-md")
    );
    (home, r)
}

#[test]
fn setting_reversal_fails_on_symlink_unreadable_or_invalid_json() {
    use std::os::unix::fs::PermissionsExt;
    for case in ["symlink", "invalid", "unreadable"] {
        let (home, r) = local_setting_repo(&format!("local-setting-fail-{case}"));
        let file = r.join(SETTINGS);
        let other = home.path("elsewhere.json");
        match case {
            "symlink" => {
                fs::rename(&file, &other).unwrap();
                std::os::unix::fs::symlink(&other, &file).unwrap();
            }
            "invalid" => fs::write(&file, "{not json").unwrap(),
            _ => fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap(),
        }
        if case == "unreadable" && fs::read_to_string(&file).is_ok() {
            eprintln!(
                "SKIPPED unreadable case of setting_reversal_fails_on_symlink_unreadable_or_invalid_json: running as root, mode 000 does not stop the read (NOT a pass)"
            );
            continue;
        }
        let out = home.vibe(&["uninstall", "--local", r.to_str().unwrap()], &[]);
        assert_eq!(out.code, 1, "{case}: {}\n{}", out.text(), out.stderr);
        assert!(
            out.text().contains("settings.json"),
            "{case}: {}",
            out.text()
        );
        assert!(
            r.join(".vibe/run/install-state.json").exists(),
            "{case}: the records stay for a re-run"
        );
        if case == "symlink" {
            assert!(
                fs::read_to_string(&other)
                    .unwrap()
                    .contains("claude-md-and")
            );
        }
    }
}

#[test]
fn local_setting_uninstall_keeps_a_user_owned_settings_file() {
    let home = Home::with_store("local-setting-user-owned");
    common::fake_claude(&home);
    let kit = toolkit(&home);
    let r = repo(&home);
    fs::write(r.join("CLAUDE.md"), "# mine\n").unwrap();
    fs::create_dir_all(r.join(".claude")).unwrap();
    fs::write(
        r.join(SETTINGS),
        "{\"theme\":\"dark\",\"pluginConfigs\":{\"other@x\":{\"options\":{\"a\":1}}}}\n",
    )
    .unwrap();
    assert_ok(&install(
        &home,
        &kit,
        &["--claude", "--local", r.to_str().unwrap()],
    ));
    assert_ok(&home.vibe(&["uninstall", "--local", r.to_str().unwrap()], &[]));
    let text = fs::read_to_string(r.join(SETTINGS)).unwrap();
    assert!(text.contains("\"theme\""), "{text}");
    assert!(text.contains("other@x"), "{text}");
    assert!(!text.contains("instructionFiles"), "{text}");
    assert!(!text.contains("cc-plugin-agents-md"), "{text}");
}

// cloud-install/7 review I2: a refused setting reversal stops the run before any host call.
#[test]
fn a_refused_local_setting_reversal_changes_nothing_and_a_rerun_finishes() {
    let (home, r) = local_setting_repo("local-setting-refused-stops");
    let rs = r.to_str().unwrap();
    let file = r.join(SETTINGS);
    let other = home.path("elsewhere.json");
    fs::rename(&file, &other).unwrap();
    std::os::unix::fs::symlink(&other, &file).unwrap();
    let snap = |p: &str| fs::read(r.join(p)).ok();
    let (agents, ignore, records) = (
        snap("AGENTS.md"),
        snap(".gitignore"),
        snap(".vibe/run/install-state.json"),
    );
    let global = fs::read(state_path(&home)).unwrap();
    clear_claude_log(&home);
    let out = home.vibe(&["uninstall", "--local", rs], &[]);
    assert_eq!(out.code, 1, "{}\n{}", out.text(), out.stderr);
    assert_eq!(calls(&home), Vec::<String>::new(), "no plugin CLI call");
    assert_eq!(snap("AGENTS.md"), agents);
    assert_eq!(snap(".gitignore"), ignore);
    assert_eq!(snap(".vibe/run/install-state.json"), records);
    assert_eq!(fs::read(state_path(&home)).unwrap(), global);
    fs::remove_file(&file).unwrap();
    fs::rename(&other, &file).unwrap();
    let out = home.vibe(&["uninstall", "--local", rs], &[]);
    assert_eq!(out.code, 0, "{}\n{}", out.text(), out.stderr);
    assert!(!r.join(".vibe/run/install-state.json").exists());
}

// cloud-install/15 review nit: a reversal keeps the trailing newline an install writes.
#[test]
fn a_setting_reversal_ends_the_file_with_a_newline() {
    let (home, _kit, _work) = cloud_home("uninstall-cloud-newline");
    user_settings(&home, "claude-md-and-agents-md");
    assert_ok(&home.vibe(&["uninstall", "--claude"], &[]));
    assert!(
        home.read(SETTINGS).ends_with("}\n"),
        "{:?}",
        home.read(SETTINGS)
    );

    let (home, r) = local_setting_repo("local-setting-newline");
    fs::write(
        r.join(SETTINGS),
        "{\"theme\":\"dark\",\"pluginConfigs\":{\"cc-plugin-agents-md@builtin\":{\"options\":{\"instructionFiles\":\"claude-md-and-agents-md\"}}}}\n",
    )
    .unwrap();
    assert_ok(&home.vibe(&["uninstall", "--local", r.to_str().unwrap()], &[]));
    let text = fs::read_to_string(r.join(SETTINGS)).unwrap();
    assert!(text.contains("theme") && text.ends_with("}\n"), "{text:?}");
}

// cloud-install/20: `vibe uninstall --claude` removes the recorded checkout-parent block.
const VIBE_AGENTS: &str =
    "# repo\n<!-- vibe:instructions:start -->\nx\n<!-- vibe:instructions:end -->\n";

fn multi_cloud_home(name: &str, claude_md: Option<&str>) -> (Home, std::path::PathBuf) {
    let home = Home::with_store(name);
    common::fake_claude_with_stdin(&home);
    let kit = toolkit(&home);
    let work = home.path("work");
    for n in ["a", "b"] {
        let d = work.join(n);
        common::git::init_repo(&d);
        fs::write(d.join("AGENTS.md"), VIBE_AGENTS).unwrap();
        common::git::commit_all(&d, "agents");
    }
    if let Some(text) = claude_md {
        fs::write(work.join("CLAUDE.md"), text).unwrap();
    }
    let out = home.vibe_in(
        &work,
        &[
            "install",
            "--toolkit",
            kit.to_str().unwrap(),
            "--claude-cloud",
        ],
        &[],
    );
    assert_ok(&out);
    assert!(
        fs::read_to_string(work.join("CLAUDE.md"))
            .unwrap()
            .contains("@a/AGENTS.md"),
        "install wrote the parent block"
    );
    (home, work)
}

#[test]
fn uninstall_claude_removes_the_recorded_parent_block() {
    // Text outside the markers stays byte-identical; the file stays because vibe did not create it.
    let mine = "# mine\n\ntail without newline";
    let (home, work) = multi_cloud_home("uninstall-parent-keep", Some(mine));
    let out = home.vibe(&["uninstall", "--claude"], &[]);
    assert_ok(&out);
    assert_eq!(
        fs::read_to_string(work.join("CLAUDE.md"))
            .unwrap()
            .trim_end(),
        mine.trim_end()
    );
    assert!(
        !fs::read_to_string(work.join("CLAUDE.md"))
            .unwrap()
            .contains("vibe:")
    );
    assert!(!state_path(&home).exists());

    // A file vibe created and left empty goes.
    let (home, work) = multi_cloud_home("uninstall-parent-created", None);
    assert_ok(&home.vibe(&["uninstall", "--claude"], &[]));
    assert!(!work.join("CLAUDE.md").exists());
    for n in ["a", "b"] {
        assert_eq!(
            common::git::git(&work.join(n), &["status", "--porcelain"]),
            ""
        );
    }
}

#[test]
fn uninstall_without_a_record_touches_no_parent_block() {
    let (home, work) = multi_cloud_home("uninstall-parent-norecord", None);
    let before = fs::read(work.join("CLAUDE.md")).unwrap();
    let path = state_path(&home);
    let text = fs::read_to_string(&path).unwrap();
    let mut doc = vibe_core::json::parse(&text).unwrap();
    let owned = doc
        .as_object_mut()
        .and_then(|o| o.get_mut("owned"))
        .and_then(vibe_core::json::Value::as_object_mut)
        .unwrap();
    assert!(owned.remove("blocks").is_some());
    fs::write(&path, vibe_core::json::to_pretty(&doc)).unwrap();
    assert_ok(&home.vibe(&["uninstall", "--claude"], &[]));
    assert_eq!(fs::read(work.join("CLAUDE.md")).unwrap(), before);
}

#[test]
fn uninstall_order_keeps_block_removal_after_settings_reversal() {
    let (home, work) = multi_cloud_home("uninstall-parent-order", None);
    user_settings(&home, "claude-md-and-agents-md");
    // A run that wrote the option earlier left its record (the block run itself sets none).
    let path = state_path(&home);
    let mut doc = vibe_core::json::parse(&fs::read_to_string(&path).unwrap()).unwrap();
    let rec = vibe_core::json::parse(&format!(
        r#"{{"file":"{}","pointer":"/pluginConfigs/cc-plugin-agents-md@builtin/options/instructionFiles","value":"claude-md-and-agents-md"}}"#,
        home.path(SETTINGS).display()
    ))
    .unwrap();
    let mut settings = vibe_core::json::Object::new();
    settings.insert("claude:instructionFiles", rec);
    doc.as_object_mut()
        .and_then(|o| o.get_mut("owned"))
        .and_then(vibe_core::json::Value::as_object_mut)
        .unwrap()
        .insert("settings", vibe_core::json::Value::Object(settings));
    fs::write(&path, vibe_core::json::to_pretty(&doc)).unwrap();
    clear_claude_log(&home);
    let out = home.vibe(&["uninstall", "--claude"], &[]);
    assert_ok(&out);
    // Every plugin the record says we installed is uninstalled, and `vibe`'s marketplace is
    // removed with its last user; the two official-marketplace plugins install alongside the
    // vibe plugin by default, so they come off in the same pass.
    assert_eq!(
        calls(&home),
        [
            "plugin uninstall vibe@vibe -s user",
            "plugin marketplace remove vibe",
            "plugin uninstall feature-dev@claude-plugins-official -s user",
            "plugin uninstall superpowers@claude-plugins-official -s user"
        ]
    );
    let text = out.text();
    let at = |needle: &str| {
        text.find(needle)
            .unwrap_or_else(|| panic!("{needle}\n{text}"))
    };
    let settings = at(&home.path(SETTINGS).display().to_string());
    let parent = at(&work.join("CLAUDE.md").display().to_string());
    let store = at(&home.path(".claude/CLAUDE.md").display().to_string());
    assert!(settings < parent && parent < store, "{text}");
    assert!(!work.join("CLAUDE.md").exists());
}

#[test]
fn tooling_skill_reliability_5_mixed_toolkit_fresh_install_is_stable() {
    let home = store_home("mixed-toolkit-fresh");
    common::fake_host(&home, "codex");
    let kit = toolkit(&home);
    home.write(
        "kit/flow/SKILL.md",
        "---\nname: flow\ndescription: Current flow.\n---\n",
    );
    home.write(
        "kit/unrelated/SKILL.md",
        "---\nname: unrelated\ndescription: Other.\n---\n",
    );
    let hub = home.path(".agents/skills");
    for _ in 0..2 {
        assert_ok(&install(&home, &kit, &["--codex"]));
        for (name, source) in [
            ("vibe", "vibe-root"),
            ("flow", "flow"),
            ("spec", "spec"),
            ("review", "review"),
            ("task", "task"),
            ("config", "config"),
            ("unrelated", "unrelated"),
        ] {
            assert_eq!(fs::read_link(hub.join(name)).unwrap(), kit.join(source));
        }
        assert!(!hub.join("vibe-root").exists());
    }
}

#[test]
fn tooling_skill_reliability_5_legacy_links_and_runtime_survive_upgrade() {
    use std::os::unix::fs::symlink;
    let home = store_home("legacy-runtime-links");
    common::fake_host(&home, "codex");
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &["--codex"]));
    let hub = home.path(".agents/skills");
    let old_flow = kit.join("vibe");
    let old_router = kit.join("vibe-root");
    fs::write(old_flow.join("state.json"), b"legacy cursor").unwrap();
    fs::create_dir_all(old_flow.join("evidence")).unwrap();
    fs::write(old_flow.join("evidence/quick.md"), b"legacy receipt").unwrap();
    fs::remove_file(hub.join("vibe")).unwrap();
    fs::remove_file(hub.join("flow")).unwrap();
    symlink(&old_flow, hub.join("vibe")).unwrap();
    symlink(&old_router, hub.join("vibe-root")).unwrap();
    let state_file = state_path(&home);
    let mut state: serde_json::Value =
        serde_json::from_slice(&fs::read(&state_file).unwrap()).unwrap();
    let links = state["owned"]["links"].as_array_mut().unwrap();
    links.retain(|entry| {
        entry["path"] != hub.join("vibe").to_string_lossy().as_ref()
            && entry["path"] != hub.join("flow").to_string_lossy().as_ref()
    });
    for (name, target) in [("vibe", &old_flow), ("vibe-root", &old_router)] {
        links.push(serde_json::json!({"path":hub.join(name), "target":target}));
    }
    fs::write(&state_file, serde_json::to_vec_pretty(&state).unwrap()).unwrap();
    home.write(
        "kit/flow/SKILL.md",
        "---\nname: flow\ndescription: Current flow.\n---\n",
    );
    assert_ok(&install(&home, &kit, &["--codex"]));
    assert_ok(&install(&home, &kit, &["--codex"]));
    assert_eq!(fs::read_link(hub.join("vibe")).unwrap(), old_flow);
    assert_eq!(fs::read_link(hub.join("vibe-root")).unwrap(), old_router);
    assert!(!hub.join("flow").exists());
    assert_ok(&home.vibe(&["uninstall", "--codex"], &[]));
    assert_eq!(
        fs::read(old_flow.join("state.json")).unwrap(),
        b"legacy cursor"
    );
    assert_eq!(
        fs::read(old_flow.join("evidence/quick.md")).unwrap(),
        b"legacy receipt"
    );
}

#[test]
fn tooling_skill_reliability_5_uninstall_keeps_payload_runtime() {
    let home = store_home("payload-runtime-uninstall");
    common::fake_host(&home, "codex");
    let kit = toolkit(&home);
    assert_ok(&install(&home, &kit, &["--codex"]));
    let legacy = home.path(&format!(
        ".local/share/vibe/plugins/{}/codex/skills/vibe",
        env!("CARGO_PKG_VERSION")
    ));
    fs::write(legacy.join("state.json"), b"cursor").unwrap();
    fs::create_dir_all(legacy.join("evidence")).unwrap();
    fs::write(legacy.join("evidence/quick.md"), b"receipt").unwrap();
    let preview = home.vibe(&["uninstall", "--codex", "--dry-run"], &[]);
    assert_ok(&preview);
    assert!(
        preview.text().contains("legacy flow runtime"),
        "{}",
        preview.text()
    );
    let done = home.vibe(&["uninstall", "--codex"], &[]);
    assert_ok(&done);
    assert!(
        done.text().contains("legacy flow runtime"),
        "{}",
        done.text()
    );
    assert_eq!(fs::read(legacy.join("state.json")).unwrap(), b"cursor");
    assert_eq!(
        fs::read(legacy.join("evidence/quick.md")).unwrap(),
        b"receipt"
    );
}

// tooling-skill-reliability/6: a failed native removal keeps its receipt for retry.
#[test]
fn omp_official_marketplace_remove_failure_retries() {
    let home = store_home("omp-official-remove-retry");
    common::fake_host(&home, "omp");
    home.write_json(
        ".local/state/vibe/state.json",
        r#"{"v":1,"store_hash":"","mcp_hash":"","owned":{"omp_official_marketplace":true}}"#,
    );
    home.write_json(".omp/marketplaces.json", r#"{"marketplaces":[{"name":"claude-plugins-official","sourceUri":"https://github.com/anthropics/claude-plugins-official.git"}]}"#);
    let failed = home.vibe(
        &["uninstall", "--omp"],
        &[("FAKE_FAIL_MATCH", "marketplace remove")],
    );
    assert_eq!(failed.code, 1, "{} {}", failed.text(), failed.stderr);
    assert_eq!(
        state(&home)
            .path(&["owned", "omp_official_marketplace"])
            .and_then(|v| v.as_bool()),
        Some(true)
    );
    let retry = home.vibe(&["uninstall", "--omp"], &[]);
    assert_ok(&retry);
    assert!(!state_path(&home).exists());
}

// tooling-skill-reliability/6: shared registrations remain retryable after other plugins leave.
#[test]
fn omp_shared_marketplace_preserves_state_for_retry() {
    let home = store_home("omp-official-shared-retry");
    common::fake_host(&home, "omp");
    home.write_json(
        ".local/state/vibe/state.json",
        r#"{"v":1,"store_hash":"","mcp_hash":"","owned":{"omp_official_marketplace":true}}"#,
    );
    home.write_json(".omp/marketplaces.json", r#"{"marketplaces":[{"name":"claude-plugins-official","sourceUri":"https://github.com/anthropics/claude-plugins-official.git"}]}"#);
    home.write_json(
        ".omp/plugins/installed_plugins.json",
        r#"{"plugins":{"other@claude-plugins-official":[]}}"#,
    );
    let preview = home.vibe(&["uninstall", "--omp", "--dry-run"], &[]);
    assert_ok(&preview);
    assert!(
        !preview
            .text()
            .contains(&format!("would remove {}", state_path(&home).display()))
    );
    let first = home.vibe(&["uninstall", "--omp"], &[]);
    assert_ok(&first);
    assert!(state_path(&home).exists());
    assert!(
        !home.path("omp-argv.log").exists()
            || !home
                .read("omp-argv.log")
                .contains("marketplace\u{1f}remove")
    );
    home.write_json(".omp/plugins/installed_plugins.json", r#"{"plugins":{}}"#);
    let preview = home.vibe(&["uninstall", "--omp", "--dry-run"], &[]);
    assert_ok(&preview);
    assert!(
        preview
            .text()
            .contains(&format!("would remove {}", state_path(&home).display()))
    );
    let retry = home.vibe(&["uninstall", "--omp"], &[]);
    assert_ok(&retry);
    assert!(!state_path(&home).exists());
}

// tooling-skill-reliability/6: a missing host cannot erase the pending marketplace receipt.
#[test]
fn omp_missing_cli_retains_marketplace_ownership() {
    let home = store_home("omp-official-missing-cli");
    home.write_json(".local/state/vibe/state.json", r#"{"v":1,"store_hash":"","mcp_hash":"","owned":{"omp_official_marketplace":true,"extra_plugins":{"omp":["superpowers@claude-plugins-official"]}}}"#);
    home.write_json(".omp/marketplaces.json", r#"{"marketplaces":[{"name":"claude-plugins-official","sourceUri":"https://github.com/anthropics/claude-plugins-official.git"}]}"#);
    let result = home.vibe(&["uninstall", "--omp"], &[]);
    assert_eq!(result.code, 1, "{} {}", result.text(), result.stderr);
    assert_eq!(
        state(&home)
            .path(&["owned", "omp_official_marketplace"])
            .and_then(|v| v.as_bool()),
        Some(true)
    );
}

// tooling-skill-reliability/6: a shared or absent official marketplace never blocks other hosts.
#[test]
fn omp_marketplace_state_does_not_block_core_or_other_hosts() {
    for (case, registry, plugin_registry, receipt) in [
        (
            "shared",
            r#"{"marketplaces":[{"name":"claude-plugins-official","sourceUri":"https://github.com/anthropics/claude-plugins-official.git"}]}"#,
            r#"{"plugins":{"foreign@claude-plugins-official":[]}}"#,
            true,
        ),
        (
            "absent",
            r#"{"marketplaces":[]}"#,
            r#"{"plugins":{}}"#,
            false,
        ),
        (
            "changed",
            r#"{"marketplaces":[{"name":"claude-plugins-official","sourceUri":"https://example.com/foreign"}]}"#,
            r#"{"plugins":{}}"#,
            false,
        ),
        (
            "invalid-entry",
            r#"{"marketplaces":[{}]}"#,
            r#"{"plugins":{}}"#,
            true,
        ),
        (
            "malformed",
            r#"{"marketplaces":null}"#,
            r#"{"plugins":{}}"#,
            true,
        ),
    ] {
        let home = store_home(&format!("omp-multi-{case}"));
        common::fake_host(&home, "omp");
        common::fake_host(&home, "codex");
        home.write_json(".local/state/vibe/state.json", r#"{"v":1,"store_hash":"","mcp_hash":"","owned":{"omp_official_marketplace":true,"plugin_actions":{"omp":{"marketplace_dir":"/tmp/vibe-payload","marketplace":"vibe","plugin":"vibe@vibe","version":"1","vibe_bin":"/tmp/vibe","scope":"user","installed":true},"codex":{"marketplace_dir":"/tmp/vibe-payload","marketplace":"vibe","plugin":"vibe@vibe","version":"1","vibe_bin":"/tmp/vibe","scope":"user","installed":true}}}}"#);
        home.write_json(".omp/marketplaces.json", registry);
        home.write_json(".omp/plugins/installed_plugins.json", plugin_registry);
        let out = home.vibe(&["uninstall", "--omp", "--codex"], &[]);
        assert_ok(&out);
        let omp_calls = home.read("omp-argv.log");
        let codex_calls = home.read("codex-argv.log");
        assert!(
            omp_calls.contains("uninstall\u{1f}vibe@vibe"),
            "{case}: {omp_calls}"
        );
        assert!(
            codex_calls.contains("remove\u{1f}vibe@vibe"),
            "{case}: {codex_calls}"
        );
        assert!(
            !omp_calls.contains("remove\u{1f}claude-plugins-official"),
            "{case}: {omp_calls}"
        );
        assert_eq!(state_path(&home).exists(), receipt, "{case}");
        assert_eq!(
            home.read(".omp/marketplaces.json"),
            vibe_core::json::to_pretty(&vibe_core::json::parse(registry).unwrap())
        );
        if case == "changed" {
            home.write_json(".omp/marketplaces.json", r#"{"marketplaces":[{"name":"claude-plugins-official","sourceUri":"https://github.com/anthropics/claude-plugins-official.git"}]}"#);
            let before_calls = home.read("omp-argv.log");
            assert_ok(&home.vibe(&["uninstall", "--omp"], &[]));
            assert_eq!(home.read("omp-argv.log"), before_calls);
        }
        if receipt {
            let remaining = state(&home);
            assert!(
                remaining.path(&["owned", "plugin_actions"]).is_none(),
                "{case}"
            );
            assert_eq!(
                remaining
                    .path(&["owned", "omp_official_marketplace"])
                    .and_then(|v| v.as_bool()),
                Some(true)
            );
            assert_eq!(
                home.read(".omp/marketplaces.json"),
                vibe_core::json::to_pretty(&vibe_core::json::parse(registry).unwrap())
            );
        }
    }
}
