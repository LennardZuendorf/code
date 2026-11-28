#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The per-turn prompt inject and the session-start doctrine (Task 3).
//!
//! Each case reproduces what the Node engine's `hook user-prompt-submit-inject`
//! and `hook session-start-doctrine` printed over the same fixture, with the one
//! deliberate change: the transition commands cite `vibe flow state set`, not
//! `set-state.sh`. The expected lines below were captured from the Node engine
//! (`node flow/engine/cli.mjs hook <name>` over a repo carrying the shipped flow).

mod support;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use support::{paths_for, root, write_cursor};
use vibe_flow::hook::{prompt, session_start};

/// The shipped standing rule, as the Node engine's `user-prompt` channel renders it.
const STYLE: &str = "style: brief technical English · answer first · one idea per sentence · active voice · cut filler and hedging · keep code, paths, commands byte-exact\n";

/// A root with the shipped machine and skill, so orders and doctrine resolve.
fn flow_root(name: &str) -> PathBuf {
    let root = root(name);
    let skill = support::manifest().join("../../flow/SKILL.md");
    for dir in [".agents/flow", ".agents/skills/vibe"] {
        let dir = root.join(dir);
        fs::create_dir_all(&dir).unwrap();
        fs::copy(&skill, dir.join("SKILL.md")).unwrap();
    }
    root
}

fn cursor(root: &Path, state: &str, feature: Option<&str>) {
    let (flow, phase) = vibe_flow::machine::split_target(state);
    let feature = feature.map_or("null".to_string(), |f| format!("\"{f}\""));
    write_cursor(
        root,
        &format!("{{\"flow\":\"{flow}\",\"phase\":\"{phase}\",\"feature\":{feature}}}\n"),
    );
}

fn turn(root: &Path) -> String {
    let out = prompt(&paths_for(root), b"{}");
    assert_eq!(out.code, 0);
    out.stdout
}

fn warn_log(root: &Path) -> PathBuf {
    root.join(".agents/flow/warnings.log")
}

fn git(root: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .unwrap();
    assert!(status.status.success(), "git {args:?}");
}

// -- the prompt ---------------------------------------------------------------

#[test]
fn prompt_no_cursor_is_empty() {
    // Neither a machine nor a cursor: a global install in a repo without flow.
    let root = support::scratch("prompt-none");
    let out = prompt(&paths_for(&root), b"{}");
    assert_eq!(out.code, 0);
    assert!(out.stdout.is_empty(), "{:?}", out.stdout);
    assert!(out.stderr.is_empty(), "{:?}", out.stderr);
    assert!(
        !root.join(".vibe").exists(),
        "a no-op must not create the marker directory"
    );
}

#[test]
fn prompt_flow_without_cursor_reads_as_idle() {
    let root = flow_root("prompt-idle");
    let first = turn(&root);
    assert!(
        first.starts_with("state=idle · transition: vibe flow state set setup.detect | vibe flow state set strategy.brainstorm | vibe flow state set feature.design | vibe flow state set quick.triage\n"),
        "{first}"
    );
    assert!(first.contains("state=idle · no active flow"), "{first}");
    assert!(first.ends_with(STYLE), "{first}");
}

#[test]
fn prompt_unchanged_cursor_level_only() {
    let root = flow_root("prompt-level");
    cursor(&root, "feature.design", Some("auth"));
    let _edge_turn = turn(&root);
    let second = turn(&root);
    assert_eq!(
        second,
        format!(
            "state=feature.design · transition: vibe flow state set feature.plan | vibe flow state set idle\n{STYLE}"
        )
    );
    // Byte-stable: a third quiet turn is identical.
    assert_eq!(turn(&root), second);
}

#[test]
fn prompt_moved_cursor_emits_orders_once() {
    let root = flow_root("prompt-edge");
    cursor(&root, "feature.design", Some("auth"));
    let first = turn(&root);
    let level = "state=feature.design · transition: vibe flow state set feature.plan | vibe flow state set idle\n";
    assert!(first.starts_with(level), "{first}");
    assert!(
        first.contains("write docs/superpowers/specs/*-auth-design.md only"),
        "orders carry the feature: {first}"
    );
    assert!(
        first.contains("delegates: superpowers:brainstorming, code-explorer, code-architect\n"),
        "{first}"
    );
    assert!(first.ends_with(STYLE), "{first}");

    assert!(
        !turn(&root).contains("write docs/superpowers"),
        "orders repeated"
    );

    // The cursor moves: the new state's orders arrive once, and a gated edge
    // renders as its `/flow ... confirm` form.
    cursor(&root, "feature.plan", Some("auth"));
    let moved = turn(&root);
    assert!(
        moved.starts_with("state=feature.plan · transition: /flow feature.impl confirm | vibe flow state set feature.design | vibe flow state set idle\n"),
        "{moved}"
    );
    assert!(moved.contains("writing-plans"), "new orders: {moved}");
    assert!(!turn(&root).contains("writing-plans"), "orders repeated");

    // Same state, different feature is a move too.
    cursor(&root, "feature.plan", Some("billing"));
    assert!(turn(&root).contains("billing"));
}

