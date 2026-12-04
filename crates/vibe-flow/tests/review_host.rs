#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)]
//! vibe-review/6: host profiles, capability checks, inference and the bounded,
//! scrubbed spawn. A fake host binary stands in for every real host.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use vibe_flow::paths::{Env, Process};
use vibe_flow::review::host::{
    self, ArgvRequest, Capability, HostRun, OutputFormat, Profile, PromptVia, ResolveError,
    RunError,
};
use vibe_flow::review::spawn::{SpawnError, SpawnRequest, spawn};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn scratch(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("vibe-host-{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn fakehost_source() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/fakehost")
}

/// Install the fake host under `dir` as `name`.
fn install(dir: &Path, name: &str) {
    let dest = dir.join(name);
    fs::copy(fakehost_source(), &dest).unwrap();
    fs::set_permissions(&dest, fs::Permissions::from_mode(0o755)).unwrap();
}

fn kv(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

/// A parent environment whose PATH finds the fake host, plus `extra`.
fn parent(bin: &Path, extra: &[(&str, &str)]) -> Vec<(String, String)> {
    let path = format!("{}:/usr/bin:/bin", bin.display());
    let mut v = kv(&[("PATH", path.as_str()), ("HOME", "/tmp")]);
    v.extend(kv(extra));
    v
}

fn request(
    bin: &Path,
    program: &str,
    deadline: Duration,
    env: Vec<(String, String)>,
) -> SpawnRequest {
    SpawnRequest {
        program: program.to_string(),
        args: Vec::new(),
        cwd: bin.to_path_buf(),
        deadline,
        parent_env: env,
        auth_env: Vec::new(),
        stdin_text: None,
    }
}

struct MapEnv(HashMap<String, String>);

impl MapEnv {
    fn new(pairs: &[(&str, &str)]) -> Self {
        Self(
            pairs
                .iter()
                .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
                .collect(),
        )
    }
}

impl Env for MapEnv {
    fn get(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned().filter(|v| !v.is_empty())
    }
}

fn surface_ids() -> Vec<String> {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../flow/reference/host-surfaces.json");
    let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    v["hosts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["id"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn host_profile_ids_match_host_surfaces() {
    let mut want = surface_ids();
    assert!(want.len() >= 4, "host-surfaces.json lost hosts: {want:?}");
    let mut got: Vec<String> = host::ids().iter().map(|s| (*s).to_string()).collect();
    want.sort();
    got.sort();
    assert_eq!(got, want);
}

#[test]
fn host_profiles_name_their_binary_and_source() {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../flow/reference/host-surfaces.json");
    let v: serde_json::Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    for h in v["hosts"].as_array().unwrap() {
        let id = h["id"].as_str().unwrap();
        let p = host::resolve(Some(id), &MapEnv::new(&[])).unwrap();
        assert_eq!(p.binary, h["cli"].as_str().unwrap(), "{id}");
        assert!(!p.verified_against.is_empty(), "{id}");
    }
}

#[test]
fn host_unverified_profiles_claim_no_capability() {
    for p in host::profiles() {
        if p.verified_against.starts_with("unverified") {
            assert!(
                p.capabilities.is_empty(),
                "{} claims without a source",
                p.id
            );
            let err = host::check_capabilities(p).unwrap_err();
            assert!(
                err.contains(p.id) && err.contains("tool restriction"),
                "{err}"
            );
        }
    }
}

#[test]
fn host_claude_claims_every_required_capability() {
    let p = host::resolve(Some("claude"), &MapEnv::new(&[])).unwrap();
    assert!(host::check_capabilities(p).is_ok());
}

fn gapped_argv(_: &ArgvRequest<'_>) -> Vec<String> {
    Vec::new()
}

static GAPPED: Profile = Profile {
    id: "claude",
    binary: "claude",
    capabilities: &[
        Capability::ToolRestriction,
        Capability::StructuredAnswer,
        Capability::NoAutoloadedInstructions,
    ],
    markers: &[],
    auth_env: &[],
    verified_against: "test",
    prompt_via: PromptVia::Arg,
    argv: gapped_argv,
};

static FULL: Profile = Profile {
    capabilities: &host::REQUIRED,
    ..GAPPED_BASE
};

const GAPPED_BASE: Profile = Profile {
    id: "claude",
    binary: "claude",
    capabilities: &[],
    markers: &[],
    auth_env: &[],
    verified_against: "test",
    prompt_via: PromptVia::Arg,
    argv: gapped_argv,
};

#[test]
fn host_capability_gap_names_it_and_starts_no_process() {
    let dir = scratch("gap");
    install(&dir, "claude");
    let marker = dir.join("started");
    let env = parent(&dir, &[("VIBE_FAKEHOST_MARKER", marker.to_str().unwrap())]);
    let run = |profile: &Profile| {
        host::run_host(
            profile,
            &HostRun {
                prompt: "p",
                model: None,
                turns: 3,
                cwd: &dir,
                deadline: Duration::from_secs(10),
                parent_env: env.clone(),
            },
        )
    };
    match run(&GAPPED) {
        Err(RunError::CouldNotRun(m)) => assert!(m.contains("turn limit"), "{m}"),
        other => panic!("expected CouldNotRun, got {other:?}"),
    }
    assert!(!marker.exists(), "a process started despite the gap");
    // Control: the same setup with every capability does start the host.
    assert!(run(&FULL).unwrap().success());
    assert!(marker.exists(), "control run never started the fake host");
}

#[test]
fn host_unknown_flag_is_a_usage_error_listing_ids() {
    let err = host::resolve(Some("nope"), &MapEnv::new(&[("CLAUDECODE", "1")])).unwrap_err();
    assert!(matches!(err, ResolveError::Unknown { .. }));
    let msg = err.to_string();
    assert!(msg.contains("nope"), "{msg}");
    for id in surface_ids() {
        assert!(msg.contains(&id), "{msg} lacks {id}");
    }
}

#[test]
fn host_no_flag_and_no_marker_is_a_usage_error_listing_ids() {
    let err = host::resolve(None, &MapEnv::new(&[])).unwrap_err();
    assert!(matches!(err, ResolveError::Undetermined { .. }));
    let msg = err.to_string();
    for id in surface_ids() {
        assert!(msg.contains(&id), "{msg} lacks {id}");
    }
}

#[test]
fn host_claudecode_marker_picks_claude() {
    let p = host::resolve(None, &MapEnv::new(&[("CLAUDECODE", "1")])).unwrap();
    assert_eq!(p.id, "claude");
}

#[test]
fn host_empty_marker_does_not_infer() {
    assert!(host::resolve(None, &MapEnv::new(&[("CLAUDECODE", "")])).is_err());
}

#[test]
fn host_explicit_flag_beats_marker() {
    let p = host::resolve(Some("opencode"), &MapEnv::new(&[("CLAUDECODE", "1")])).unwrap();
    assert_eq!(p.id, "opencode");
}

#[test]
fn host_resolve_reads_the_process_env_through_the_trait() {
    // Hermetic: the marker is read through `Env`, never the ambient process.
    let ambient = host::resolve(None, &Process);
    let expect_claude = std::env::var("CLAUDECODE").is_ok_and(|v| !v.is_empty());
    assert_eq!(ambient.is_ok(), expect_claude);
}

#[test]
fn host_claude_argv_is_pinned() {
    let p = host::resolve(Some("claude"), &MapEnv::new(&[])).unwrap();
    let argv = (p.argv)(&ArgvRequest {
        prompt: "--review this",
        model: Some("sonnet"),
        turns: 7,
        format: OutputFormat::Json,
    });
    let want: Vec<String> = [
        "-p",
        "--output-format",
        "json",
        "--max-turns",
        "7",
        "--tools=Read,Grep,Glob",
        "--permission-mode",
        "dontAsk",
        "--safe-mode",
        "--disable-slash-commands",
        "--strict-mcp-config",
        "--no-session-persistence",
        "--model",
        "sonnet",
    ]
    .iter()
    .map(|s| (*s).to_string())
    .collect();
    assert_eq!(argv, want);
    assert_eq!(p.prompt_via, PromptVia::Stdin);
    let bare = (p.argv)(&ArgvRequest {
        prompt: "x",
        model: None,
        turns: 1,
        format: OutputFormat::Text,
    });
    assert!(!bare.contains(&"--model".to_string()));
    assert!(bare.windows(2).any(|w| w == ["--output-format", "text"]));
}

#[test]
fn host_claude_argv_carries_no_prompt_text() {
    let p = host::resolve(Some("claude"), &MapEnv::new(&[])).unwrap();
    let prompt = format!("PROMPT_MARKER {}", "x".repeat(4096));
    let argv = (p.argv)(&ArgvRequest {
        prompt: &prompt,
        model: None,
        turns: 3,
        format: OutputFormat::Json,
    });
    assert!(
        !argv.iter().any(|a| a.contains("PROMPT_MARKER")),
        "{argv:?}"
    );
    assert!(!argv.contains(&"--".to_string()), "{argv:?}");
    assert!(argv.iter().all(|a| a.len() < 100), "{argv:?}");
}

#[test]
fn host_spawn_stdin_text_delivers_the_exact_bytes() {
    let dir = scratch("stdin-text");
    install(&dir, "fakehost");
    let env = parent(&dir, &[("VIBE_FAKEHOST_MODE", "stdin")]);
    let mut req = request(&dir, "fakehost", Duration::from_secs(10), env);
    let text = "line one\n\n  indented \u{e9}\u{4e2d}\nno trailing newline";
    req.stdin_text = Some(text.to_string());
    let a = spawn(&req).unwrap();
    assert!(a.success());
    assert_eq!(a.stdout, text);
}

#[test]
fn host_spawn_large_stdin_text_to_a_child_that_never_reads_neither_hangs_nor_fails() {
    let dir = scratch("stdin-noread");
    install(&dir, "fakehost");
    // `answer` mode never touches stdin; 8 MB overflows the pipe buffer.
    let env = parent(&dir, &[("VIBE_FAKEHOST_MODE", "answer")]);
    let mut req = request(&dir, "fakehost", Duration::from_secs(20), env);
    req.stdin_text = Some("y".repeat(8 * 1024 * 1024));
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(spawn(&req));
    });
    let a = rx
        .recv_timeout(Duration::from_secs(10))
        .expect("spawn deadlocked writing stdin to a child that never reads")
        .unwrap();
    assert!(a.success(), "{a:?}");
}

