#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(unix)]
//! `vibe install --local` and `vibe uninstall --local`: repo init, the install state, legacy
//! migration and the multicall links.
mod cmd_support;
mod common;
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

use cmd_support::*;
use common::{Home, Out};

const IDLE: &str = "{\n  \"flow\": \"idle\",\n  \"phase\": \"idle\",\n  \"feature\": null,\n  \"updated\": null\n}\n";
const LIVE: &str = "{\n  \"flow\": \"feature\",\n  \"phase\": \"impl\",\n  \"feature\": \"x\",\n  \"updated\": \"2026-11-28T10:00:00Z\"\n}\n";
const START: &str = "<!-- vibe:instructions:start -->";
const END: &str = "<!-- vibe:instructions:end -->";

fn assert_ok(out: &Out) {
    assert_eq!(out.code, 0, "{}\n{}", out.text(), out.stderr);
}

/// A home with a store, every fake host CLI and a repository `repo` (a `.git` directory).
fn setup(name: &str) -> (Home, PathBuf, PathBuf) {
    let home = Home::with_store(name);
    common::fake_all(&home);
    let kit = toolkit(&home);
    let repo = home.path("repo");
    fs::create_dir_all(repo.join(".git")).unwrap();
    (home, kit, repo)
}

fn local(home: &Home, kit: &Path, repo: &Path, hosts: &[&str]) -> Out {
    let mut args: Vec<&str> = hosts.to_vec();
    args.extend(["--local", repo.to_str().unwrap()]);
    install(home, kit, &args)
}

