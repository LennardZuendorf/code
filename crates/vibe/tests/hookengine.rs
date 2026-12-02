#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(unix)]
//! The host-neutral `vibe hook <event> --host <id>` engine: normalized events and per-host I/O.
mod common;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use common::Home;
use serde_json::Value;
use vibe::hookengine::{Event, Kind, Verdict, merge, parse, render, render_full, run};
use vibe::paths::Harness;

const KINDS: [(Kind, &str); 5] = [
    (Kind::SessionStart, "session-start"),
    (Kind::Prompt, "prompt"),
    (Kind::PreTool, "pre-tool"),
    (Kind::PostTool, "post-tool"),
    (Kind::Stop, "stop"),
];

fn fixture(host: Harness, event: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/hooks")
        .join(host.id())
        .join(format!("{event}.json"));
    fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn json(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap_or_else(|e| {
        panic!("not json ({e}): {}", String::from_utf8_lossy(bytes));
    })
}

const CLAUDE_FAMILY: [Harness; 5] = [
    Harness::Claude,
    Harness::Codex,
    Harness::Droid,
    Harness::Opencode,
    Harness::Omp,
];

// --- parse -----------------------------------------------------------------------------------

#[test]
fn every_host_fixture_parses_into_its_event() {
    for host in Harness::ALL {
        for (kind, name) in KINDS {
            let event = parse(host, kind, &fixture(host, name))
                .unwrap_or_else(|| panic!("{} {name} did not parse", host.id()));
            assert_eq!(event.kind, kind, "{} {name}", host.id());
            assert_eq!(
                event.cwd,
                PathBuf::from("/work/proj"),
                "{} {name}",
                host.id()
            );
            assert!(!event.stop_active, "{} {name}", host.id());
            match kind {
                Kind::Prompt => assert_eq!(event.prompt.as_deref(), Some("hello"), "{}", host.id()),
                Kind::PreTool | Kind::PostTool => {
                    assert!(event.tool.is_some(), "{} {name}", host.id());
                }
                _ => {}
            }
        }
    }
}

#[test]
fn tool_names_and_paths_are_normalized_to_the_claude_vocabulary() {
    let pre = |h| parse(h, Kind::PreTool, &fixture(h, "pre-tool")).unwrap();
    let want = "/work/proj/src/a.rs";
    for (host, tool) in [
        (Harness::Claude, "Edit"),
        (Harness::Droid, "Write"),
        (Harness::Opencode, "Edit"),
        (Harness::Omp, "Write"),
        (Harness::Hermes, "Write"),
    ] {
        let event = pre(host);
        assert_eq!(event.tool.as_deref(), Some(tool), "{}", host.id());
        assert_eq!(
            event.tool_input.get("file_path").and_then(Value::as_str),
            Some(want),
            "{}",
            host.id()
        );
    }
    assert_eq!(pre(Harness::Codex).tool.as_deref(), Some("Bash"));
    assert_eq!(
        parse(
            Harness::Hermes,
            Kind::PostTool,
            &fixture(Harness::Hermes, "post-tool")
        )
        .unwrap()
        .tool
        .as_deref(),
        Some("Bash")
    );
}

fn ts_event(host: Harness, tool: &str, input: &str) -> Event {
    let raw = format!(
        r#"{{"hook_event_name":"PreToolUse","cwd":"/w","tool_name":"{tool}","tool_input":{input}}}"#
    );
    parse(host, Kind::PreTool, raw.as_bytes()).unwrap()
}

fn file_of(e: &Event) -> Option<&str> {
    e.tool_input.get("file_path").and_then(Value::as_str)
}

#[test]
fn opencode_v2_tools_map_to_claudes_names_and_file_path() {
    // Verified against opencode 2.4.1: `shell {command}`, `write {path,content}`,
    // `edit {path,oldString,newString}`.
    let shell = ts_event(Harness::Opencode, "shell", r#"{"command":"ls"}"#);
    assert_eq!(shell.tool.as_deref(), Some("Bash"));
    assert_eq!(shell.tool_input["command"], "ls");
    let write = ts_event(
        Harness::Opencode,
        "write",
        r#"{"path":"/w/a.rs","content":"x"}"#,
    );
    assert_eq!(write.tool.as_deref(), Some("Write"));
    assert_eq!(file_of(&write), Some("/w/a.rs"));
    let edit = ts_event(
        Harness::Opencode,
        "edit",
        r#"{"path":"/w/a.rs","oldString":"a","newString":"b"}"#,
    );
    assert_eq!(edit.tool.as_deref(), Some("Edit"));
    assert_eq!(file_of(&edit), Some("/w/a.rs"));
}

#[test]
fn patch_tools_without_a_file_path_expose_the_first_patched_file() {
    let patch = "*** Begin Patch\n*** Update File: docs/spec/lessons.md\n@@\n-a\n+b\n*** Add File: other.md\n*** End Patch";
    for (host, tool, key) in [
        (Harness::Opencode, "apply_patch", "patchText"),
        (Harness::Omp, "apply_patch", "input"),
        (Harness::Omp, "edit", "input"),
    ] {
        let input = serde_json::json!({ key: patch }).to_string();
        let e = ts_event(host, tool, &input);
        assert_eq!(e.tool.as_deref(), Some("Edit"), "{tool}");
        assert_eq!(
            file_of(&e),
            Some("docs/spec/lessons.md"),
            "{} {tool}",
            host.id()
        );
    }
    // OMP hashline sections: `[PATH#TAG]`.
    let e = ts_event(
        Harness::Omp,
        "edit",
        &serde_json::json!({"input": "[src/x.rs#1A2B]\nPUT 4.=4:\n+x"}).to_string(),
    );
    assert_eq!(file_of(&e), Some("src/x.rs"));
    // OMP also hands a derived `paths` list (policy view); a plain `path` wins.
    let e = ts_event(
        Harness::Omp,
        "edit",
        r#"{"paths":["/w/a.rs","/w/b.rs"],"input":"x"}"#,
    );
    assert_eq!(file_of(&e), Some("/w/a.rs"));
    let e = ts_event(
        Harness::Omp,
        "edit",
        r#"{"path":"/w/p.rs","input":"[q.rs#AAAA]"}"#,
    );
    assert_eq!(file_of(&e), Some("/w/p.rs"));
    // Text with no recognizable header stays without a path.
    assert_eq!(
        file_of(&ts_event(Harness::Omp, "edit", r#"{"input":"nothing"}"#)),
        None
    );
}

#[test]
fn droid_reports_its_own_tool_names_and_they_map_to_claudes() {
    // Droid's hook input always carries `Execute` and `Create` (see its hooks reference).
    let tool = |name: &str| {
        let raw = format!(
            r#"{{"hook_event_name":"PreToolUse","cwd":"/w","tool_name":"{name}","tool_input":{{"file_path":"/w/a.rs"}}}}"#
        );
        parse(Harness::Droid, Kind::PreTool, raw.as_bytes())
            .unwrap()
            .tool
    };
    assert_eq!(tool("Execute").as_deref(), Some("Bash"));
    assert_eq!(tool("Create").as_deref(), Some("Write"));
    // Names Droid shares with Claude, and ones with no Claude equivalent, pass through.
    assert_eq!(tool("Edit").as_deref(), Some("Edit"));
    assert_eq!(tool("ApplyPatch").as_deref(), Some("ApplyPatch"));
}

#[test]
fn stop_active_reads_a_bool_or_the_string_true() {
    for raw in [
        r#"{"hook_event_name":"Stop","cwd":"/w","stop_hook_active":true}"#,
        r#"{"hook_event_name":"Stop","cwd":"/w","stop_hook_active":"true"}"#,
    ] {
        let event = parse(Harness::Claude, Kind::Stop, raw.as_bytes()).unwrap();
        assert!(event.stop_active, "{raw}");
    }
}

#[test]
fn bad_stdin_parses_to_none_for_every_host_and_kind() {
    let foreign = |host: Harness, name: &str| {
        // The payload of a host with the other vocabulary.
        let other = if host == Harness::Hermes {
            Harness::Claude
        } else {
            Harness::Hermes
        };
        fixture(other, name)
    };
    for host in Harness::ALL {
        for (kind, name) in KINDS {
            for bad in [&b""[..], b"   \n", b"not json", b"[]", b"\"x\"", b"null"] {
                assert!(
                    parse(host, kind, bad).is_none(),
                    "{} {name} {}",
                    host.id(),
                    String::from_utf8_lossy(bad)
                );
            }
            assert!(
                parse(host, kind, &foreign(host, name)).is_none(),
                "{} {name} foreign payload",
                host.id()
            );
        }
    }
}

#[test]
fn a_payload_for_the_wrong_event_is_none() {
    let stop = fixture(Harness::Claude, "stop");
    assert!(parse(Harness::Claude, Kind::PreTool, &stop).is_none());
}

#[test]
fn hook_bad_stdin_is_silent_pass() {
    for host in Harness::ALL {
        for (kind, _) in KINDS {
            for bad in [&b""[..], b"not json", b"[]"] {
                assert_eq!(run(host, kind, bad), (0, Vec::new()), "{}", host.id());
            }
            let foreign = fixture(
                if host == Harness::Hermes {
                    Harness::Claude
                } else {
                    Harness::Hermes
                },
                "pre-tool",
            );
            assert_eq!(run(host, kind, &foreign), (0, Vec::new()), "{}", host.id());
        }
    }
}

// --- render ----------------------------------------------------------------------------------

#[test]
fn claude_family_pre_tool_block_exits_2_with_the_reason() {
    for host in [Harness::Claude, Harness::Codex, Harness::Droid] {
        let (code, out) = render(host, Kind::PreTool, &Verdict::Block("no edits here".into()));
        assert_eq!(code, 2, "{}", host.id());
        let doc = json(&out);
        assert_eq!(doc["decision"], "block", "{}", host.id());
        assert_eq!(doc["reason"], "no edits here", "{}", host.id());
        let full = render_full(
            host,
            Kind::PreTool,
            &Verdict::Block("no edits here".into()),
            None,
        );
        assert_eq!(full.code, 2);
        assert_eq!(String::from_utf8_lossy(&full.stderr), "no edits here\n");
    }
}

#[test]
fn claude_family_context_uses_additional_context() {
    for host in CLAUDE_FAMILY {
        for (kind, event_name) in [
            (Kind::SessionStart, "SessionStart"),
            (Kind::Prompt, "UserPromptSubmit"),
            (Kind::PreTool, "PreToolUse"),
            (Kind::PostTool, "PostToolUse"),
        ] {
            let (code, out) = render(host, kind, &Verdict::Context("ctx".into()));
            assert_eq!(code, 0);
            let doc = json(&out);
            assert_eq!(
                doc["hookSpecificOutput"]["additionalContext"],
                "ctx",
                "{} {event_name}",
                host.id()
            );
            assert_eq!(doc["hookSpecificOutput"]["hookEventName"], event_name);
        }
        // Stop has no additionalContext; the text reaches the user instead.
        let (code, out) = render(host, Kind::Stop, &Verdict::Context("ctx".into()));
        assert_eq!(code, 0);
        assert_eq!(json(&out)["systemMessage"], "ctx");
    }
}

#[test]
fn pass_renders_nothing_for_every_host() {
    for host in Harness::ALL {
        for (kind, _) in KINDS {
            assert_eq!(render(host, kind, &Verdict::Pass), (0, Vec::new()));
        }
    }
}

#[test]
fn hermes_block_and_context_use_its_own_keys() {
    // pre_tool_call: stdout block JSON plus exit 2 (Hermes: exit 2 blocks pre_tool_call only).
    let full = render_full(
        Harness::Hermes,
        Kind::PreTool,
        &Verdict::Block("stop".into()),
        None,
    );
    assert_eq!(full.code, 2);
    let doc = json(&full.stdout);
    assert_eq!(doc["decision"], "block");
    assert_eq!(doc["reason"], "stop");
    assert_eq!(String::from_utf8_lossy(&full.stderr), "stop\n");
    // pre_verify: `decision: block` means "keep going"; every other exit stays 0.
    let (code, out) = render(Harness::Hermes, Kind::Stop, &Verdict::Block("go on".into()));
    assert_eq!(code, 0);
    assert_eq!(
        json(&out),
        serde_json::json!({"decision": "block", "reason": "go on"})
    );
    // pre_llm_call: only context. A block there would veto the user's whole turn.
    for kind in [Kind::Prompt, Kind::SessionStart] {
        let (code, out) = render(Harness::Hermes, kind, &Verdict::Context("ctx".into()));
        assert_eq!(code, 0);
        assert_eq!(json(&out), serde_json::json!({"context": "ctx"}));
        assert_eq!(
            render(Harness::Hermes, kind, &Verdict::Block("no".into())),
            (0, Vec::new()),
            "a block must never veto a turn"
        );
    }
    // Tool and stop events have no model-context channel in Hermes.
    for kind in [Kind::PreTool, Kind::PostTool, Kind::Stop] {
        assert_eq!(
            render(Harness::Hermes, kind, &Verdict::Context("ctx".into())),
            (0, Vec::new()),
            "{kind:?}"
        );
    }
}

#[test]
fn a_session_notice_rides_along_as_system_message() {
    let full = render_full(
        Harness::Claude,
        Kind::SessionStart,
        &Verdict::Pass,
        Some("note"),
    );
    assert_eq!(full.code, 0);
    assert_eq!(
        json(&full.stdout),
        serde_json::json!({"systemMessage": "note"})
    );
    let full = render_full(
        Harness::Claude,
        Kind::SessionStart,
        &Verdict::Context("ctx".into()),
        Some("note"),
    );
    let doc = json(&full.stdout);
    assert_eq!(doc["systemMessage"], "note");
    assert_eq!(doc["hookSpecificOutput"]["additionalContext"], "ctx");
}

#[test]
fn merge_lets_any_block_win_and_joins_context() {
    assert_eq!(merge([Verdict::Pass, Verdict::Pass]), Verdict::Pass);
    assert_eq!(
        merge([
            Verdict::Context("a".into()),
            Verdict::Pass,
            Verdict::Context("b".into())
        ]),
        Verdict::Context("a\n\nb".into())
    );
    assert_eq!(
        merge([
            Verdict::Context("a".into()),
            Verdict::Block("first".into()),
            Verdict::Block("second".into())
        ]),
        Verdict::Block("first".into())
    );
}

#[test]
fn event_is_a_plain_value() {
    let e = Event {
        kind: Kind::Stop,
        cwd: PathBuf::from("/w"),
        tool: None,
        tool_input: Value::Null,
        prompt: None,
        stop_active: true,
        first_turn: false,
    };
    assert_eq!(e.clone(), e);
}

// --- run, end to end through the owners ------------------------------------------------------

/// A project whose flow policy blocks direct writes to the cursor.
fn project(name: &str) -> (Home, PathBuf) {
    let home = Home::new(name);
    let proj = home.path("proj");
    let skill = proj.join(".agents/skills/vibe");
    fs::create_dir_all(skill.join("scripts")).unwrap();
    fs::create_dir_all(skill.join("content")).unwrap();
    fs::create_dir_all(proj.join(".vibe")).unwrap();
    fs::write(skill.join("scripts/detect-context.sh"), "#!/bin/sh\n").unwrap();
    let policy = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../flow/content/policy.json");
    fs::copy(&policy, skill.join("content/policy.json")).unwrap();
    (home, proj)
}

fn pre_tool_payload(cwd: &Path, file: &str) -> Vec<u8> {
    serde_json::json!({
        "hook_event_name": "PreToolUse",
        "cwd": cwd,
        "tool_name": "Write",
        "tool_input": {"file_path": file, "content": "x"},
    })
    .to_string()
    .into_bytes()
}

#[test]
fn flow_guard_block_reaches_the_host_output() {
    let (_home, proj) = project("engine-pre-block");
    let state = proj.join(".agents/skills/vibe/state.json");
    let payload = pre_tool_payload(&proj, &state.to_string_lossy());
    let full = vibe::hookengine::run_full(Harness::Claude, Kind::PreTool, &payload);
    assert_eq!(full.code, 2, "{}", String::from_utf8_lossy(&full.stderr));
    assert!(String::from_utf8_lossy(&full.stderr).contains("BLOCKED"));
    assert_eq!(json(&full.stdout)["decision"], "block");
    let (code, out) = run(Harness::Claude, Kind::PreTool, &payload);
    assert_eq!(code, 2);
    assert_eq!(json(&out)["decision"], "block");
    // The same decision, spoken in Hermes (stdout JSON plus exit 2).
    let hermes = serde_json::json!({
        "hook_event_name": "pre_tool_call",
        "cwd": &proj,
        "tool_name": "write_file",
        "tool_input": {"path": state, "content": "x"},
    })
    .to_string();
    let (code, out) = run(Harness::Hermes, Kind::PreTool, hermes.as_bytes());
    assert_eq!(code, 2);
    assert_eq!(json(&out)["decision"], "block");
}

#[test]
fn an_allowed_write_passes_silently() {
    let (_home, proj) = project("engine-pre-allow");
    let payload = pre_tool_payload(&proj, &proj.join("README.md").to_string_lossy());
    assert_eq!(
        run(Harness::Claude, Kind::PreTool, &payload),
        (0, Vec::new())
    );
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

fn stop_payload(cwd: &Path, active: bool) -> Vec<u8> {
    serde_json::json!({
        "hook_event_name": "Stop",
        "cwd": cwd,
        "stop_hook_active": active,
    })
    .to_string()
    .into_bytes()
}

#[test]
fn stop_blocks_once_and_never_twice() {
    let (_home, proj) = project("engine-stop");
    git(&proj, &["init", "-q"]);
    let cursor = proj.join(".vibe/run/flow");
    fs::create_dir_all(&cursor).unwrap();
    fs::write(
        cursor.join("state.json"),
        r#"{"flow":"feature","phase":"verify","feature":"demo"}"#,
    )
    .unwrap();
    fs::create_dir_all(proj.join("src")).unwrap();
    fs::write(proj.join("src/a.rs"), "fn main() {}\n").unwrap();
    let first = run(Harness::Claude, Kind::Stop, &stop_payload(&proj, false));
    assert_eq!(first.0, 2, "{}", String::from_utf8_lossy(&first.1));
    assert_eq!(json(&first.1)["decision"], "block");
    let again = run(Harness::Claude, Kind::Stop, &stop_payload(&proj, true));
    assert_eq!(again, (0, Vec::new()));
    // Hermes: `pre_verify` carries the nudge count in `extra.attempt`; the first call (0)
    // blocks, the re-fire after a nudge (1) never does.
    let hermes = |attempt: u32| {
        serde_json::json!({
            "hook_event_name": "pre_verify", "cwd": &proj,
            "extra": {"attempt": attempt, "coding": true, "changed_paths": ["src/a.rs"]},
        })
        .to_string()
    };
    let first = run(Harness::Hermes, Kind::Stop, hermes(0).as_bytes());
    assert_eq!(first.0, 0, "{}", String::from_utf8_lossy(&first.1));
    assert_eq!(json(&first.1)["decision"], "block");
    assert_eq!(
        run(Harness::Hermes, Kind::Stop, hermes(1).as_bytes()),
        (0, Vec::new())
    );
}

// --- the binary ------------------------------------------------------------------------------

/// The regression this guards: a hook that decides to exit without reading
/// stdin closes the pipe, and `.write_all(...).unwrap()` then panicked with
/// `BrokenPipe` — a 1-in-2 flake on the ubuntu 1.88 leg that reddened CI for
/// changes touching no hook at all.
///
/// The child is reaped *before* the write so the reproduction is deterministic:
/// its read end is closed by the time we hand over the payload. Against the old
/// `.unwrap()` this panics every run; against `common::write_stdin` it exits 0.
#[test]
fn a_child_that_exits_without_reading_stdin_does_not_panic() {
    let mut child = Command::new("/bin/sh")
        .arg("-c")
        .arg("exit 0")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let sink = child.stdin.take();
    let status = child.wait().unwrap();
    // Bigger than any pipe buffer, straight into a reader that is already gone.
    common::write_stdin(sink, &vec![b'x'; 1 << 20]);
    assert!(status.success(), "the child should exit 0");
}

fn vibe_hook(args: &[&str], stdin: &[u8], cwd: &Path, home: &Path) -> (i32, Vec<u8>, String) {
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
        out.stdout,
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn cli_pre_tool_block_exits_2_with_stderr_reason() {
    let (home, proj) = project("engine-cli-block");
    let state = proj.join(".agents/skills/vibe/state.json");
    let payload = pre_tool_payload(&proj, &state.to_string_lossy());
    let (code, out, err) = vibe_hook(
        &["hook", "pre-tool", "--host", "claude"],
        &payload,
        &proj,
        &home.dir,
    );
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("BLOCKED"), "{err}");
    assert_eq!(json(&out)["decision"], "block");
}

#[test]
fn cli_bad_input_never_blocks() {
    let home = Home::new("engine-cli-bad");
    for event in ["session-start", "prompt", "pre-tool", "post-tool", "stop"] {
        for stdin in [&b""[..], b"not json"] {
            let (code, out, err) = vibe_hook(
                &["hook", event, "--host", "claude"],
                stdin,
                &home.dir,
                &home.dir,
            );
            assert_eq!(code, 0, "{event}: {err}");
            assert!(out.is_empty(), "{event}: {}", String::from_utf8_lossy(&out));
        }
    }
}

#[test]
fn cli_usage_errors_exit_1_not_2() {
    let home = Home::new("engine-cli-usage");
    for args in [
        &["hook", "pre-tool"][..],
        &["hook", "pre-tool", "--host", "nope"],
        &["hook", "bogus", "--host", "claude"],
    ] {
        let (code, out, _) = vibe_hook(args, b"{}", &home.dir, &home.dir);
        assert_eq!(code, 1, "{args:?}");
        assert!(out.is_empty());
    }
}

#[test]
fn cli_session_start_with_host_is_silent_without_a_store_or_spec() {
    let home = Home::new("engine-cli-session");
    let payload = fixture(Harness::Claude, "session-start");
    let (code, out, err) = vibe_hook(
        &["hook", "session-start", "--host", "claude"],
        &payload,
        &home.dir,
        &home.dir,
    );
    assert_eq!(code, 0, "{err}");
    assert!(out.is_empty(), "{}", String::from_utf8_lossy(&out));
}

fn with_spec_root(proj: &Path) {
    fs::create_dir_all(proj.join("docs/spec")).unwrap();
    fs::write(proj.join("docs/spec/product.md"), "# Product\n").unwrap();
}

#[test]
fn cli_pre_tool_spec_guard_blocks_before_the_flow_guard_runs() {
    let (home, proj) = project("engine-cli-spec-block");
    with_spec_root(&proj);
    let transcript = home.path("transcript.jsonl");
    fs::write(&transcript, "").unwrap();
    let payload = serde_json::json!({
        "hook_event_name": "PreToolUse",
        "cwd": &proj,
        "transcript_path": transcript,
        "tool_name": "Write",
        "tool_input": {"file_path": proj.join("docs/spec/product.md"), "content": "x"},
    })
    .to_string();
    let (code, out, err) = vibe_hook(
        &["hook", "pre-tool", "--host", "claude"],
        payload.as_bytes(),
        &proj,
        &home.dir,
    );
    assert_eq!(code, 2, "{err}");
    assert!(err.contains("blocked: invoke Skill(spec)"), "{err}");
    assert_eq!(json(&out)["decision"], "block");
    // The same decision for Hermes: stdout JSON plus exit 2.
    let hermes = serde_json::json!({
        "hook_event_name": "pre_tool_call",
        "cwd": &proj,
        "transcript_path": transcript,
        "tool_name": "write_file",
        "tool_input": {"path": proj.join("docs/spec/product.md"), "content": "x"},
    })
    .to_string();
    let (code, out, _) = vibe_hook(
        &["hook", "pre-tool", "--host", "hermes"],
        hermes.as_bytes(),
        &proj,
        &home.dir,
    );
    assert_eq!(code, 2);
    assert_eq!(json(&out)["decision"], "block");
}

#[test]
fn cli_session_start_injects_the_spec_router_in_a_spec_project() {
    let (home, proj) = project("engine-cli-session-spec");
    with_spec_root(&proj);
    let payload = serde_json::json!({
        "hook_event_name": "SessionStart", "cwd": &proj, "source": "startup",
    })
    .to_string();
    let (code, out, err) = vibe_hook(
        &["hook", "session-start", "--host", "claude"],
        payload.as_bytes(),
        &proj,
        &home.dir,
    );
    assert_eq!(code, 0, "{err}");
    let doc = json(&out);
    let text = doc["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap();
    assert!(text.contains("EXTREMELY_IMPORTANT"), "{text}");
    assert_eq!(doc["hookSpecificOutput"]["hookEventName"], "SessionStart");
    // Hermes: the first turn's prompt hook carries the router (the session-start hook of
    // Hermes carries the store's instructions, in its own hook so neither is spilled).
    let hermes = serde_json::json!({
        "hook_event_name": "pre_llm_call", "cwd": &proj,
        "extra": {"is_first_turn": true, "user_message": "hi"},
    })
    .to_string();
    let (_, out, _) = vibe_hook(
        &["hook", "prompt", "--host", "hermes"],
        hermes.as_bytes(),
        &proj,
        &home.dir,
    );
    assert!(
        json(&out)["context"]
            .as_str()
            .unwrap()
            .contains("EXTREMELY_IMPORTANT")
    );
    let later = hermes.replace("true", "false");
    let (_, out, _) = vibe_hook(
        &["hook", "prompt", "--host", "hermes"],
        later.as_bytes(),
        &proj,
        &home.dir,
    );
    assert!(
        !String::from_utf8_lossy(&out).contains("EXTREMELY_IMPORTANT"),
        "{}",
        String::from_utf8_lossy(&out)
    );
}

// --- the flow's context hooks (prompt, session-start) -----------------------------------------

/// A project that carries the shipped machine and skill, with the cursor at `state`.
fn flow_project(name: &str, state: (&str, &str, &str)) -> (Home, PathBuf) {
    let (home, proj) = project(name);
    let skill = proj.join(".agents/skills/vibe");
    let flow = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../flow");
    fs::copy(
        flow.join("state-machine.json"),
        skill.join("state-machine.json"),
    )
    .unwrap();
    fs::copy(flow.join("SKILL.md"), skill.join("SKILL.md")).unwrap();
    let run = proj.join(".vibe/run/flow");
    fs::create_dir_all(&run).unwrap();
    let (flow_key, phase, feature) = state;
    fs::write(
        run.join("state.json"),
        format!("{{\"flow\":\"{flow_key}\",\"phase\":\"{phase}\",\"feature\":\"{feature}\"}}\n"),
    )
    .unwrap();
    (home, proj)
}

fn context_payload(cwd: &Path, event: &str, source: Option<&str>) -> Vec<u8> {
    let mut doc = serde_json::json!({"hook_event_name": event, "cwd": cwd, "session_id": "s1"});
    if let Some(source) = source {
        doc["source"] = Value::String(source.to_string());
    }
    doc.to_string().into_bytes()
}

fn additional_context(out: &[u8]) -> String {
    json(out)["hookSpecificOutput"]["additionalContext"]
        .as_str()
        .unwrap_or_else(|| panic!("no additionalContext: {}", String::from_utf8_lossy(out)))
        .to_string()
}

// Reconciliation Task 2 / steps 4–5: the shipped binary, without Node or source adapters.
#[test]
fn cli_post_tool_still_validates_spec_edits() {
    let (home, proj) = project("engine-cli-post-validate");
    with_spec_root(&proj);
    fs::write(proj.join("docs/spec/broken.md"), "# Missing frontmatter\n").unwrap();
    for tool in ["Edit", "Write", "MultiEdit"] {
        let payload = serde_json::json!({"hook_event_name":"PostToolUse", "cwd":proj,
            "tool_name":tool, "tool_input":{"file_path":proj.join("docs/spec/broken.md")}});
        let (code, out, err) = vibe_hook(
            &["hook", "post-tool", "--host", "claude"],
            payload.to_string().as_bytes(),
            &proj,
            &home.dir,
        );
        assert_eq!(code, 0, "{err}");
        let context = additional_context(&out);
        assert!(context.contains("broken.md"), "{context}\n{err}");
        assert!(!context.contains("delegate returned"), "{context}");
    }
}

#[test]
fn cli_claude_foreground_delegate_return_carries_only_the_acceptance_context() {
    let home = Home::new("engine-cli-return");
    let proj = home.path("repo");
    fs::create_dir_all(proj.join(".vibe/run/flow")).unwrap();
    fs::write(
        proj.join(".vibe/run/flow/state.json"),
        r#"{"flow":"feature","phase":"impl","feature":"demo"}"#,
    )
    .unwrap();
    for tool in ["Agent", "Task"] {
        let payload = serde_json::json!({
            "hook_event_name":"PostToolUse", "cwd":proj, "tool_name":tool,
            "tool_input":{"prompt":"PRIVATE PROMPT"},
            "tool_response":{"status":"completed","content":"PRIVATE RESPONSE"}
        });
        let (code, out, err) = vibe_hook(
            &["hook", "post-tool", "--host", "claude"],
            payload.to_string().as_bytes(),
            &proj,
            &home.dir,
        );
        assert_eq!(code, 0, "{err}");
        assert_eq!(
            json(&out),
            serde_json::json!({"hookSpecificOutput":{
                "hookEventName":"PostToolUse",
                "additionalContext":"[vibe · delegate returned] feature.impl · artifact src/**, tests/**\naccept met → run the transition · gap → re-dispatch with the finding · 3 gaps in one state → ask the human"
            }})
        );
        assert!(err.is_empty(), "{err}");
        for extra in [
            serde_json::json!({"agent_id":"nested"}),
            serde_json::json!({"agent_id":""}),
            serde_json::json!({"tool_response":{"status":"async_launched"}}),
            serde_json::json!({"tool_response":{"status":"unknown"}}),
            serde_json::json!({"tool_response":"completed"}),
            serde_json::json!({"tool_response":null}),
            serde_json::json!({"tool_response":{}}),
            serde_json::json!({"tool_response":[]}),
            serde_json::json!({"tool_input":{"run_in_background":true}}),
        ] {
            let mut bad = payload.clone();
            for (key, value) in extra.as_object().unwrap() {
                bad[key] = value.clone();
            }
            let (code, out, err) = vibe_hook(
                &["hook", "post-tool", "--host", "claude"],
                bad.to_string().as_bytes(),
                &proj,
                &home.dir,
            );
            assert_eq!(
                (code, out.as_slice(), err.as_str()),
                (0, b"".as_slice(), ""),
                "{bad}"
            );
        }
        // A null agent id is the root, not a nested delegate.
        let mut null_actor = payload.clone();
        null_actor["agent_id"] = Value::Null;
        let (_, out, _) = vibe_hook(
            &["hook", "post-tool", "--host", "claude"],
            null_actor.to_string().as_bytes(),
            &proj,
            &home.dir,
        );
        assert!(additional_context(&out).contains("delegate returned"));
        for host in ["codex", "droid", "opencode", "omp"] {
            let (code, out, _) = vibe_hook(
                &["hook", "post-tool", "--host", host],
                payload.to_string().as_bytes(),
                &proj,
                &home.dir,
            );
            assert_eq!((code, out), (0, Vec::new()), "{host}");
        }
    }
    let payload = serde_json::json!({"hook_event_name":"PostToolUse","cwd":proj,
        "tool_name":"Agent","tool_response":{"status":"completed"}});
    for cursor in [
        r#"{"flow":"idle","phase":"idle","feature":null}"#,
        r#"{"flow":"feature","phase":"unknown","feature":"demo"}"#,
        "not json",
    ] {
        fs::write(proj.join(".vibe/run/flow/state.json"), cursor).unwrap();
        let (code, out, _) = vibe_hook(
            &["hook", "post-tool", "--host", "claude"],
            payload.to_string().as_bytes(),
            &proj,
            &home.dir,
        );
        assert_eq!((code, out), (0, Vec::new()), "{cursor}");
    }
    fs::remove_file(proj.join(".vibe/run/flow/state.json")).unwrap();
    let (code, out, _) = vibe_hook(
        &["hook", "post-tool", "--host", "claude"],
        payload.to_string().as_bytes(),
        &proj,
        &home.dir,
    );
    assert_eq!((code, out), (0, Vec::new()));
}

#[test]
fn cli_delegate_return_sanitizes_the_cursor_feature() {
    let home = Home::new("engine-cli-return-feature");
    let proj = home.path("repo");
    fs::create_dir_all(proj.join(".vibe/run/flow")).unwrap();
    for feature in [
        "demo",
        "injected\nline",
        "a\"b",
        "a\\b",
        &"x".repeat(65),
        &"💡".repeat(33),
    ] {
        fs::write(
            proj.join(".vibe/run/flow/state.json"),
            serde_json::json!({"flow":"feature","phase":"design","feature":feature}).to_string(),
        )
        .unwrap();
        let payload = serde_json::json!({"hook_event_name":"PostToolUse","cwd":proj,
            "tool_name":"Task","tool_response":{"status":"completed","text":"NEVER ECHO"}});
        let (code, out, err) = vibe_hook(
            &["hook", "post-tool", "--host", "claude"],
            payload.to_string().as_bytes(),
            &proj,
            &home.dir,
        );
        assert_eq!(code, 0, "{err}");
        let text = additional_context(&out);
        let expected = if feature == "demo" {
            "-demo-design.md"
        } else {
            "-<feature>-design.md"
        };
        assert!(text.contains(expected), "{text}");
        assert!(!text.contains("NEVER ECHO"), "{text}");
    }
}

#[test]
fn cli_actor_metadata_reaches_the_flow_guard_only_on_claude() {
    let home = Home::new("engine-cli-actor");
    let proj = home.path("repo");
    fs::create_dir_all(proj.join(".vibe/run/flow")).unwrap();
    fs::write(
        proj.join(".vibe/run/flow/state.json"),
        r#"{"flow":"feature","phase":"impl","feature":"demo"}"#,
    )
    .unwrap();
    for (actor, warned) in [
        (None, true),
        (Some(Value::Null), true),
        (Some(serde_json::json!("delegate")), false),
        (Some(serde_json::json!("")), false),
    ] {
        let mut payload = serde_json::json!({"hook_event_name":"PreToolUse","cwd":proj,
            "tool_name":"Write","tool_input":{"file_path":"src/a.rs"}});
        if let Some(actor) = actor {
            payload["agent_id"] = actor;
        }
        let (code, out, err) = vibe_hook(
            &["hook", "pre-tool", "--host", "claude"],
            payload.to_string().as_bytes(),
            &proj,
            &home.dir,
        );
        assert_eq!((code, out), (0, Vec::new()));
        assert_eq!(
            err.contains("if you are the root"),
            warned,
            "{payload}\n{err}"
        );
    }
    for host in ["codex", "droid", "opencode", "omp", "hermes"] {
        let payload = if host == "hermes" {
            serde_json::json!({"hook_event_name":"pre_tool_call","cwd":proj,
                "tool_name":"write_file","tool_input":{"path":"src/a.rs"}})
        } else {
            serde_json::json!({"hook_event_name":"PreToolUse","cwd":proj,
                "tool_name":if host == "droid" {"Create"} else {"Write"},
                "tool_input":{"file_path":"src/a.rs"}})
        };
        let (code, out, err) = vibe_hook(
            &["hook", "pre-tool", "--host", host],
            payload.to_string().as_bytes(),
            &proj,
            &home.dir,
        );
        assert_eq!((code, out), (0, Vec::new()));
        assert!(!err.contains("if you are the root"), "{host}: {err}");
    }
}

#[test]
fn cli_bundled_conduct_summary_rides_only_dispatch_edges_and_preserves_level_bytes() {
    let home = Home::new("engine-cli-conduct");
    let proj = home.path("repo");
    fs::create_dir_all(proj.join(".vibe/run/flow")).unwrap();
    let canonical = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../flow/content/blocks/flow/conduct.md"),
    )
    .unwrap();
    let summary = canonical
        .split("<!-- vibe:summary -->\n")
        .nth(1)
        .unwrap()
        .split("\n<!-- /vibe:summary -->")
        .next()
        .unwrap();
    for (flow, phase, want) in [
        ("feature", "impl", true),
        ("quick", "fix", false),
        ("idle", "idle", false),
        ("setup", "apply", false),
        ("setup", "detect", false),
        ("strategy", "spec", true),
    ] {
        fs::write(
            proj.join(".vibe/run/flow/state.json"),
            serde_json::json!({"flow":flow,"phase":phase,"feature":"demo"}).to_string(),
        )
        .unwrap();
        let payload = context_payload(&proj, "UserPromptSubmit", None);
        let (_, out, _) = vibe_hook(
            &["hook", "prompt", "--host", "claude"],
            &payload,
            &proj,
            &home.dir,
        );
        let first = additional_context(&out);
        assert_eq!(first.matches(summary).count(), usize::from(want), "{first}");
        let (_, out, _) = vibe_hook(
            &["hook", "prompt", "--host", "claude"],
            &payload,
            &proj,
            &home.dir,
        );
        let second = additional_context(&out);
        assert!(!second.contains(summary), "{second}");
        assert_eq!(first.lines().next(), second.lines().next());
        if flow == "feature" {
            assert_eq!(
                first.lines().next().unwrap(),
                "state=feature.impl · transition: vibe flow state set feature.verify | vibe flow state set idle"
            );
        }
    }
}

#[test]
fn cli_prompt_injects_the_level_line_then_the_orders_once() {
    let (home, proj) = flow_project("engine-cli-prompt", ("feature", "design", "auth"));
    let payload = context_payload(&proj, "UserPromptSubmit", None);
    let args = ["hook", "prompt", "--host", "claude"];
    let (code, out, err) = vibe_hook(&args, &payload, &proj, &home.dir);
    assert_eq!(code, 0, "{err}");
    let first = additional_context(&out);
    assert!(
        first.starts_with("state=feature.design · transition: vibe flow state set feature.plan | vibe flow state set idle\n"),
        "{first}"
    );
    assert!(
        first.contains("-auth-design.md"),
        "orders on the edge turn: {first}"
    );
    assert!(!first.contains("set-state.sh"), "{first}");

    let (code, out, _) = vibe_hook(&args, &payload, &proj, &home.dir);
    assert_eq!(code, 0);
    let second = additional_context(&out);
    assert!(second.starts_with("state=feature.design"), "{second}");
    assert!(
        !second.contains("-auth-design.md"),
        "orders repeated: {second}"
    );

    // Hermes speaks the same content in its own shape.
    let hermes = serde_json::json!({
        "hook_event_name": "pre_llm_call", "cwd": &proj,
        "extra": {"user_message": "hi", "is_first_turn": false},
    })
    .to_string();
    let (code, out, _) = vibe_hook(
        &["hook", "prompt", "--host", "hermes"],
        hermes.as_bytes(),
        &proj,
        &home.dir,
    );
    assert_eq!(code, 0);
    assert!(
        json(&out)["context"]
            .as_str()
            .unwrap()
            .starts_with("state=feature.design")
    );
}

#[test]
fn cli_prompt_and_session_start_are_silent_in_a_repo_without_flow() {
    let home = Home::new("engine-cli-noflow");
    let proj = home.path("proj");
    fs::create_dir_all(proj.join(".git")).unwrap();
    for (event, kind) in [
        ("UserPromptSubmit", "prompt"),
        ("SessionStart", "session-start"),
    ] {
        let (code, out, err) = vibe_hook(
            &["hook", kind, "--host", "claude"],
            &context_payload(&proj, event, Some("startup")),
            &proj,
            &home.dir,
        );
        assert_eq!(code, 0, "{err}");
        assert!(out.is_empty(), "{kind}: {}", String::from_utf8_lossy(&out));
        assert!(
            !proj.join(".vibe/last-inject").exists(),
            "{kind} wrote state"
        );
    }
}

#[test]
fn cli_session_start_carries_the_doctrine_and_a_resume_only_a_staleness_line() {
    let (home, proj) = flow_project("engine-cli-doctrine", ("feature", "plan", "auth"));
    let args = ["hook", "session-start", "--host", "claude"];
    let (code, out, err) = vibe_hook(
        &args,
        &context_payload(&proj, "SessionStart", Some("startup")),
        &proj,
        &home.dir,
    );
    assert_eq!(code, 0, "{err}");
    let text = additional_context(&out);
    assert!(text.starts_with("vibe flow — working model."), "{text}");
    assert!(!text.contains("state="), "{text}");

    let (code, out, _) = vibe_hook(
        &args,
        &context_payload(&proj, "SessionStart", Some("resume")),
        &proj,
        &home.dir,
    );
    assert_eq!(code, 0);
    let text = additional_context(&out);
    assert!(text.starts_with("vibe flow: session resumed"), "{text}");
    assert!(!text.contains("working model"), "{text}");
}

// --- Hermes (payloads captured from `hermes hooks test`, hermes 0.23.4) ------------------------

fn hermes_event(kind: Kind, raw: &str) -> Option<Event> {
    parse(Harness::Hermes, kind, raw.as_bytes())
}

#[test]
fn hermes_session_start_is_the_first_turn_of_pre_llm_call() {
    let first = fixture(Harness::Hermes, "session-start");
    let later = fixture(Harness::Hermes, "prompt");
    let event = parse(Harness::Hermes, Kind::SessionStart, &first).unwrap();
    assert_eq!(event.kind, Kind::SessionStart);
    assert!(parse(Harness::Hermes, Kind::SessionStart, &later).is_none());
    // The observers cannot inject context, so they are not wired.
    let observer =
        r#"{"hook_event_name":"on_session_start","cwd":"/w","extra":{"is_first_turn":true}}"#;
    assert!(hermes_event(Kind::SessionStart, observer).is_none());
    // The prompt hook fires on every turn, the first included.
    assert!(parse(Harness::Hermes, Kind::Prompt, &first).is_some());
    assert!(parse(Harness::Hermes, Kind::Prompt, &later).is_some());
}

#[test]
fn hermes_stop_is_pre_verify_and_stays_active_after_the_first_nudge() {
    let stop = fixture(Harness::Hermes, "stop");
    let event = parse(Harness::Hermes, Kind::Stop, &stop).unwrap();
    assert!(!event.stop_active);
    let nudged = r#"{"hook_event_name":"pre_verify","cwd":"/w","extra":{"attempt":2}}"#;
    assert!(hermes_event(Kind::Stop, nudged).unwrap().stop_active);
    // `on_session_end` and `post_llm_call` are observers: their return value is ignored.
    for name in ["on_session_end", "post_llm_call", "stop"] {
        let raw = format!(r#"{{"hook_event_name":"{name}","cwd":"/w","extra":{{}}}}"#);
        assert!(hermes_event(Kind::Stop, &raw).is_none(), "{name}");
    }
}

#[test]
fn hermes_tools_map_to_claudes_names_and_file_path() {
    let pre = |tool: &str, input: &str| {
        let raw = format!(
            r#"{{"hook_event_name":"pre_tool_call","cwd":"/w","tool_name":"{tool}","tool_input":{input},"extra":{{}}}}"#
        );
        hermes_event(Kind::PreTool, &raw).unwrap()
    };
    let shell = pre("terminal", r#"{"command":"ls"}"#);
    assert_eq!(shell.tool.as_deref(), Some("Bash"));
    assert_eq!(shell.tool_input["command"], "ls");
    let write = pre("write_file", r#"{"path":"/w/a.rs","content":"x"}"#);
    assert_eq!(write.tool.as_deref(), Some("Write"));
    assert_eq!(file_of(&write), Some("/w/a.rs"));
    let replace = pre(
        "patch",
        r#"{"path":"/w/a.rs","old_string":"a","new_string":"b"}"#,
    );
    assert_eq!(replace.tool.as_deref(), Some("Edit"));
    assert_eq!(file_of(&replace), Some("/w/a.rs"));
    // The V4A mode has no `path`: the target is in the patch headers.
    let v4a = pre(
        "patch",
        r#"{"mode":"patch","patch":"*** Begin Patch\n*** Update File: /w/b.rs\n@@\n-a\n+b\n*** End Patch"}"#,
    );
    assert_eq!(v4a.tool.as_deref(), Some("Edit"));
    assert_eq!(file_of(&v4a), Some("/w/b.rs"));
    assert_eq!(
        pre("read_file", r#"{"path":"/w/a.rs"}"#).tool.as_deref(),
        Some("read_file")
    );
}

#[test]
fn hermes_multi_file_patch_is_guarded_for_every_file() {
    let (_home, proj) = project("engine-hermes-multipatch");
    let state = proj.join(".agents/skills/vibe/state.json");
    let patch = format!(
        "*** Begin Patch\n*** Update File: {}\n@@\n-a\n+b\n*** Update File: {}\n@@\n-a\n+b\n*** End Patch",
        proj.join("README.md").display(),
        state.display()
    );
    let raw = serde_json::json!({
        "hook_event_name": "pre_tool_call", "cwd": &proj, "tool_name": "patch",
        "tool_input": {"mode": "patch", "patch": patch}, "extra": {},
    })
    .to_string();
    let (code, out) = run(Harness::Hermes, Kind::PreTool, raw.as_bytes());
    assert_eq!(code, 2, "{}", String::from_utf8_lossy(&out));
    assert_eq!(json(&out)["decision"], "block");
}

#[test]
fn hermes_first_turn_injects_the_store_instructions_once() {
    let (home, proj) = project("engine-hermes-instructions");
    home.write(
        ".config/vibe/AGENTS.md",
        "# Global rules\n\nUse the shared tools.\n",
    );
    let first = fixture(Harness::Hermes, "session-start");
    let later = fixture(Harness::Hermes, "prompt");
    let args = ["hook", "session-start", "--host", "hermes"];
    let (code, out, err) = vibe_hook(&args, &first, &proj, &home.dir);
    assert_eq!(code, 0, "{err}");
    let context = json(&out)["context"].as_str().unwrap().to_string();
    assert!(context.contains("Use the shared tools."), "{context}");
    // Later turns send no session-start; the prompt hook never carries the instructions.
    let (_, out, _) = vibe_hook(&args, &later, &proj, &home.dir);
    assert!(out.is_empty(), "{}", String::from_utf8_lossy(&out));
    let (_, out, _) = vibe_hook(
        &["hook", "prompt", "--host", "hermes"],
        &first,
        &proj,
        &home.dir,
    );
    assert!(
        !String::from_utf8_lossy(&out).contains("Use the shared tools."),
        "{}",
        String::from_utf8_lossy(&out)
    );
}

fn patch_event(host: Harness, tool: &str, key: &str, proj: &Path, patch: &str) -> (u8, Vec<u8>) {
    let raw = serde_json::json!({
        "hook_event_name": if host == Harness::Hermes { "pre_tool_call" } else { "PreToolUse" },
        "cwd": proj, "tool_name": tool, "tool_input": {key: patch}, "extra": {},
    })
    .to_string();
    run(host, Kind::PreTool, raw.as_bytes())
}

#[test]
fn hermes_move_file_guards_the_source_and_the_destination() {
    let (_home, proj) = project("engine-hermes-move");
    let state = proj
        .join(".agents/skills/vibe/state.json")
        .display()
        .to_string();
    let readme = proj.join("README.md").display().to_string();
    let other = proj.join("other.md").display().to_string();
    let wrap = |ops: &[String]| format!("*** Begin Patch\n{}\n*** End Patch", ops.join("\n"));
    let update = |p: &str| format!("*** Update File: {p}\n@@\n-a\n+b");
    let mv = |a: &str, b: &str| format!("*** Move File: {a} -> {b}");
    let blocked = |ops: &[String]| {
        let (code, out) = patch_event(Harness::Hermes, "patch", "patch", &proj, &wrap(ops));
        (code == 2, String::from_utf8_lossy(&out).into_owned())
    };
    // A patch whose only operation is a move is judged on both of its paths.
    assert!(blocked(&[mv(&state, &other)]).0, "source");
    assert!(blocked(&[mv(&other, &state)]).0, "destination");
    // In a multi-file patch the move's paths are guarded next to the other files.
    assert!(
        blocked(&[update(&readme), mv(&state, &other)]).0,
        "multi source"
    );
    assert!(
        blocked(&[update(&readme), mv(&other, &state)]).0,
        "multi destination"
    );
    // An unguarded move passes.
    assert!(!blocked(&[mv(&readme, &other)]).0);
}

#[test]
fn a_move_to_header_guards_the_rename_destination() {
    let (_home, proj) = project("engine-move-to");
    let state = proj
        .join(".agents/skills/vibe/state.json")
        .display()
        .to_string();
    let readme = proj.join("README.md").display().to_string();
    let rename = |to: &str| {
        format!(
            "*** Begin Patch\n*** Update File: {readme}\n*** Move to: {to}\n@@\n-a\n+b\n*** End Patch"
        )
    };
    for (host, tool, key) in [
        (Harness::Opencode, "apply_patch", "patchText"),
        (Harness::Omp, "apply_patch", "input"),
        (Harness::Hermes, "patch", "patch"),
    ] {
        let (code, out) = patch_event(host, tool, key, &proj, &rename(&state));
        assert_eq!(code, 2, "{} {}", host.id(), String::from_utf8_lossy(&out));
        let ok = patch_event(
            host,
            tool,
            key,
            &proj,
            &rename(&proj.join("moved.md").display().to_string()),
        );
        assert_eq!(ok, (0, Vec::new()), "{}", host.id());
    }
}

#[test]
fn a_header_quoted_inside_a_hunk_is_not_a_header_but_a_real_one_after_it_still_is() {
    let (_home, proj) = project("engine-quoted-header");
    let state = proj
        .join(".agents/skills/vibe/state.json")
        .display()
        .to_string();
    let readme = proj.join("README.md").display().to_string();
    let quoted = format!(
        "*** Begin Patch\n*** Update File: {readme}\n@@\n+*** Move to: {state}\n+*** Update File: {state}\n*** End Patch"
    );
    let (code, _) = patch_event(Harness::Hermes, "patch", "patch", &proj, &quoted);
    assert_eq!(code, 0);
    let real = format!(
        "*** Begin Patch\n*** Update File: {readme}\n@@\n+*** Move to: x\n*** Update File: {state}\n@@\n-a\n+b\n*** End Patch"
    );
    let (code, _) = patch_event(Harness::Hermes, "patch", "patch", &proj, &real);
    assert_eq!(code, 2);
}

// --- Codex apply_patch / Droid ApplyPatch -----------------------------------------------------

/// The host's patch fixture, re-homed on `proj`, with the patch text moved to `field` and
/// `paths` swapped in for the fixture's file.
fn host_patch(host: Harness, proj: &Path, field: &str, paths: &[&str]) -> Vec<u8> {
    let mut v = json(&fixture(host, "pre-tool-patch"));
    let body: String = paths
        .iter()
        .map(|p| format!("*** Update File: {p}\n@@\n-a\n+b\n"))
        .collect();
    v["cwd"] = Value::String(proj.display().to_string());
    v["tool_input"] = serde_json::json!({
        field: format!("*** Begin Patch\n{body}*** End Patch"),
    });
    v.to_string().into_bytes()
}

const PATCH_HOSTS: [(Harness, [&str; 3]); 2] = [
    (Harness::Codex, ["command", "input", "patch"]),
    (Harness::Droid, ["command", "input", "patch"]),
];

#[test]
fn codex_and_droid_patch_to_a_guarded_spec_path_is_blocked_from_every_field() {
    let (_home, proj) = project("engine-patch-block");
    for (host, fields) in PATCH_HOSTS {
        for field in fields {
            for path in [
                "docs/spec/lessons.md",
                &proj.join("docs/spec/lessons.md").display().to_string(),
            ] {
                let (code, out) = run(
                    host,
                    Kind::PreTool,
                    &host_patch(host, &proj, field, &[path]),
                );
                assert_eq!(code, 2, "{} {field} {path}", host.id());
                assert_eq!(json(&out)["decision"], "block", "{} {field}", host.id());
            }
        }
    }
}

#[test]
fn codex_and_droid_patch_naming_a_guarded_path_among_several_is_blocked() {
    let (_home, proj) = project("engine-patch-multi");
    for (host, _) in PATCH_HOSTS {
        let raw = host_patch(
            host,
            &proj,
            "command",
            &["src/a.rs", "docs/spec/lessons.md"],
        );
        assert_eq!(run(host, Kind::PreTool, &raw).0, 2, "{}", host.id());
    }
}

#[test]
fn codex_and_droid_patch_touching_only_src_passes() {
    let (_home, proj) = project("engine-patch-src");
    for (host, fields) in PATCH_HOSTS {
        for field in fields {
            let raw = host_patch(host, &proj, field, &["src/a.rs"]);
            assert_eq!(
                run(host, Kind::PreTool, &raw),
                (0, Vec::new()),
                "{} {field}",
                host.id()
            );
        }
    }
}

#[test]
fn codex_and_droid_patch_in_an_unknown_field_fails_open() {
    let (_home, proj) = project("engine-patch-unknown");
    for (host, _) in PATCH_HOSTS {
        let raw = host_patch(host, &proj, "patch_text", &["docs/spec/lessons.md"]);
        assert_eq!(
            run(host, Kind::PreTool, &raw),
            (0, Vec::new()),
            "{}",
            host.id()
        );
    }
}

#[test]
fn a_shell_command_quoting_a_patch_is_not_parsed_as_a_patch() {
    let (_home, proj) = project("engine-patch-bash");
    let raw = serde_json::json!({
        "hook_event_name": "PreToolUse", "cwd": proj, "tool_name": "Bash",
        "tool_input": {"command": "cat <<'EOF'\n*** Update File: docs/spec/lessons.md\nEOF"},
    })
    .to_string();
    assert_eq!(run(Harness::Codex, Kind::PreTool, raw.as_bytes()).0, 0);
}

#[test]
fn the_events_own_file_path_is_judged_next_to_a_multi_file_patch() {
    let (_home, proj) = project("engine-patch-own-path");
    let lessons = proj.join("docs/spec/lessons.md").display().to_string();
    for host in [Harness::Opencode, Harness::Codex] {
        let tool = if host == Harness::Codex {
            "apply_patch"
        } else {
            "edit"
        };
        let raw = serde_json::json!({
            "hook_event_name": "PreToolUse", "cwd": proj, "tool_name": tool,
            "tool_input": {
                "file_path": lessons,
                "command": "*** Begin Patch\n*** Update File: a.rs\n@@\n-a\n+b\n*** Update File: b.rs\n@@\n-a\n+b\n*** End Patch",
                "patchText": "*** Begin Patch\n*** Update File: a.rs\n@@\n-a\n+b\n*** Update File: b.rs\n@@\n-a\n+b\n*** End Patch",
            },
        })
        .to_string();
        assert_eq!(
            run(host, Kind::PreTool, raw.as_bytes()).0,
            2,
            "{}",
            host.id()
        );
    }
}

#[test]
fn codex_and_droid_patch_post_tool_runs_the_per_file_loop_without_blocking() {
    let (_home, proj) = project("engine-patch-post");
    for (host, _) in PATCH_HOSTS {
        let mut v = json(&host_patch(
            host,
            &proj,
            "command",
            &["src/a.rs", "src/b.rs"],
        ));
        v["hook_event_name"] = Value::String("PostToolUse".into());
        assert_eq!(
            run(host, Kind::PostTool, v.to_string().as_bytes()),
            (0, Vec::new()),
            "{}",
            host.id()
        );
    }
}