#[test]
fn host_spawn_large_stdin_text_does_not_defeat_the_deadline_of_a_non_reading_child() {
    let dir = scratch("stdin-deadline");
    install(&dir, "fakehost");
    // `sleep` mode neither reads stdin nor exits: only the deadline ends it.
    let env = parent(&dir, &[("VIBE_FAKEHOST_MODE", "sleep")]);
    let mut req = request(&dir, "fakehost", Duration::from_millis(500), env);
    req.stdin_text = Some("y".repeat(8 * 1024 * 1024));
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(spawn(&req));
    });
    let err = rx
        .recv_timeout(Duration::from_secs(10))
        .expect("spawn blocked writing stdin and never enforced its deadline")
        .unwrap_err();
    assert!(matches!(err, SpawnError::Timeout(_)), "{err}");
}

#[test]
fn host_run_host_pipes_the_prompt_on_stdin_for_claude() {
    let dir = scratch("run-stdin");
    install(&dir, "claude");
    let env = parent(&dir, &[("VIBE_FAKEHOST_MODE", "args")]);
    let p = host::resolve(Some("claude"), &MapEnv::new(&[])).unwrap();
    let a = host::run_host(
        p,
        &HostRun {
            prompt: "SECRET_PROMPT_BODY",
            model: None,
            turns: 2,
            cwd: &dir,
            deadline: Duration::from_secs(10),
            parent_env: env,
        },
    )
    .unwrap();
    assert!(!a.stdout.contains("SECRET_PROMPT_BODY"), "{}", a.stdout);
}