fn uninstall_local(home: &Home, repo: &Path, extra: &[&str]) -> Out {
    let mut args = vec!["uninstall", "--local", repo.to_str().unwrap()];
    args.extend_from_slice(extra);
    home.vibe(&args, &[])
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

/// Every file and link below `dir`: its bytes (or link target), keyed by relative path.
fn tree(dir: &Path) -> BTreeMap<String, String> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        let Ok(rd) = fs::read_dir(dir) else { return };
        for e in rd {
            let path = e.unwrap().path();
            let rel = path.strip_prefix(root).unwrap().display().to_string();
            let meta = fs::symlink_metadata(&path).unwrap();
            if meta.file_type().is_symlink() {
                out.insert(
                    rel,
                    format!("-> {}", fs::read_link(&path).unwrap().display()),
                );
            } else if meta.is_dir() {
                out.insert(format!("{rel}/"), String::new());
                walk(root, &path, out);
            } else {
                out.insert(rel, fs::read_to_string(&path).unwrap_or_default());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

#[test]
fn local_install_seeds_cursor_only_when_absent() {
    let (home, kit, repo) = setup("local-seed");
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    assert_eq!(read(&repo.join(".vibe/run/flow/state.json")), IDLE);
    let agents = read(&repo.join("AGENTS.md"));
    assert!(agents.contains(START) && agents.contains(END), "{agents}");
    let ignore = read(&repo.join(".gitignore"));
    for line in [
        ".vibe/run/",
        ".vibe/last-inject",
        ".vibe/spec-session",
        ".vibe/install-state.json",
    ] {
        assert_eq!(ignore.lines().filter(|l| *l == line).count(), 1, "{ignore}");
    }
    // A live cursor of an earlier layout must not be shadowed by a seeded idle one.
    let other = home.path("legacy-cursor");
    fs::create_dir_all(other.join(".git")).unwrap();
    write(&other.join(".agents/skills/vibe/state.json"), LIVE);
    assert_ok(&local(&home, &kit, &other, &["--opencode"]));
    assert!(!other.join(".vibe/run/flow/state.json").exists());
    assert_eq!(read(&other.join(".agents/skills/vibe/state.json")), LIVE);
}

#[test]
fn hermes_local_uninstall_takes_the_repo_init_with_it() {
    // Hermes has no project scope and keeps no project record, so its local install leaves only
    // the repo's own init records; naming it must still remove them.
    let (home, kit, repo) = setup("local-hermes-uninstall");
    let before = tree(&repo);
    assert_ok(&local(&home, &kit, &repo, &["--hermes"]));
    assert!(repo.join("AGENTS.md").exists());
    let out = uninstall_local(&home, &repo, &["--hermes"]);
    assert_ok(&out);
    assert!(!out.text().contains("nothing installed"), "{}", out.text());
    let mut after = tree(&repo);
    // The flow cursor is the user's and stays.
    assert!(after.remove(".vibe/run/flow/state.json").is_some());
    for dir in [".vibe/", ".vibe/run/", ".vibe/run/flow/"] {
        after.remove(dir);
    }
    assert_eq!(after, before);
    // With another host's pointer record left in the repo, the init stays.
    assert_ok(&local(&home, &kit, &repo, &["--hermes", "--opencode"]));
    assert_ok(&uninstall_local(&home, &repo, &["--hermes"]));
    assert!(repo.join("AGENTS.md").exists());
}

#[test]
fn live_cursor_survives_reinstall() {
    let (home, kit, repo) = setup("local-live-cursor");
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    write(&repo.join(".vibe/run/flow/state.json"), LIVE);
    let out = local(&home, &kit, &repo, &["--opencode"]);
    assert_ok(&out);
    assert_eq!(read(&repo.join(".vibe/run/flow/state.json")), LIVE);
    // Uninstall reports the cursor and keeps it.
    let out = uninstall_local(&home, &repo, &[]);
    assert_ok(&out);
    assert_eq!(read(&repo.join(".vibe/run/flow/state.json")), LIVE);
    assert!(
        out.text().contains("kept .vibe/run/flow/state.json"),
        "{}",
        out.text()
    );
}

#[test]
fn local_install_never_touches_docs_spec() {
    let (home, kit, repo) = setup("local-spec");
    write(&repo.join("docs/spec/plan.md"), "plan\n");
    write(&repo.join("docs/spec/lessons.md"), "lessons\n");
    let before = tree(&repo.join("docs"));
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    assert_ok(&uninstall_local(&home, &repo, &[]));
    assert_eq!(tree(&repo.join("docs")), before);
    // A repo without a spec root gets a note, not a spec tree.
    let bare = home.path("bare");
    fs::create_dir_all(bare.join(".git")).unwrap();
    let out = local(&home, &kit, &bare, &["--opencode"]);
    assert_ok(&out);
    let legacy_root = bare.join(".spec"); // literal
    assert!(!bare.join("docs").exists() && !legacy_root.exists());
    let spec = read(&bare.join(".vibe/spec.json"));
    assert!(spec.contains("\"specMode\": \"spec-less\""), "{spec}");
    assert!(out.text().contains("spec-less"), "{}", out.text());
    let agents = read(&bare.join("AGENTS.md"));
    assert!(agents.contains("supported spec-less mode"), "{agents}");
}

#[test]
fn local_install_preserves_existing_spec_config() {
    let (home, kit, repo) = setup("local-spec-less-merge");
    write(
        &repo.join(".vibe/spec.json"),
        "{\"featureLayer\": \"vibe\"}\n",
    );
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    let doc: serde_json::Value =
        serde_json::from_str(&read(&repo.join(".vibe/spec.json"))).unwrap();
    assert_eq!(doc["featureLayer"], "vibe", "{doc}");
    assert_eq!(doc["specMode"], "spec-less", "{doc}");
}

#[test]
fn uninstall_removes_only_the_spec_less_key() {
    let (home, kit, repo) = setup("local-spec-less-uninstall");
    write(
        &repo.join(".vibe/spec.json"),
        "{\"featureLayer\": \"vibe\"}\n",
    );
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    assert_ok(&uninstall_local(&home, &repo, &[]));
    let doc: serde_json::Value =
        serde_json::from_str(&read(&repo.join(".vibe/spec.json"))).unwrap();
    assert_eq!(doc["featureLayer"], "vibe", "{doc}");
    assert!(doc.get("specMode").is_none(), "{doc}");
    // A file install created goes with the install.
    let bare = home.path("bare-uninstall");
    fs::create_dir_all(bare.join(".git")).unwrap();
    assert_ok(&local(&home, &kit, &bare, &["--opencode"]));
    assert_ok(&uninstall_local(&home, &bare, &[]));
    assert!(!bare.join(".vibe/spec.json").exists());
}

#[test]
fn local_install_does_not_mark_a_repo_with_a_spec_root() {
    let (home, kit, repo) = setup("local-spec-root");
    fs::create_dir_all(repo.join("docs/spec")).unwrap();
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    assert!(!repo.join(".vibe/spec.json").exists());
    let agents = read(&repo.join("AGENTS.md"));
    assert!(!agents.contains("supported spec-less mode"), "{agents}");
    let out = local(&home, &kit, &repo, &["--opencode"]);
    assert_ok(&out);
    assert!(!out.text().contains("spec-less"), "{}", out.text());
}

#[test]
fn local_second_run_no_changes() {
    let (home, kit, repo) = setup("local-second");
    write(&repo.join("AGENTS.md"), "# Mine\n\nUser prose.\n");
    write(&repo.join(".gitignore"), "target/\n");
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    let first = tree(&repo);
    let out = local(&home, &kit, &repo, &["--opencode"]);
    assert_ok(&out);
    assert_eq!(tree(&repo), first);
    assert!(out.text().contains("nothing to do"), "{}", out.text());
    for verb in ["wrote ", "removed ", "linked "] {
        assert!(
            !out.text().lines().any(|l| l.starts_with(verb)),
            "{}",
            out.text()
        );
    }
}

#[test]
fn local_install_keeps_user_text_and_the_claude_link() {
    let (home, kit, repo) = setup("local-agents");
    let prose = "# Mine\n\nUser prose, kept byte for byte.\n";
    write(&repo.join("AGENTS.md"), prose);
    symlink("AGENTS.md", repo.join("CLAUDE.md")).unwrap();
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    let agents = read(&repo.join("AGENTS.md"));
    assert!(agents.starts_with(prose), "{agents}");
    assert_eq!(agents.matches(START).count(), 1);
    assert!(
        fs::symlink_metadata(repo.join("CLAUDE.md"))
            .unwrap()
            .is_symlink()
    );
    assert_eq!(
        fs::read_link(repo.join("CLAUDE.md")).unwrap(),
        Path::new("AGENTS.md")
    );
    // A block that is already there is replaced in place, text around it untouched.
    let stale = format!("top\n\n{START}\nold\n{END}\n\nbottom\n");
    write(&repo.join("AGENTS.md"), &stale);
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    let agents = read(&repo.join("AGENTS.md"));
    assert!(
        agents.starts_with("top\n\n") && agents.ends_with("\n\nbottom\n"),
        "{agents}"
    );
    assert_eq!(agents.matches(START).count(), 1);
    assert!(!agents.contains("\nold\n"));
}

#[test]
fn reversed_markers_are_refused_and_left_untouched() {
    let (home, kit, repo) = setup("local-reversed");
    let broken = format!("keep\n{END}\nmiddle\n{START}\ntail\n");
    write(&repo.join("AGENTS.md"), &broken);
    let out = local(&home, &kit, &repo, &["--opencode"]);
    assert_eq!(out.code, 1, "{}", out.text());
    assert_eq!(read(&repo.join("AGENTS.md")), broken);
}

#[test]
fn local_uninstall_reverses_only_recorded_actions() {
    let (home, kit, repo) = setup("local-uninstall");
    let prose = "# Mine\n\nUser prose.\n";
    write(&repo.join("AGENTS.md"), prose);
    // The user already ignores one of the three paths: vibe does not own that line.
    write(&repo.join(".gitignore"), "target/\n.vibe/run/\n");
    write(&repo.join(".opencode/plugins/other.ts"), "// mine\n");
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    assert!(repo.join(".opencode/plugins/vibe.ts").is_file());
    assert!(repo.join(".vibe/install-state.json").is_file());
    let out = uninstall_local(&home, &repo, &[]);
    assert_ok(&out);
    assert_eq!(read(&repo.join("AGENTS.md")), prose);
    assert_eq!(read(&repo.join(".gitignore")), "target/\n.vibe/run/\n");
    assert!(!repo.join(".opencode/plugins/vibe.ts").exists());
    assert_eq!(read(&repo.join(".opencode/plugins/other.ts")), "// mine\n");
    assert!(!repo.join(".vibe/install-state.json").exists());
    assert!(
        repo.join(".opencode/plugins").is_dir(),
        "the user's dir stays"
    );
    // Nothing is left to do the second time.
    let again = uninstall_local(&home, &repo, &[]);
    assert_ok(&again);
    assert!(
        again.text().contains("nothing installed"),
        "{}",
        again.text()
    );
}

#[test]
fn local_uninstall_removes_the_files_vibe_created() {
    let (home, kit, repo) = setup("local-uninstall-created");
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    assert_ok(&uninstall_local(&home, &repo, &[]));
    assert!(!repo.join("AGENTS.md").exists(), "AGENTS.md was vibe's");
    assert!(!repo.join(".opencode").exists(), "emptied dirs go too");
    assert!(!repo.join(".gitignore").exists(), ".gitignore was vibe's");
    // The cursor stays.
    assert_eq!(read(&repo.join(".vibe/run/flow/state.json")), IDLE);
}

#[test]
fn local_uninstall_with_empty_records_fails_loudly() {
    let (home, _kit, repo) = setup("local-empty-records");
    let empty = "{\"v\":1,\"records\":[]}\n";
    write(&repo.join(".vibe/install-state.json"), empty);
    write(&repo.join("AGENTS.md"), &format!("{START}\nx\n{END}\n"));
    let out = uninstall_local(&home, &repo, &[]);
    assert_eq!(out.code, 1, "{}\n{}", out.text(), out.stderr);
    assert!(out.text().contains("no records"), "{}", out.text());
    assert_eq!(read(&repo.join(".vibe/install-state.json")), empty);
    assert!(read(&repo.join("AGENTS.md")).contains("\nx\n"));
    // A record file that cannot be read is no clean restore either.
    write(&repo.join(".vibe/install-state.json"), "not json");
    assert_eq!(uninstall_local(&home, &repo, &[]).code, 1);
}

#[test]
fn local_dir_must_exist() {
    let (home, kit, _repo) = setup("local-dir");
    let out = install(&home, &kit, &["--opencode", "--local", "no-such-dir"]);
    assert_eq!(out.code, 2, "{}\n{}", out.text(), out.stderr);
    assert!(out.stderr.contains("not a directory"), "{}", out.stderr);
    let out = home.vibe(&["uninstall", "--local", "no-such-dir"], &[]);
    assert_eq!(out.code, 2, "{}\n{}", out.text(), out.stderr);
    assert!(out.stderr.contains("not a directory"), "{}", out.stderr);
    // A plain file is no directory either.
    write(&home.path("file"), "x");
    assert_eq!(
        install(&home, &kit, &["--opencode", "--local", "file"]).code,
        2
    );
}

#[test]
fn local_uninstall_keeps_a_marketplace_a_global_install_still_uses() {
    let (home, kit, repo) = setup("local-shared-market");
    assert_ok(&install(&home, &kit, &["--claude"]));
    assert_ok(&local(&home, &kit, &repo, &["--claude"]));
    let _ = fs::remove_file(home.path("claude-argv.log"));
    assert_ok(&uninstall_local(&home, &repo, &[]));
    let calls = home.claude_calls();
    assert!(
        calls.iter().any(|c| c.iter().any(|a| a == "uninstall")),
        "{calls:?}"
    );
    assert!(
        !calls.iter().any(|c| c.iter().any(|a| a == "remove")),
        "the marketplace is still the global install's: {calls:?}"
    );
    // The global plugin record is still there.
    let st = read(&home.path(".local/state/vibe/state.json"));
    assert!(st.contains("\"claude\""), "{st}");
}

// --- legacy migration ----------------------------------------------------------------------

const MANIFEST: &str = r#"{
  "version": 1,
  "comment": "vibe install manifest",
  "actions": [
    {"host": "claude", "kind": "file", "path": ".claude/hooks/stop-gate.sh"},
    {"host": "claude", "kind": "file", "path": ".claude/commands/flow.md"},
    {"host": "claude", "kind": "merge", "path": ".claude/settings.json"},
    {"host": "claude", "kind": "symlink", "path": ".claude/skills/vibe", "target": "../../.agents/skills/vibe"},
    {"host": "opencode", "kind": "file", "path": ".opencode/commands/flow.md"},
    {"host": "claude", "kind": "file", "path": "docs/spec/plan.md"},
    {"host": "claude", "kind": "file", "path": ".agents/skills/vibe/state.json"}
  ]
}
"#;

const USER_HOOK: &str = r#"{"type":"command","command":"/opt/mine/hook stop"}"#;

fn legacy_settings() -> String {
    let doc = format!(
        r#"{{"model":"opus","hooks":{{"Stop":[{{"hooks":[{{"type":"command","command":"bash \"$CLAUDE_PROJECT_DIR/.claude/hooks/stop-gate.sh\"","timeout":10}}]}},{{"hooks":[{USER_HOOK}]}}],"UserPromptSubmit":[{{"hooks":[{{"type":"command","command":"bash \"$CLAUDE_PROJECT_DIR/.claude/hooks/user-prompt-submit-inject.sh\"","timeout":10}}]}}]}}}}"#
    );
    let value = vibe_core::json::parse(&doc).unwrap();
    format!("{}\n", vibe_core::json::to_pretty(&value))
}

fn legacy_repo(home: &Home) -> PathBuf {
    let repo = home.path("legacy");
    fs::create_dir_all(repo.join(".git")).unwrap();
    write(&repo.join(".vibe/install-manifest.json"), MANIFEST);
    write(&repo.join(".claude/hooks/stop-gate.sh"), "#!/bin/sh\n");
    write(
        &repo.join(".claude/hooks/mine.sh"),
        "#!/bin/sh\necho mine\n",
    );
    write(&repo.join(".claude/commands/flow.md"), "flow\n");
    write(&repo.join(".claude/commands/mine.md"), "mine\n");
    write(&repo.join(".claude/settings.json"), &legacy_settings());
    write(&repo.join(".opencode/commands/flow.md"), "flow\n");
    write(&repo.join(".agents/skills/vibe/state.json"), LIVE);
    write(&repo.join(".agents/skills/vibe/SKILL.md"), "skill\n");
    write(&repo.join("docs/spec/plan.md"), "plan\n");
    fs::create_dir_all(repo.join(".claude/skills")).unwrap();
    symlink(
        "../../.agents/skills/vibe",
        repo.join(".claude/skills/vibe"),
    )
    .unwrap();
    repo
}

#[test]
fn legacy_manifest_wiring_removed_user_files_kept() {
    let (home, kit, _repo) = setup("legacy-manifest");
    let repo = legacy_repo(&home);
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    // Removed: what the manifest owns.
    for gone in [
        ".claude/hooks/stop-gate.sh",
        ".claude/commands/flow.md",
        ".claude/skills/vibe",
        ".opencode/commands/flow.md",
        ".vibe/install-manifest.json",
    ] {
        assert!(
            fs::symlink_metadata(repo.join(gone)).is_err(),
            "{gone} should be gone"
        );
    }
    // Kept: the user's own files and entries.
    assert_eq!(
        read(&repo.join(".claude/hooks/mine.sh")),
        "#!/bin/sh\necho mine\n"
    );
    assert_eq!(read(&repo.join(".claude/commands/mine.md")), "mine\n");
    let settings = vibe_core::json::parse(&read(&repo.join(".claude/settings.json"))).unwrap();
    let expect = vibe_core::json::parse(&format!(
        r#"{{"model":"opus","hooks":{{"Stop":[{{"hooks":[{USER_HOOK}]}}]}}}}"#
    ))
    .unwrap();
    assert_eq!(settings, expect);
    // Never the cursor (even when the manifest lists it), never docs/spec.
    assert_eq!(read(&repo.join(".agents/skills/vibe/state.json")), LIVE);
    assert!(!repo.join(".vibe/run/flow/state.json").exists());
    assert_eq!(read(&repo.join("docs/spec/plan.md")), "plan\n");
    assert!(repo.join(".agents/skills/vibe/SKILL.md").is_file());
    // The new install ran: records and the managed block are there.
    assert!(repo.join(".vibe/install-state.json").is_file());
    assert!(read(&repo.join("AGENTS.md")).contains(START));
    // Second run: no manifest, nothing more to migrate.
    let before = tree(&repo);
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    assert_eq!(tree(&repo), before);
}

#[test]
fn legacy_without_manifest_touches_nothing() {
    let (home, kit, _repo) = setup("legacy-bare");
    let repo = legacy_repo(&home);
    fs::remove_file(repo.join(".vibe/install-manifest.json")).unwrap();
    let before = tree(&repo);
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    let after = tree(&repo);
    for (path, bytes) in &before {
        assert_eq!(after.get(path), Some(bytes), "{path} changed");
    }
    // Only the new install's own files were added.
    let added: Vec<&String> = after.keys().filter(|k| !before.contains_key(*k)).collect();
    for path in added {
        assert!(
            path.starts_with(".vibe/")
                || path.starts_with(".opencode/")
                || path == "AGENTS.md"
                || path == ".gitignore",
            "unexpected new path {path}"
        );
    }
}

#[test]
fn a_manifest_cannot_reach_through_a_symlink() {
    let (home, kit, _repo) = setup("legacy-escape");
    let repo = home.path("escape");
    fs::create_dir_all(repo.join(".git")).unwrap();
    let outside = home.path("outside");
    write(&outside.join("victim.txt"), "keep\n");
    symlink(&outside, repo.join("link")).unwrap();
    write(
        &repo.join(".vibe/install-manifest.json"),
        r#"{"version":1,"actions":[{"host":"x","kind":"file","path":"link/victim.txt"},{"host":"x","kind":"file","path":"../outside/victim.txt"}]}"#,
    );
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    assert_eq!(read(&outside.join("victim.txt")), "keep\n");
}

// --- multicall links ----------------------------------------------------------------------

/// Runs the copy `bin` of vibe (not the one in the build directory) in `home`.
fn run_copy(home: &Home, bin: &Path, args: &[&str]) -> Out {
    let output = Command::new(bin)
        .args(args)
        .current_dir(&home.dir)
        .env_clear()
        .env("HOME", &home.dir)
        .env("LC_ALL", "C")
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", home.path("bin").display()),
        )
        .output()
        .unwrap();
    Out {
        code: output.status.code().unwrap_or(-1),
        stdout: output.stdout,
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn copied_binary(home: &Home) -> PathBuf {
    let bin = home.path("pkg/vibe");
    common::copy_exec(Path::new(env!("CARGO_BIN_EXE_vibe")), &bin);
    bin
}

#[test]
fn multicall_symlinks_created_and_removed() {
    let (home, kit, _repo) = setup("multicall");
    let bin = copied_binary(&home);
    let out = run_copy(
        &home,
        &bin,
        &["install", "--toolkit", kit.to_str().unwrap(), "--opencode"],
    );
    assert_ok(&out);
    for name in ["vibe-spec", "vibe-flow"] {
        let link = home.path(&format!("pkg/{name}"));
        assert_eq!(fs::read_link(&link).unwrap(), Path::new("vibe"), "{name}");
    }
    // The links behave as the tools they are named after.
    let spec = run_copy(&home, &home.path("pkg/vibe-spec"), &["--help"]);
    assert_ok(&spec);
    assert!(
        spec.text().contains("The vibe spec tool"),
        "{}",
        spec.text()
    );
    let flow = run_copy(&home, &home.path("pkg/vibe-flow"), &["--help"]);
    assert_ok(&flow);
    assert!(
        flow.text().contains("The vibe flow tool"),
        "{}",
        flow.text()
    );
    let cursor = run_copy(&home, &home.path("pkg/vibe-flow"), &["state", "get"]);
    assert_ok(&cursor);
    assert!(
        cursor.text().contains("\"flow\": \"idle\""),
        "{}",
        cursor.text()
    );
    // A second install changes nothing.
    let again = run_copy(
        &home,
        &bin,
        &["install", "--toolkit", kit.to_str().unwrap(), "--opencode"],
    );
    assert_ok(&again);
    assert!(
        !again.text().lines().any(|l| l.starts_with("linked ")),
        "{}",
        again.text()
    );
    // Uninstall removes the links it made, not the binary.
    assert_ok(&run_copy(&home, &bin, &["uninstall"]));
    for name in ["vibe-spec", "vibe-flow"] {
        assert!(fs::symlink_metadata(home.path(&format!("pkg/{name}"))).is_err());
    }
    assert!(bin.is_file());
}

#[test]
fn foreign_file_where_a_symlink_belongs_is_kept() {
    let (home, kit, _repo) = setup("multicall-foreign");
    let bin = copied_binary(&home);
    write(&home.path("pkg/vibe-spec"), "mine\n");
    symlink("/bin/sh", home.path("pkg/vibe-flow")).unwrap();
    let out = run_copy(
        &home,
        &bin,
        &["install", "--toolkit", kit.to_str().unwrap(), "--opencode"],
    );
    assert_ok(&out);
    assert_eq!(read(&home.path("pkg/vibe-spec")), "mine\n");
    assert_eq!(
        fs::read_link(home.path("pkg/vibe-flow")).unwrap(),
        Path::new("/bin/sh")
    );
    assert!(
        out.text()
            .lines()
            .any(|l| l.starts_with("kept ") && l.contains("vibe-spec")),
        "{}",
        out.text()
    );
    assert_ok(&run_copy(&home, &bin, &["uninstall"]));
    assert_eq!(read(&home.path("pkg/vibe-spec")), "mine\n");
    assert_eq!(
        fs::read_link(home.path("pkg/vibe-flow")).unwrap(),
        Path::new("/bin/sh")
    );
}

#[test]
fn bootstrapper_links_to_the_running_binary_are_silently_satisfied() {
    // install.sh creates `vibe-spec` / `vibe-flow` before `vibe install` runs: no "kept" note,
    // the links stay as they are and are never recorded or removed by uninstall.
    let (home, kit, _repo) = setup("multicall-bootstrapped");
    let bin = copied_binary(&home);
    for name in ["vibe-spec", "vibe-flow"] {
        symlink("vibe", home.path(&format!("pkg/{name}"))).unwrap();
    }
    for _ in 0..2 {
        let out = run_copy(
            &home,
            &bin,
            &["install", "--toolkit", kit.to_str().unwrap(), "--opencode"],
        );
        assert_ok(&out);
        assert!(
            !out.text()
                .lines()
                .any(|l| l.starts_with("kept ")
                    && (l.contains("vibe-spec") || l.contains("vibe-flow"))),
            "{}",
            out.text()
        );
        assert!(
            !out.text().lines().any(|l| l.starts_with("linked ")
                && (l.contains("vibe-spec") || l.contains("vibe-flow"))),
            "{}",
            out.text()
        );
    }
    let state = read(&global_state(&home));
    assert!(!state.contains("pkg/vibe-spec"), "unrecorded: {state}");
    assert_ok(&run_copy(&home, &bin, &["uninstall"]));
    for name in ["vibe-spec", "vibe-flow"] {
        assert_eq!(
            fs::read_link(home.path(&format!("pkg/{name}"))).unwrap(),
            Path::new("vibe"),
            "bootstrapper-owned links outlive uninstall"
        );
    }
}

#[test]
fn multicall_names_dispatch_in_the_build_tree_too() {
    let (home, _kit, _repo) = setup("multicall-names");
    let link = home.path("tools/vibe-flow");
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    symlink(env!("CARGO_BIN_EXE_vibe"), &link).unwrap();
    let out = run_copy(&home, &link, &["state", "get"]);
    assert_ok(&out);
    assert!(out.text().contains("\"phase\": \"idle\""), "{}", out.text());
    let spec = home.path("tools/vibe-spec");
    symlink(env!("CARGO_BIN_EXE_vibe"), &spec).unwrap();
    let out = run_copy(&home, &spec, &["--help"]);
    assert_ok(&out);
    assert!(out.text().contains("The vibe spec tool"), "{}", out.text());
}

// --- fix round 1: record paths, pointer records, coverage ---------------------------------

fn records_file(repo: &Path) -> PathBuf {
    repo.join(".vibe/install-state.json")
}

fn global_state(home: &Home) -> PathBuf {
    home.path(".local/state/vibe/state.json")
}

#[test]
fn a_record_with_an_absolute_path_is_refused_and_touches_nothing() {
    let (home, _kit, repo) = setup("record-absolute");
    let victim = home.path("victim.txt");
    let text = format!("keep\n{START}\nx\n{END}\n.vibe/run/\n");
    write(&victim, &text);
    for rec in [
        format!(r#"{{"kind":"block","path":"{}"}}"#, victim.display()),
        format!(
            r#"{{"kind":"lines","path":"{}","lines":[".vibe/run/"]}}"#,
            victim.display()
        ),
        format!(r#"{{"kind":"cursor","path":"{}"}}"#, victim.display()),
    ] {
        write(
            &records_file(&repo),
            &format!(r#"{{"v":1,"records":[{rec}]}}"#),
        );
        let out = uninstall_local(&home, &repo, &[]);
        assert_eq!(out.code, 1, "{rec}: {}\n{}", out.text(), out.stderr);
        assert_eq!(read(&victim), text, "{rec}");
    }
}

#[test]
fn a_record_with_a_parent_component_is_refused() {
    let (home, _kit, repo) = setup("record-dotdot");
    let victim = home.path("victim.txt");
    let text = format!("{START}\nx\n{END}\n");
    write(&victim, &text);
    for rel in ["../victim.txt", "a/../../victim.txt", "", "./AGENTS.md"] {
        let rec = format!(r#"{{"kind":"block","path":"{rel}"}}"#);
        write(
            &records_file(&repo),
            &format!(r#"{{"v":1,"records":[{rec}]}}"#),
        );
        let out = uninstall_local(&home, &repo, &[]);
        assert_eq!(out.code, 1, "{rel}: {}\n{}", out.text(), out.stderr);
        assert_eq!(read(&victim), text, "{rel}");
    }
}

#[test]
fn a_symlinked_vibe_dir_is_not_followed() {
    let (home, kit, repo) = setup("record-vibe-link");
    let elsewhere = home.path("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    symlink(&elsewhere, repo.join(".vibe")).unwrap();
    // Install must not write records (or anything else) through the link.
    let out = local(&home, &kit, &repo, &["--opencode"]);
    assert_eq!(out.code, 1, "{}\n{}", out.text(), out.stderr);
    assert!(tree(&elsewhere).is_empty(), "{:?}", tree(&elsewhere));
    // Uninstall must not read records from behind the link.
    write(
        &elsewhere.join("install-state.json"),
        r#"{"v":1,"records":[{"kind":"block","path":"AGENTS.md"}]}"#,
    );
    let text = format!("{START}\nx\n{END}\n");
    write(&repo.join("AGENTS.md"), &text);
    let out = uninstall_local(&home, &repo, &[]);
    assert_eq!(out.code, 1, "{}\n{}", out.text(), out.stderr);
    assert_eq!(read(&repo.join("AGENTS.md")), text);
    assert!(elsewhere.join("install-state.json").is_file());
}

#[test]
fn uninstall_keeps_the_pointer_when_the_global_action_is_gone() {
    // Three ways the global action is missing: state deleted, repo moved, global uninstall.
    for case in ["state-deleted", "repo-moved", "global-uninstall"] {
        let (home, kit, repo) = setup(&format!("pointer-{case}"));
        assert_ok(&local(&home, &kit, &repo, &["--claude"]));
        assert!(read(&records_file(&repo)).contains("\"plugin\""));
        let target = match case {
            "state-deleted" => {
                fs::remove_file(global_state(&home)).unwrap();
                repo.clone()
            }
            "repo-moved" => {
                let moved = home.path("moved");
                fs::rename(&repo, &moved).unwrap();
                moved
            }
            _ => {
                assert_ok(&home.vibe(&["uninstall"], &[]));
                repo.clone()
            }
        };
        let _ = fs::remove_file(home.path("claude-argv.log"));
        let out = uninstall_local(&home, &target, &[]);
        assert_eq!(out.code, 1, "{case}: {}\n{}", out.text(), out.stderr);
        let all = format!("{}{}", out.text(), out.stderr);
        assert!(
            all.contains("not removed") && all.contains("not clean"),
            "{case}: {all}"
        );
        // The pointer stays, so a re-run (or the user) still sees the plugin.
        let kept = read(&records_file(&target));
        assert!(
            kept.contains("\"plugin\"") && !kept.contains("\"block\""),
            "{case}: {kept}"
        );
        // The repo-owned records were reversed.
        assert!(!target.join("AGENTS.md").exists(), "{case}");
    }
}

#[test]
fn opencode_file_is_removed_by_path_without_the_global_state() {
    let (home, kit, repo) = setup("pointer-opencode-nostate");
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    fs::remove_file(global_state(&home)).unwrap();
    assert_ok(&uninstall_local(&home, &repo, &[]));
    assert!(!repo.join(".opencode/plugins/vibe.ts").exists());
    assert!(!records_file(&repo).exists());
    // A moved repo: the record's key names the old location, so it is not this repository's
    // own; it is kept and reported, never acted on.
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    let moved = home.path("moved");
    fs::rename(&repo, &moved).unwrap();
    let out = uninstall_local(&home, &moved, &[]);
    assert_eq!(out.code, 1, "{}\n{}", out.text(), out.stderr);
    assert!(moved.join(".opencode/plugins/vibe.ts").is_file());
    assert!(read(&records_file(&moved)).contains("\"file\""));
}

#[test]
fn claude_and_codex_pointer_round_trips() {
    for host in ["claude", "codex"] {
        let (home, kit, repo) = setup(&format!("roundtrip-{host}"));
        let flag = format!("--{host}");
        assert_ok(&local(&home, &kit, &repo, &[&flag]));
        let records = read(&records_file(&repo));
        let kind = if host == "codex" { "config" } else { "plugin" };
        assert!(
            records.contains(&format!("\"{kind}\"")),
            "{host}: {records}"
        );
        if host == "codex" {
            assert!(read(&repo.join(".codex/config.toml")).contains("vibe@vibe"));
        }
        // Second run: no repo change, no new host call.
        let plugin_calls = |home: &Home| {
            let calls = if host == "claude" {
                home.claude_calls()
            } else {
                home.host_calls(host)
            };
            calls
                .iter()
                .filter(|c| c.first().is_some_and(|a| a == "plugin"))
                .count()
        };
        let calls = plugin_calls(&home);
        let before = tree(&repo);
        let again = local(&home, &kit, &repo, &[&flag]);
        assert_ok(&again);
        assert_eq!(tree(&repo), before, "{host}");
        assert_eq!(plugin_calls(&home), calls, "{host}");
        // Uninstall reverses the pointer and the repo-owned records.
        let _ = fs::remove_file(home.path(&format!("{host}-argv.log")));
        let out = uninstall_local(&home, &repo, &[]);
        assert_ok(&out);
        assert!(!records_file(&repo).exists(), "{host}");
        if host == "codex" {
            assert!(!repo.join(".codex/config.toml").exists());
        } else {
            let calls = home.claude_calls();
            assert!(
                calls.iter().any(|c| c.iter().any(|a| a == "uninstall")),
                "{calls:?}"
            );
        }
    }
}

#[test]
fn codex_local_uninstall_names_the_user_scope_plugin_that_stays() {
    let (home, kit, repo) = setup("codex-local-note");
    assert_ok(&local(&home, &kit, &repo, &["--codex"]));
    let out = uninstall_local(&home, &repo, &[]);
    assert_ok(&out);
    let note = out
        .text()
        .lines()
        .find(|l| l.starts_with("note codex:") && l.contains("user-scope plugin"))
        .unwrap_or_else(|| panic!("no codex user-scope note:\n{}", out.text()))
        .to_string();
    assert!(note.contains("`vibe uninstall --codex`"), "{note}");
    // A claude local uninstall has no such note.
    let (home, kit, repo) = setup("claude-local-nonote");
    assert_ok(&local(&home, &kit, &repo, &["--claude"]));
    let out = uninstall_local(&home, &repo, &[]);
    assert!(!out.text().contains("user-scope plugin"), "{}", out.text());
}

#[test]
fn gitignore_lines_match_whole_lines_only() {
    let (home, kit, repo) = setup("gitignore-exact");
    let user = "# .vibe/last-inject\n.vibe/run/cache\n  .vibe/spec-session\ntarget/\n";
    write(&repo.join(".gitignore"), user);
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    let ignore = read(&repo.join(".gitignore"));
    assert!(ignore.starts_with(user), "{ignore}");
    for line in [
        ".vibe/run/",
        ".vibe/last-inject",
        ".vibe/spec-session",
        ".vibe/install-state.json",
    ] {
        assert_eq!(
            ignore.lines().filter(|l| *l == line).count(),
            1,
            "{line}: {ignore}"
        );
    }
    let first = tree(&repo);
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    assert_eq!(tree(&repo), first);
    assert_ok(&uninstall_local(&home, &repo, &[]));
    assert_eq!(read(&repo.join(".gitignore")), user);
}

#[test]
fn flow_dir_legacy_cursor_blocks_seeding_and_survives() {
    let (home, kit, repo) = setup("legacy-flow-cursor");
    write(&repo.join(".agents/flow/state.json"), LIVE);
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    assert!(!repo.join(".vibe/run/flow/state.json").exists());
    assert_eq!(read(&repo.join(".agents/flow/state.json")), LIVE);
    assert_ok(&uninstall_local(&home, &repo, &[]));
    assert_eq!(read(&repo.join(".agents/flow/state.json")), LIVE);
}

#[test]
fn block_removal_keeps_what_the_user_added_to_a_created_file() {
    let (home, kit, repo) = setup("block-created-edited");
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    let mut agents = read(&repo.join("AGENTS.md"));
    agents.push_str("\nMy own rules.\n");
    write(&repo.join("AGENTS.md"), &agents);
    assert_ok(&uninstall_local(&home, &repo, &[]));
    // Block and vibe's title go; the user's text stays, and so does the file.
    assert_eq!(read(&repo.join("AGENTS.md")), "My own rules.\n");
    // A file the user owned before the install is never removed, even if only the block is left.
    let own = home.path("own");
    fs::create_dir_all(own.join(".git")).unwrap();
    write(&own.join("AGENTS.md"), "");
    assert_ok(&local(&home, &kit, &own, &["--opencode"]));
    assert_ok(&uninstall_local(&home, &own, &[]));
    assert_eq!(read(&own.join("AGENTS.md")), "");
}

#[test]
fn migration_keeps_the_manifest_while_a_step_can_be_retried() {
    let (home, kit, _repo) = setup("legacy-retry");
    let repo = legacy_repo(&home);
    write(&repo.join(".claude/settings.json"), "{ not json");
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    // The file entries went; the settings merge could not be undone, so the manifest stays.
    assert!(!repo.join(".claude/hooks/stop-gate.sh").exists());
    assert_eq!(read(&repo.join(".claude/settings.json")), "{ not json");
    assert!(repo.join(".vibe/install-manifest.json").is_file());
    // Fixed by hand, the next run finishes the job and drops the manifest.
    write(&repo.join(".claude/settings.json"), &legacy_settings());
    assert_ok(&local(&home, &kit, &repo, &["--opencode"]));
    assert!(!repo.join(".vibe/install-manifest.json").exists());
    assert!(!read(&repo.join(".claude/settings.json")).contains("stop-gate"));
}

#[test]
fn a_shared_marketplace_kept_at_local_uninstall_is_said() {
    let (home, kit, repo) = setup("shared-market-note");
    assert_ok(&install(&home, &kit, &["--claude"]));
    assert_ok(&local(&home, &kit, &repo, &["--claude"]));
    let out = uninstall_local(&home, &repo, &[]);
    assert_ok(&out);
    assert!(
        out.text()
            .lines()
            .any(|l| l.starts_with("kept ") && l.contains(".claude/settings.json")),
        "{}",
        out.text()
    );
}

// --- fix round 2: a record's key must be this repository's own ----------------------------

#[test]
fn foreign_pointer_keys_are_refused_and_act_on_nothing() {
    let (home, kit, repo) = setup("pointer-foreign");
    let other = home.path("other");
    fs::create_dir_all(other.join(".git")).unwrap();
    // A global install and another repository's install: their records must stay theirs.
    assert_ok(&install(
        &home,
        &kit,
        &["--claude", "--opencode", "--codex"],
    ));
    assert_ok(&local(
        &home,
        &kit,
        &other,
        &["--claude", "--opencode", "--codex"],
    ));
    let other_key = |host: &str| format!("{host}@{}", other.display());
    let cases: Vec<(&str, String, String)> = vec![
        (
            "config on the global claude key",
            "config",
            r#""host":"claude","key":"claude""#.into(),
        ),
        (
            "config, codex block of another repo",
            "config",
            format!(
                r#""host":"codex","key":"codex:plugin-project:{}""#,
                other.display()
            ),
        ),
        (
            "config, codex with a global key",
            "config",
            r#""host":"codex","key":"claude""#.into(),
        ),
        (
            "file on the global opencode key",
            "file",
            r#""host":"opencode","key":"opencode""#.into(),
        ),
        (
            "file on another repo's key",
            "file",
            format!(r#""host":"opencode","key":"{}""#, other_key("opencode")),
        ),
        (
            "plugin on another repo's key",
            "plugin",
            format!(r#""host":"claude","key":"{}""#, other_key("claude")),
        ),
        (
            "unknown host",
            "file",
            r#""host":"nosuchhost","key":"opencode""#.into(),
        ),
        (
            "kind and host do not fit",
            "file",
            r#""host":"claude","key":"claude""#.into(),
        ),
    ]
    .into_iter()
    .map(|(name, kind, rest)| (name, kind.to_string(), rest))
    .collect();
    let state_before = fs::read(global_state(&home)).unwrap();
    let plugin_file = home.path(".config/opencode/plugins/vibe.ts");
    let global_plugin = fs::read(&plugin_file).unwrap();
    for (name, kind, rest) in cases {
        write(
            &records_file(&repo),
            &format!(r#"{{"v":1,"records":[{{"kind":"{kind}",{rest}}}]}}"#),
        );
        for log in ["claude-argv.log", "codex-argv.log"] {
            let _ = fs::remove_file(home.path(log));
        }
        let out = uninstall_local(&home, &repo, &[]);
        let all = format!("{}{}", out.text(), out.stderr);
        assert_eq!(out.code, 1, "{name}: {all}");
        assert!(
            all.contains("not removed") && all.contains("not clean"),
            "{name}: {all}"
        );
        assert!(
            home.claude_calls().is_empty(),
            "{name}: {:?}",
            home.claude_calls()
        );
        assert!(home.host_calls("codex").is_empty(), "{name}");
        assert_eq!(
            fs::read(global_state(&home)).unwrap(),
            state_before,
            "{name}"
        );
        assert_eq!(fs::read(&plugin_file).unwrap(), global_plugin, "{name}");
        assert!(
            read(&records_file(&repo)).contains(&kind),
            "{name}: record kept"
        );
    }
}