#[test]
fn prompt_feature_is_part_of_the_edge_key() {
    let root = flow_root("prompt-key");
    cursor(&root, "feature.design", None);
    let _ = turn(&root);
    // A feature-less cursor must match its own recorded key: no re-emit.
    assert!(!turn(&root).contains("skill=vibe"));
}

#[test]
fn prompt_missing_or_corrupt_marker_reads_as_moved() {
    let root = flow_root("prompt-marker");
    cursor(&root, "feature.design", Some("auth"));
    let _ = turn(&root);
    assert!(root.join(".vibe/last-inject").is_file(), "marker recorded");
    fs::write(root.join(".vibe/last-inject"), "").unwrap();
    assert!(turn(&root).contains("skill=vibe"), "empty marker re-emits");
    fs::remove_file(root.join(".vibe/last-inject")).unwrap();
    assert!(turn(&root).contains("skill=vibe"), "absent marker re-emits");
    fs::write(root.join(".vibe/last-inject"), [0xff, 0xfe, b'\n']).unwrap();
    assert!(
        turn(&root).contains("skill=vibe"),
        "corrupt marker re-emits"
    );
}

#[test]
fn prompt_relay_warnings_are_collapsed_capped_and_drained() {
    let root = flow_root("prompt-warn");
    cursor(&root, "feature.design", Some("auth"));
    let _ = turn(&root);
    fs::write(warn_log(&root), "guard: a\nguard: a\nguard: b\n").unwrap();
    let out = turn(&root);
    assert!(
        out.ends_with("vibe-warn: guard: a (x2)\nvibe-warn: guard: b\n"),
        "{out}"
    );
    assert_eq!(fs::read_to_string(warn_log(&root)).unwrap(), "");
    assert!(!turn(&root).contains("vibe-warn"), "drained once");

    let many: String = (1..=12).map(|n| format!("guard: w{n}\n")).collect();
    fs::write(warn_log(&root), many).unwrap();
    let out = turn(&root);
    assert_eq!(out.matches("vibe-warn: ").count(), 11, "{out}");
    assert!(out.contains("vibe-warn: guard: w10\n"));
    assert!(!out.contains("guard: w11"));
    assert!(out.ends_with("vibe-warn: +2 more\n"), "{out}");
}

#[test]
fn prompt_drift_nudge_names_the_vibe_flow_command() {
    let root = flow_root("prompt-drift");
    git(&root, &["init", "-q", "."]);
    cursor(&root, "feature.design", Some("auth"));
    let _ = turn(&root);
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/a.rs"), "x").unwrap();
    let out = turn(&root);
    assert!(
        out.starts_with("vibe-drift: src edits in feature.design — vibe flow state set feature.impl to match your work, or vibe flow state set idle to stop\nstate=feature.design"),
        "{out}"
    );
    assert!(!out.contains("set-state.sh"), "{out}");

    // A building state legitimately churns src: no nudge.
    cursor(&root, "feature.impl", Some("auth"));
    assert!(!turn(&root).contains("vibe-drift"));

    cursor(&root, "quick.triage", None);
    let out = turn(&root);
    assert!(
        out.starts_with("vibe-drift: src edits in quick.triage — vibe flow state set quick.fix, or vibe flow state set idle\n"),
        "{out}"
    );

    cursor(&root, "strategy.spec", None);
    let out = turn(&root);
    assert!(
        out.starts_with("vibe-drift: src/tests edits at strategy.spec — set the cursor to match: vibe flow state set feature.impl or quick.fix (else vibe flow state set idle)\n"),
        "{out}"
    );
}

#[test]
fn prompt_standing_rules_follow_vibe_json() {
    let root = flow_root("prompt-config");
    cursor(&root, "feature.design", Some("auth"));
    fs::write(
        root.join("vibe.json"),
        r#"{"channels":{"user-prompt":{"add":["repo.rule"],"remove":["style.ste100"]}},
            "blocks":{"repo.rule":{"summary":"rule: state is {{state}} for {{feature}}"}}}"#,
    )
    .unwrap();
    let _ = turn(&root);
    let out = turn(&root);
    assert_eq!(
        out,
        "state=feature.design · transition: vibe flow state set feature.plan | vibe flow state set idle\nrule: state is feature.design for auth\n"
    );
}

#[test]
fn prompt_event_channel_renders_only_on_an_event_turn() {
    let root = flow_root("prompt-event");
    cursor(&root, "feature.design", Some("auth"));
    fs::write(
        root.join("vibe.json"),
        r#"{"channels":{"user-prompt.event":{"add":["repo.ev"]}},
            "blocks":{"repo.ev":{"summary":"event: something happened"}}}"#,
    )
    .unwrap();
    let _ = turn(&root);
    assert!(!turn(&root).contains("event: something"));
    fs::write(warn_log(&root), "guard: x\n").unwrap();
    let out = turn(&root);
    assert!(
        out.contains("event: something happened\n") && out.contains("vibe-warn: guard: x\n"),
        "{out}"
    );
}