#[test]
fn host_decoy_tokens_never_reach_the_child() {
    let dir = scratch("env");
    install(&dir, "fakehost");
    let env = parent(
        &dir,
        &[
            ("VIBE_FAKEHOST_MODE", "env"),
            ("VIBE_FLAG", "kept"),
            ("GITHUB_TOKEN", "decoy-gh-token"),
            ("GH_TOKEN", "decoy-gh-token-2"),
            ("AWS_SECRET_ACCESS_KEY", "decoy-aws"),
            ("ANTHROPIC_API_KEY", "decoy-anthropic"),
        ],
    );
    let mut req = request(&dir, "fakehost", Duration::from_secs(10), env);
    let out = spawn(&req).unwrap().stdout;
    for leaked in ["GITHUB_TOKEN", "GH_TOKEN", "AWS_SECRET_ACCESS_KEY", "decoy"] {
        assert!(!out.contains(leaked), "child saw {leaked}:\n{out}");
    }
    assert!(out.contains("VIBE_FLAG=kept"), "{out}");
    assert!(out.contains("PATH="), "{out}");
    assert!(out.contains("HOME="), "{out}");
    // A named auth variable passes through; a GitHub token never does.
    req.auth_env = vec!["ANTHROPIC_API_KEY".into(), "GITHUB_TOKEN".into()];
    let out = spawn(&req).unwrap().stdout;
    assert!(out.contains("ANTHROPIC_API_KEY=decoy-anthropic"), "{out}");
    assert!(!out.contains("GITHUB_TOKEN"), "{out}");
}

