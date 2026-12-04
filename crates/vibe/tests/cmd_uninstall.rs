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
    let recs = fs::read_to_string(repo.join(".vibe/install-state.json")).unwrap();
    assert!(recs.contains("\"claude\""), "{recs}");
    assert!(!recs.contains("\"opencode\""), "{recs}");
    assert!(repo.join("AGENTS.md").is_file());
    let out = home.vibe(&["uninstall", "--claude", "--local", r], &[]);
    assert_ok(&out);
    assert!(!repo.join(".vibe/install-state.json").exists());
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
