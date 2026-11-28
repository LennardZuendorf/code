#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(unix)]
//! The host-neutral `vibe hook <event> --host <id>` engine: normalized events and per-host I/O.
mod common;
use std::fs;
use std::io::Write;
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
    let (code, out) = render(
        Harness::Hermes,
        Kind::PreTool,
        &Verdict::Block("stop".into()),
    );
    assert_eq!(code, 0);
    let doc = json(&out);
    assert_eq!(doc["decision"], "block");
    assert_eq!(doc["reason"], "stop");
    let (code, out) = render(
        Harness::Hermes,
        Kind::Prompt,
        &Verdict::Context("ctx".into()),
    );
    assert_eq!(code, 0);
    assert_eq!(json(&out), serde_json::json!({"context": "ctx"}));
    let full = render_full(
        Harness::Hermes,
        Kind::PreTool,
        &Verdict::Block("stop".into()),
        None,
    );
    assert!(full.stderr.is_empty());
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
    // The same decision, spoken in Hermes.
    let hermes = serde_json::json!({
        "hook_event_name": "pre_tool_call",
        "cwd": &proj,
        "tool_name": "write_file",
        "tool_input": {"path": state, "content": "x"},
    })
    .to_string();
    let (code, out) = run(Harness::Hermes, Kind::PreTool, hermes.as_bytes());
    assert_eq!(code, 0);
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
    let hermes = serde_json::json!({
        "hook_event_name": "on_session_end", "cwd": &proj, "stop_hook_active": true,
    })
    .to_string();
    assert_eq!(
        run(Harness::Hermes, Kind::Stop, hermes.as_bytes()),
        (0, Vec::new())
    );
}

// --- the binary ------------------------------------------------------------------------------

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
    child.stdin.take().unwrap().write_all(stdin).unwrap();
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
    // The same decision for a host that blocks through stdout.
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
    assert_eq!(code, 0);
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
    let hermes =
        serde_json::json!({"hook_event_name": "on_session_start", "cwd": &proj}).to_string();
    let (_, out, _) = vibe_hook(
        &["hook", "session-start", "--host", "hermes"],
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
    let hermes = serde_json::json!({"hook_event_name": "pre_llm_call", "cwd": &proj}).to_string();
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