#[test]
fn host_child_past_its_deadline_is_killed_quickly() {
    let dir = scratch("deadline");
    install(&dir, "fakehost");
    let marker = dir.join("pid");
    let env = parent(
        &dir,
        &[
            ("VIBE_FAKEHOST_MODE", "sleep"),
            ("VIBE_FAKEHOST_MARKER", marker.to_str().unwrap()),
        ],
    );
    let started = Instant::now();
    let err = spawn(&request(&dir, "fakehost", Duration::from_millis(300), env)).unwrap_err();
    let took = started.elapsed();
    assert!(matches!(err, SpawnError::Timeout(_)), "{err}");
    assert!(took >= Duration::from_millis(300), "{took:?}");
    assert!(took < Duration::from_secs(5), "kill was slow: {took:?}");
    let pid = fs::read_to_string(&marker).unwrap();
    let alive = Command::new("kill")
        .args(["-0", pid.trim()])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success();
    assert!(!alive, "child {pid} survived its deadline");
}

/// Re-run this test binary with a piped stdin so the probe below can prove
/// the spawned child does not consume it.
#[test]
fn host_child_does_not_consume_the_parents_stdin() {
    let dir = scratch("stdin");
    install(&dir, "fakehost");
    let mut me = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "host_stdin_probe",
            "--nocapture",
            "--test-threads=1",
        ])
        .env("VIBE_HOST_PROBE_DIR", &dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    me.stdin
        .take()
        .unwrap()
        .write_all(b"line1\nline2\nline3\n")
        .unwrap();
    let mut out = String::new();
    me.stdout.take().unwrap().read_to_string(&mut out).unwrap();
    assert!(me.wait().unwrap().success(), "{out}");
    assert!(
        out.contains("CHILD[\"\"]"),
        "child read the loop input: {out}"
    );
    assert!(
        out.contains("REST[\"line1\\nline2\\nline3\\n\"]"),
        "loop input was consumed: {out}"
    );
}