#[test]
fn prompt_never_blocks_and_survives_junk_stdin() {
    let root = flow_root("prompt-junk");
    cursor(&root, "feature.design", Some("auth"));
    for stdin in [&b""[..], b"not json", b"[1,2]", b"\xff\xfe"] {
        let out = prompt(&paths_for(&root), stdin);
        assert_eq!(out.code, 0);
        assert!(out.stdout.contains("state=feature.design"));
    }
    // A corrupt cursor degrades to idle, never an error.
    support::write_cursor(&root, "{not json");
    let out = prompt(&paths_for(&root), b"{}");
    assert_eq!(out.code, 0);
    assert!(out.stdout.contains("state=idle"), "{}", out.stdout);
}

#[test]
fn prompt_text_never_cites_the_retired_commands() {
    let root = flow_root("prompt-strings");
    for state in [
        "idle",
        "feature.design",
        "feature.plan",
        "quick.fix",
        "setup.apply",
    ] {
        cursor(&root, state, Some("auth"));
        let out = turn(&root);
        assert!(!out.contains("set-state.sh"), "{state}: {out}");
        assert!(!out.contains("cli.mjs"), "{state}: {out}");
    }
}

// -- session start ------------------------------------------------------------

#[test]
fn session_start_emits_doctrine() {
    let root = flow_root("session-doctrine");
    cursor(&root, "feature.plan", Some("auth"));
    let out = session_start(&paths_for(&root), br#"{"source":"startup"}"#);
    assert_eq!(out.code, 0);
    assert!(
        out.stdout.starts_with("vibe flow — working model."),
        "{}",
        out.stdout
    );
    // No live state rides the doctrine (a resumed session replays it stale): the
    // output is exactly the skill's doctrine block, whatever the cursor says.
    assert_eq!(
        out.stdout,
        vibe_flow::doctrine::run(&paths_for(&root)).stdout
    );
    assert!(!out.stdout.contains("state="), "{}", out.stdout);
    assert!(!out.stdout.contains("auth"), "{}", out.stdout);
}

#[test]
fn session_start_appends_the_session_start_channel() {
    let root = flow_root("session-channel");
    fs::write(
        root.join("vibe.json"),
        r#"{"channels":{"session-start":{"add":["repo.evidence"]}},
            "blocks":{"repo.evidence":{"summary":"evidence: run the suite before claiming done"}}}"#,
    )
    .unwrap();
    let out = session_start(&paths_for(&root), br#"{"source":"startup"}"#);
    assert!(
        out.stdout
            .ends_with("\nevidence: run the suite before claiming done\n"),
        "{}",
        out.stdout
    );
    assert!(out.stdout.starts_with("vibe flow — working model."));
    // compact and clear carry the same content as a fresh start.
    for source in ["compact", "clear"] {
        let again = session_start(
            &paths_for(&root),
            format!("{{\"source\":\"{source}\"}}").as_bytes(),
        );
        assert_eq!(again.stdout, out.stdout, "{source}");
    }
}

#[test]
fn session_start_resume_emits_staleness_only() {
    let root = flow_root("session-resume");
    cursor(&root, "feature.plan", Some("auth"));
    fs::write(
        root.join("vibe.json"),
        r#"{"channels":{"session-start":{"add":["repo.evidence"]}},
            "blocks":{"repo.evidence":{"summary":"evidence: run the suite"}}}"#,
    )
    .unwrap();
    let out = session_start(&paths_for(&root), br#"{"source":"resume"}"#);
    assert_eq!(out.code, 0);
    assert_eq!(
        out.stdout,
        "vibe flow: session resumed — the doctrine and rules replayed from the session start may be stale; the per-turn `state=` line is the live cursor.\n"
    );
}

#[test]
fn session_start_without_flow_is_empty() {
    let root = support::scratch("session-none");
    let out = session_start(&paths_for(&root), br#"{"source":"startup"}"#);
    assert_eq!(out.code, 0);
    assert!(out.stdout.is_empty() && out.stderr.is_empty());
    let out = session_start(&paths_for(&root), br#"{"source":"resume"}"#);
    assert!(
        out.stdout.is_empty(),
        "resume in a flow-less repo is silent"
    );
}

#[test]
fn session_start_survives_junk_stdin() {
    let root = flow_root("session-junk");
    for stdin in [&b""[..], b"not json", b"[]"] {
        let out = session_start(&paths_for(&root), stdin);
        assert_eq!(out.code, 0);
        assert!(out.stdout.starts_with("vibe flow — working model."));
    }
}
