#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(unix)]
//! The flow after `vibe install --local` into a bare repository: the state machine, the write
//! policy and the Stop gate come from the data embedded in the binary, with no repo-side flow
//! data, script or checkout (design section 4, ruling R31).
mod cmd_support;
mod common;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use cmd_support::*;
use common::Home;
use serde_json::Value;

/// A home with a store, fake host CLIs and a bare repository: only `.git`, nothing of vibe.
fn bare(name: &str) -> (Home, PathBuf, PathBuf) {
    let home = Home::with_store(name);
    common::fake_all(&home);
    let kit = toolkit(&home);
    let repo = home.path("repo");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    (home, kit, repo)
}

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@t")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@t")
        .output()
        .unwrap()
        .status
        .success();
    assert!(ok, "git {args:?}");
}

fn install_local(home: &Home, kit: &Path, repo: &Path) {
    let out = install(
        home,
        kit,
        &["--opencode", "--local", repo.to_str().unwrap()],
    );
    assert_eq!(out.code, 0, "{}\n{}", out.text(), out.stderr);
}

/// Runs the real binary with a clean environment; the toolkit is not on its path.
fn vibe(args: &[&str], stdin: &[u8], cwd: &Path, home: &Path) -> (i32, String, String) {
    let mut child = Command::new(env!("CARGO_BIN_EXE_vibe"))
        .args(args)
        .current_dir(cwd)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", home)
        .env("LC_ALL", "C")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    common::write_stdin(child.stdin.take(), stdin);
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn payload(event: &str, repo: &Path, extra: Value) -> Vec<u8> {
    let mut doc = serde_json::json!({"hook_event_name": event, "cwd": repo, "session_id": "s"});
    for (k, v) in extra.as_object().unwrap() {
        doc[k] = v.clone();
    }
    doc.to_string().into_bytes()
}

fn hook(kind: &str, event: &str, repo: &Path, home: &Home, extra: Value) -> (i32, String, String) {
    vibe(
        &["hook", kind, "--host", "claude"],
        &payload(event, repo, extra),
        repo,
        &home.dir,
    )
}

fn write_tool(repo: &Path, file: &str) -> Value {
    serde_json::json!({"tool_name": "Write", "tool_input": {"file_path": repo.join(file), "content": "x"}})
}

// Reconciliation Task 2 / step 3: embedded machine facts and actor-aware policy.
#[test]
fn embedded_conductor_status_dispatch_and_actor_policy_use_the_runtime_cursor() {
    let (home, _kit, repo) = bare("local-flow-conductor");
    fs::create_dir_all(repo.join(".vibe/run/flow")).unwrap();
    fs::write(
        repo.join(".vibe/run/flow/state.json"),
        r#"{"flow":"feature","phase":"impl","feature":"demo"}"#,
    )
    .unwrap();
    let (code, out, err) = vibe(&["flow", "status"], b"", &repo, &home.dir);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("next: feature.verify"), "{out}");
    assert!(
        out.contains("delegate: superpowers:executing-plans"),
        "{out}"
    );
    let (_, out, err) = vibe(&["flow", "dispatch"], b"", &repo, &home.dir);
    assert!(out.starts_with("orders:\n"), "{out}\n{err}");
    assert!(out.contains("write surface: src/**, tests/**"), "{out}");
    for (actor, state, expected) in [
        ("root", "feature.impl", "warn:"),
        ("delegate", "feature.impl", "allow\n"),
        ("root", "quick.fix", "allow\n"),
    ] {
        let (code, out, err) = vibe(
            &[
                "flow", "policy", "decide", "src/a.rs", state, "--actor", actor,
            ],
            b"",
            &repo,
            &home.dir,
        );
        assert_eq!(code, 0, "{err}");
        assert!(out.starts_with(expected), "{out}");
    }
    // A conflicting legacy cursor does not override the authoritative runtime cursor.
    fs::create_dir_all(repo.join(".agents/skills/vibe")).unwrap();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../flow");
    fs::create_dir_all(repo.join(".agents/skills/vibe/content")).unwrap();
    for file in ["state-machine.json", "content/policy.json", "SKILL.md"] {
        fs::copy(
            source.join(file),
            repo.join(".agents/skills/vibe").join(file),
        )
        .unwrap();
    }
    fs::write(
        repo.join(".agents/skills/vibe/state.json"),
        r#"{"flow":"quick","phase":"fix","feature":null}"#,
    )
    .unwrap();
    let (code, out, err) = vibe(
        &["flow", "policy", "decide", "src/a.rs", "--actor", "root"],
        b"",
        &repo,
        &home.dir,
    );
    assert_eq!(code, 0, "{err}");
    assert!(out.starts_with("warn:"), "{out}\n{err}");
    let (_, out, _) = vibe(&["flow", "state", "get"], b"", &repo, &home.dir);
    assert!(out.contains("feature") && out.contains("impl"), "{out}");
}