/// The body of the stdin probe: inert unless the parent test drives it.
#[test]
fn host_stdin_probe() {
    let Ok(dir) = std::env::var("VIBE_HOST_PROBE_DIR") else {
        return;
    };
    let dir = PathBuf::from(dir);
    let env = parent(&dir, &[("VIBE_FAKEHOST_MODE", "stdin")]);
    let child = spawn(&request(&dir, "fakehost", Duration::from_secs(10), env)).unwrap();
    let mut rest = String::new();
    std::io::stdin().read_to_string(&mut rest).unwrap();
    println!("CHILD[{:?}]", child.stdout);
    println!("REST[{rest:?}]");
}

#[test]
fn host_captures_stdout_and_stderr() {
    let dir = scratch("capture");
    install(&dir, "fakehost");
    let env = parent(&dir, &[("VIBE_FAKEHOST_ANSWER", "{\"verdict\":\"clean\"}")]);
    let a = spawn(&request(&dir, "fakehost", Duration::from_secs(10), env)).unwrap();
    assert_eq!(a.stdout.trim(), "{\"verdict\":\"clean\"}");
    assert!(a.stderr.contains("fakehost-stderr"), "{}", a.stderr);
    assert!(a.success());
}

#[test]
fn host_reports_a_nonzero_exit() {
    let dir = scratch("exit");
    install(&dir, "fakehost");
    let env = parent(
        &dir,
        &[("VIBE_FAKEHOST_MODE", "exit"), ("VIBE_FAKEHOST_CODE", "7")],
    );
    let a = spawn(&request(&dir, "fakehost", Duration::from_secs(10), env)).unwrap();
    assert_eq!(a.code, Some(7));
    assert!(!a.success());
    assert!(a.stderr.contains("fakehost-failure"), "{}", a.stderr);
}

#[test]
fn host_program_resolves_from_the_provided_path_only() {
    let dir = scratch("path");
    install(&dir, "fakehost");
    let found = spawn(&request(
        &dir,
        "fakehost",
        Duration::from_secs(10),
        parent(&dir, &[]),
    ));
    assert!(found.is_ok());
    let env = kv(&[("PATH", "/usr/bin:/bin")]);
    let err = spawn(&request(&dir, "fakehost", Duration::from_secs(10), env)).unwrap_err();
    assert!(matches!(err, SpawnError::NotFound(_)), "{err}");
}

fn live_smoke(id: &str) {
    let p = host::resolve(Some(id), &MapEnv::new(&[])).unwrap();
    let on_path = std::env::var("PATH")
        .unwrap_or_default()
        .split(':')
        .any(|d| !d.is_empty() && Path::new(d).join(p.binary).is_file());
    if !on_path {
        println!("SKIPPED {id}: not installed");
        return;
    }
    if let Err(gap) = host::check_capabilities(p) {
        println!("SKIPPED {id}: {gap}");
        return;
    }
    let dir = scratch("live");
    let answer = host::run_host(
        p,
        &HostRun {
            prompt: "Reply with the single word OK.",
            model: None,
            turns: 2,
            cwd: &dir,
            deadline: Duration::from_secs(120),
            parent_env: std::env::vars().collect(),
        },
    )
    .unwrap();
    assert!(answer.success(), "{id}: {}", answer.stderr);
    println!("PASSED {id}");
}

#[test]
#[ignore = "live: needs the claude binary and credentials"]
fn host_live_smoke_claude() {
    live_smoke("claude");
}

#[test]
#[ignore = "live: needs the opencode binary and credentials"]
fn host_live_smoke_opencode() {
    live_smoke("opencode");
}

#[test]
#[ignore = "live: needs the codex binary and credentials"]
fn host_live_smoke_codex() {
    live_smoke("codex");
}

#[test]
#[ignore = "live: needs the droid binary and credentials"]
fn host_live_smoke_droid() {
    live_smoke("droid");
}