#[test]
fn embedded_flow_doctor_names_the_bundled_claude_return_route() {
    let (home, _kit, repo) = bare("local-flow-return-doctor");
    let (code, out, err) = vibe(&["flow", "doctor"], b"", &repo, &home.dir);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("adapter.delegate-returned"), "{out}");
    assert!(out.contains("vibe hook post-tool --host claude"), "{out}");
    assert!(!out.contains("delegate-returned.sh"), "{out}");
}

#[test]
fn a_bare_repo_has_a_working_flow_after_local_install() {
    let (home, kit, repo) = bare("local-flow-bare");
    install_local(&home, &kit, &repo);
    assert!(
        !repo.join(".agents").exists(),
        "the repo must not need flow data of its own"
    );

    // `vibe flow state set` reads the embedded state machine.
    let (code, out, err) = vibe(
        &["flow", "state", "set", "feature.design", "demo"],
        b"",
        &repo,
        &home.dir,
    );
    assert_eq!(code, 0, "{out}\n{err}");

    // The prompt inject names the real state.
    let (code, out, err) = hook(
        "prompt",
        "UserPromptSubmit",
        &repo,
        &home,
        serde_json::json!({"prompt": "hi"}),
    );
    assert_eq!(code, 0, "{err}");
    let doc: Value = serde_json::from_str(&out).unwrap();
    let text = doc["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(text.starts_with("state=feature.design"), "{text}");
    assert!(!text.contains("state=unknown"), "{text}");

    // A direct write to the cursor is refused by the embedded policy.
    let (code, out, err) = hook(
        "pre-tool",
        "PreToolUse",
        &repo,
        &home,
        write_tool(&repo, ".vibe/run/flow/state.json"),
    );
    assert_eq!(code, 2, "{out}\n{err}");
    assert!(out.contains("\"decision\":\"block\""), "{out}");
    // An ordinary write passes.
    let (code, out, _) = hook(
        "pre-tool",
        "PreToolUse",
        &repo,
        &home,
        write_tool(&repo, "README.md"),
    );
    assert_eq!((code, out.as_str()), (0, ""));

    // The Stop gate: verify phase, edited code, no receipt.
    fs::write(
        repo.join(".vibe/run/flow/state.json"),
        r#"{"flow":"feature","phase":"verify","feature":"demo"}"#,
    )
    .unwrap();
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::write(repo.join("src/a.rs"), "fn main() {}\n").unwrap();
    let (code, out, err) = hook(
        "stop",
        "Stop",
        &repo,
        &home,
        serde_json::json!({"stop_hook_active": false}),
    );
    assert_eq!(code, 2, "{out}\n{err}");
    assert!(out.contains("\"decision\":\"block\""), "{out}");
    let (code, out, _) = hook(
        "stop",
        "Stop",
        &repo,
        &home,
        serde_json::json!({"stop_hook_active": true}),
    );
    assert_eq!((code, out.as_str()), (0, ""));
}

#[test]
fn a_repo_without_a_cursor_stays_untouched_by_the_embedded_flow() {
    // A global install must leave a repo without flow alone: the embedded data does not turn
    // the flow on, the cursor does.
    let (home, _kit, repo) = bare("local-flow-nocursor");
    let (code, out, _) = hook(
        "prompt",
        "UserPromptSubmit",
        &repo,
        &home,
        serde_json::json!({"prompt": "hi"}),
    );
    assert_eq!((code, out.as_str()), (0, ""));
    let (code, out, _) = hook(
        "pre-tool",
        "PreToolUse",
        &repo,
        &home,
        write_tool(&repo, "docs/spec/product.md"),
    );
    assert_eq!((code, out.as_str()), (0, ""), "no cursor, no guard");
}

#[test]
fn repo_flow_data_wins_over_the_embedded_data() {
    let (home, kit, repo) = bare("local-flow-repo-wins");
    install_local(&home, &kit, &repo);
    let data = repo.join(".agents/flow");
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("state-machine.json"), r#"{"states":{}}"#).unwrap();
    // The repo's own machine knows no feature.design, so the set is refused.
    let (code, _, err) = vibe(
        &["flow", "state", "set", "feature.design", "demo"],
        b"",
        &repo,
        &home.dir,
    );
    assert_ne!(code, 0, "{err}");
}

fn doctor_local(home: &Home, repo: &Path) -> (i32, Value) {
    let (code, out, err) = vibe(
        &[
            "doctor",
            "--opencode",
            "--local",
            repo.to_str().unwrap(),
            "--json",
        ],
        b"",
        repo,
        &home.dir,
    );
    let doc: Value = serde_json::from_str(&out).unwrap_or_else(|e| panic!("{e}: {out}\n{err}"));
    (code, doc)
}

fn finding_names(doc: &Value) -> Vec<String> {
    doc["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn doctor_local_is_green_only_when_the_flow_data_resolves() {
    let (home, kit, repo) = bare("local-flow-doctor");
    install_local(&home, &kit, &repo);
    let (code, doc) = doctor_local(&home, &repo);
    assert_eq!(code, 0, "{doc}");
    assert!(
        !finding_names(&doc).contains(&"flow-data-unresolved".to_string()),
        "{doc}"
    );

    // Repo data wins: a broken machine of its own leaves the flow inert, and doctor says so.
    let data = repo.join(".agents/flow");
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join("state-machine.json"), "{").unwrap();
    let (code, doc) = doctor_local(&home, &repo);
    assert_eq!(code, 1, "{doc}");
    assert!(
        finding_names(&doc).contains(&"flow-data-unresolved".to_string()),
        "{doc}"
    );
}

#[test]
fn a_warn_only_verdict_reaches_the_next_prompt_in_embedded_mode() {
    // The warnings relay must work with no repo-side data home: the log lives under
    // `.vibe/run/flow/` and the guard's warning rides the next prompt's inject.
    let (home, kit, repo) = bare("local-flow-relay");
    install_local(&home, &kit, &repo);
    fs::create_dir_all(repo.join(".vibe/run/flow")).unwrap();
    fs::write(
        repo.join(".vibe/run/flow/state.json"),
        r#"{"flow":"feature","phase":"impl","feature":"demo"}"#,
    )
    .unwrap();
    let (code, out, err) = hook(
        "pre-tool",
        "PreToolUse",
        &repo,
        &home,
        write_tool(&repo, "docs/spec/features/x/tech.md"),
    );
    assert_eq!((code, out.as_str()), (0, ""), "warn-only: {err}");
    assert!(repo.join(".vibe/run/flow/warnings.log").is_file());
    assert!(!repo.join(".agents").exists());
    let (code, out, err) = hook(
        "prompt",
        "UserPromptSubmit",
        &repo,
        &home,
        serde_json::json!({"prompt": "hi"}),
    );
    assert_eq!(code, 0, "{err}");
    let doc: Value = serde_json::from_str(&out).unwrap();
    let text = doc["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(
        text.contains("vibe-warn:") && text.contains("docs/spec/features"),
        "{text}"
    );
    // Drained: the next prompt carries no relay line.
    let (_, out, _) = hook(
        "prompt",
        "UserPromptSubmit",
        &repo,
        &home,
        serde_json::json!({"prompt": "again"}),
    );
    assert!(!out.contains("vibe-warn:"), "{out}");
}

#[test]
fn flow_doctor_reads_the_embedded_data_in_a_bare_repo() {
    let (home, kit, repo) = bare("local-flow-doctor");
    install_local(&home, &kit, &repo);
    fs::create_dir_all(repo.join(".vibe/run/flow")).unwrap();
    fs::write(
        repo.join(".vibe/run/flow/state.json"),
        r#"{"flow":"feature","phase":"impl","feature":"demo"}"#,
    )
    .unwrap();
    let (code, out, err) = vibe(&["flow", "doctor"], b"", &repo, &home.dir);
    assert_eq!(code, 0, "{err}");
    let version = env!("CARGO_PKG_VERSION");
    assert!(
        out.contains(&format!("flow data: embedded (vibe {version})")),
        "{out}"
    );
    for id in ["core.spec", "core.vibe", "machine", "cursor"] {
        assert!(
            !out.lines()
                .any(|l| l.starts_with("warn ") && l.contains(&format!(" {id} "))),
            "{id} warned:\n{out}"
        );
    }
    assert!(
        out.contains("ok   cursor flow cursor valid (feature.impl feature=demo)"),
        "{out}"
    );
    // A corrupt cursor is reported, not hidden.
    fs::write(repo.join(".vibe/run/flow/state.json"), "{not json").unwrap();
    let (_, out, _) = vibe(&["flow", "doctor"], b"", &repo, &home.dir);
    assert!(out.contains("warn cursor "), "{out}");
}

#[test]
fn doctor_local_warns_when_repo_side_flow_data_overrides_the_binarys() {
    let (home, kit, repo) = bare("local-flow-override");
    install_local(&home, &kit, &repo);
    let (_, doc) = doctor_local(&home, &repo);
    assert!(
        !finding_names(&doc).contains(&"flow-data-overrides-embedded".to_string()),
        "{doc}"
    );
    // A complete, working copy left behind by an older install: a warning, not a failure.
    let flow = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../flow");
    let data = repo.join(".agents/skills/vibe");
    for rel in [
        "state-machine.json",
        "content/policy.json",
        "scripts/detect-context.sh",
    ] {
        fs::create_dir_all(data.join(rel).parent().unwrap()).unwrap();
        fs::copy(flow.join(rel), data.join(rel)).unwrap();
    }
    let (code, doc) = doctor_local(&home, &repo);
    assert_eq!(code, 0, "{doc}");
    let finding = doc["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["name"] == "flow-data-overrides-embedded")
        .unwrap_or_else(|| panic!("no override finding: {doc}"));
    assert_eq!(finding["severity"], "warning");
    let message = finding["message"].as_str().unwrap();
    assert!(
        message.contains("repo-side flow data at")
            && message.contains(".agents/skills/vibe")
            && message.contains("overrides the binary's"),
        "{message}"
    );
}

// --- the embedded warnings relay refuses links ---------------------------------------------

const BAIT: &str = "outside-line\n";

/// A bare repo at `feature.impl`, set up by `link`, then a warn-only write and a prompt.
/// Returns the prompt's inject text, the outside directory and the home that owns it.
/// The home is returned because the caller reads `outside` after this returns: dropping
/// it here would reclaim the fixture the assertion is about.
fn relay_through_links(name: &str, link: impl FnOnce(&Path, &Path)) -> (String, PathBuf, Home) {
    let (home, kit, repo) = bare(name);
    install_local(&home, &kit, &repo);
    fs::create_dir_all(repo.join(".vibe/run/flow")).unwrap();
    fs::write(
        repo.join(".vibe/run/flow/state.json"),
        r#"{"flow":"feature","phase":"impl","feature":"demo"}"#,
    )
    .unwrap();
    let outside = home.path("outside");
    fs::create_dir_all(&outside).unwrap();
    link(&repo, &outside);
    let (code, out, err) = hook(
        "pre-tool",
        "PreToolUse",
        &repo,
        &home,
        write_tool(&repo, "docs/spec/features/x/tech.md"),
    );
    assert_eq!((code, out.as_str()), (0, ""), "fails open: {err}");
    let (code, out, err) = hook(
        "prompt",
        "UserPromptSubmit",
        &repo,
        &home,
        serde_json::json!({"prompt": "hi"}),
    );
    assert_eq!(code, 0, "{err}");
    (out, outside, home)
}

#[test]
fn a_symlinked_relay_log_is_neither_written_read_nor_relayed() {
    let (out, outside, _home) = relay_through_links("relay-link-leaf", |repo, outside| {
        let target = outside.join("victim.log");
        fs::write(&target, BAIT).unwrap();
        std::os::unix::fs::symlink(&target, repo.join(".vibe/run/flow/warnings.log")).unwrap();
    });
    assert_eq!(
        fs::read_to_string(outside.join("victim.log")).unwrap(),
        BAIT
    );
    assert!(
        !out.contains("outside-line") && !out.contains("vibe-warn:"),
        "{out}"
    );
}

#[test]
fn a_symlinked_vibe_dir_gets_no_relay_log() {
    let (out, outside, _home) = relay_through_links("relay-link-vibe", |repo, outside| {
        let moved = outside.join("dot-vibe");
        fs::rename(repo.join(".vibe"), &moved).unwrap();
        fs::write(moved.join("run/flow/warnings.log"), BAIT).unwrap();
        std::os::unix::fs::symlink(&moved, repo.join(".vibe")).unwrap();
    });
    assert_eq!(
        fs::read_to_string(outside.join("dot-vibe/run/flow/warnings.log")).unwrap(),
        BAIT
    );
    assert!(
        !out.contains("outside-line") && !out.contains("vibe-warn:"),
        "{out}"
    );
}

#[test]
fn a_symlinked_run_dir_gets_no_relay_log() {
    let (out, outside, _home) = relay_through_links("relay-link-run", |repo, outside| {
        let moved = outside.join("run");
        fs::rename(repo.join(".vibe/run"), &moved).unwrap();
        fs::write(moved.join("flow/warnings.log"), BAIT).unwrap();
        std::os::unix::fs::symlink(&moved, repo.join(".vibe/run")).unwrap();
    });
    assert_eq!(
        fs::read_to_string(outside.join("run/flow/warnings.log")).unwrap(),
        BAIT
    );
    assert!(
        !out.contains("outside-line") && !out.contains("vibe-warn:"),
        "{out}"
    );
}

#[test]
fn a_symlinked_flow_dir_gets_no_relay_log() {
    let (out, outside, _home) = relay_through_links("relay-link-flow", |repo, outside| {
        let moved = outside.join("flow");
        fs::rename(repo.join(".vibe/run/flow"), &moved).unwrap();
        std::os::unix::fs::symlink(&moved, repo.join(".vibe/run/flow")).unwrap();
    });
    assert!(!outside.join("flow/warnings.log").exists());
    assert!(!out.contains("vibe-warn:"), "{out}");
}
