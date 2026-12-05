#![allow(clippy::unwrap_used, clippy::expect_used)]
//! vibe-review/10: `vibe-flow review` end to end through the built binary and
//! the fake host installed as `claude`. Exit statuses are 0 clean, 1 blocking,
//! 2 usage, 3 incomplete.
mod support;

use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

static N: AtomicU32 = AtomicU32::new(0);

fn git(root: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "user.name=tester",
            "-c",
            "user.email=tester@example.com",
        ])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn make_repo(base: &Path) -> PathBuf {
    let root = base.join("repo");
    fs::create_dir_all(root.join("src")).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    fs::write(root.join("src/lib.rs"), "pub fn one() {}\n").unwrap();
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "initial"]);
    git(&root, &["checkout", "-q", "-b", "feature"]);
    fs::write(root.join("src/lib.rs"), "pub fn one() { /* changed */ }\n").unwrap();
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "change the library"]);
    fs::canonicalize(&root).unwrap()
}

fn wrap(answer: &Value) -> String {
    json!({"type":"result","subtype":"success","is_error":false,"result": answer.to_string()})
        .to_string()
}

struct Fx {
    base: PathBuf,
    repo: PathBuf,
    state: PathBuf,
    store: PathBuf,
    bin: PathBuf,
    host: PathBuf,
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

impl Fx {
    fn new(tag: &str) -> Fx {
        let base = std::env::temp_dir().join(format!(
            "vibe-cmd-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let base = fs::canonicalize(&base).unwrap();
        let repo = make_repo(&base);
        let (state, store, bin, host) = (
            base.join("state"),
            base.join("store"),
            base.join("bin"),
            base.join("host"),
        );
        for d in [&state, &store, &bin, &host] {
            fs::create_dir_all(d).unwrap();
        }
        let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/fakehost");
        fs::copy(&fake, bin.join("claude")).unwrap();
        let fx = Fx {
            base,
            repo,
            state,
            store,
            bin,
            host,
        };
        fx.settings(json!({"skip_without_requirements": true}));
        fx
    }

    fn settings(&self, review: Value) {
        fs::write(
            self.store.join("store.json"),
            json!({"v": 1, "review": review}).to_string(),
        )
        .unwrap();
    }

    fn put(&self, name: &str, text: &str) {
        fs::write(self.host.join(name), text).unwrap();
    }

    fn script(&self, name: &str, a: &Value) {
        self.put(name, &wrap(a));
    }

    fn cmd(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_vibe-flow"));
        c.env_clear()
            .env("PATH", format!("{}:/usr/bin:/bin", self.bin.display()))
            .env("HOME", &self.base)
            .env("VIBE_STATE", &self.state)
            .env("VIBE_STORE", &self.store)
            .env("VIBE_FAKEHOST_MODE", "script")
            .env("VIBE_FAKEHOST_DIR", &self.host)
            .current_dir(&self.repo)
            .stdin(Stdio::null());
        c
    }

    fn flow(&self, args: &[&str]) -> Output {
        self.cmd()
            .arg("--root")
            .arg(&self.repo)
            .args(args)
            .output()
            .unwrap()
    }

    fn review(&self, extra: &[&str]) -> Output {
        let mut args = vec!["review", "--host", "claude", "--base", "main"];
        args.extend_from_slice(extra);
        self.flow(&args)
    }

    fn cursor(&self, flow: &str, phase: &str, feature: Option<&str>) {
        let body = json!({"flow": flow, "phase": phase, "feature": feature, "updated": "2026-01-01T00:00:00Z"});
        support::write_cursor(&self.repo, &body.to_string());
    }

    fn starts(&self) -> usize {
        fs::read_to_string(self.host.join("starts.log")).map_or(0, |t| t.lines().count())
    }

    fn reviews(&self) -> PathBuf {
        self.repo.join(".vibe/run/flow/reviews")
    }

    fn touch_source(&self, n: u32) {
        fs::write(
            self.repo.join("src/lib.rs"),
            format!("pub fn one() {{ /* edit {n} */ }}\n"),
        )
        .unwrap();
    }
}

fn code(o: &Output) -> i32 {
    o.status.code().unwrap()
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn json_of(o: &Output) -> Value {
    serde_json::from_str(&out(o)).unwrap_or_else(|e| panic!("{e}: {}", out(o)))
}

fn finding(id: &str, severity: &str) -> Value {
    json!({
        "id": id, "severity": severity, "category": "correctness",
        "summary": format!("summary of {id}"),
        "evidence": [{"file": "src/lib.rs", "line": 1}]
    })
}

fn blocking(fx: &Fx) {
    fx.script("s2", &json!({"findings": [finding("f-block", "must_fix")]}));
    fx.script("verify", &json!({"verdict": "confirmed"}));
}

// ------------------------------------------------------------------ exits

#[test]
fn command_clean_run_exits_0_with_a_short_summary() {
    let fx = Fx::new("clean");
    let o = fx.review(&[]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
    let text = out(&o);
    assert!(text.starts_with("review: passed\n"), "{text}");
    assert!(text.contains("run: rev-"), "{text}");
    assert!(text.contains("S-3 skipped (one worktree)"), "{text}");
    assert!(
        text.contains("report: .vibe/run/flow/reviews/rev-"),
        "{text}"
    );
    assert!(
        fx.repo
            .join(
                text.lines()
                    .find_map(|l| l.strip_prefix("report: "))
                    .unwrap()
            )
            .is_file()
    );
}

#[test]
fn command_blocking_run_exits_1() {
    let fx = Fx::new("blocking");
    blocking(&fx);
    let o = fx.review(&[]);
    assert_eq!(code(&o), 1, "{} {}", out(&o), err(&o));
    assert!(out(&o).starts_with("review: gaps_found\n"), "{}", out(&o));
    assert!(out(&o).contains("1 confirmed"), "{}", out(&o));
}

#[test]
fn command_incomplete_run_exits_3() {
    let fx = Fx::new("incomplete");
    fx.put("s2.exit", "3");
    let o = fx.review(&[]);
    assert_eq!(code(&o), 3, "{} {}", out(&o), err(&o));
    let text = out(&o);
    assert!(text.starts_with("review: human_needed\n"), "{text}");
    assert!(text.contains("S-2 could_not_run"), "{text}");
}

#[test]
fn command_json_prints_the_result_with_the_report_path() {
    let fx = Fx::new("json");
    blocking(&fx);
    let o = fx.review(&["--json"]);
    assert_eq!(code(&o), 1);
    let v = json_of(&o);
    assert_eq!(v["verdict"], "gaps_found");
    assert_eq!(v["findings"][0]["id"], "f-block");
    assert!(v["report"].as_str().unwrap().ends_with("report.md"));
    assert_eq!(v["v"], 1);
    // `--json` before the subcommand means the same.
    fx.touch_source(1);
    let o = fx.flow(&["--json", "review", "--host", "claude", "--base", "main"]);
    assert_eq!(json_of(&o)["verdict"], "gaps_found");
}

#[test]
fn command_usage_errors_exit_2_not_1() {
    let fx = Fx::new("usage");
    for args in [
        vec!["review", "--host", "claude", "--base", "main", "--bogus"],
        vec!["review", "--base", "main", "--host"],
        vec!["review", "--host", "nope", "--base", "main"],
        vec!["review", "--host", "claude", "--base", "main", "stray"],
        vec![
            "review",
            "--host",
            "claude",
            "--base",
            "main",
            "--record=yes",
        ],
        vec![
            "review", "--host", "claude", "--base", "main", "--wait", "3",
        ],
        vec!["review", "fetch"],
        vec!["review", "fetch", "rev-0123456789ab-1", "--wait", "soon"],
        vec!["review", "fetch", "rev-0123456789ab-1", "--host", "claude"],
        vec![
            "review", "start", "--host", "claude", "--base", "main", "--wait", "1",
        ],
        vec!["review", "fetch", "not-a-run-id"],
        vec!["review", "fetch", "rev-0123456789ab-1"],
    ] {
        let o = fx.flow(&args);
        assert_eq!(code(&o), 2, "{args:?}: {} {}", out(&o), err(&o));
        assert!(
            err(&o).contains("vibe-flow review"),
            "{args:?}: {}",
            err(&o)
        );
    }
    assert_eq!(fx.starts(), 0, "a usage error starts no agent");
    // No host named and none inferable: the refusal lists the candidates.
    let o = fx.flow(&["review", "--base", "main"]);
    assert_eq!(code(&o), 2, "{}", err(&o));
    for id in ["claude", "opencode", "codex", "droid"] {
        assert!(err(&o).contains(id), "{}", err(&o));
    }
    // An unrelated clap error still answers 1: only `review` is special.
    assert_eq!(code(&fx.flow(&["state", "bogus"])), 1);
    // Help is not an error.
    let o = fx.flow(&["review", "--help"]);
    assert_eq!(code(&o), 0);
    assert!(out(&o).contains("usage: vibe-flow review"));
}

#[test]
fn command_host_is_inferred_from_the_environment() {
    let fx = Fx::new("infer");
    let o = fx
        .cmd()
        .env("CLAUDECODE", "1")
        .args(["--root"])
        .arg(&fx.repo)
        .args(["review", "--base", "main"])
        .output()
        .unwrap();
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
}

#[test]
fn command_default_base_finds_main() {
    let fx = Fx::new("base");
    let o = fx.flow(&["review", "--host", "claude"]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
    let o = fx.flow(&[
        "review",
        "--host",
        "claude",
        "--base",
        "no-such-ref",
        "--json",
    ]);
    assert_eq!(code(&o), 2, "{}", err(&o));
}

// ------------------------------------------------------------ start, fetch

#[test]
fn command_start_returns_at_once_and_fetch_wait_reaches_done() {
    let fx = Fx::new("start");
    fx.put("delay.s2", "3");
    let began = Instant::now();
    let o = fx.review_start(&[]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
    assert!(
        began.elapsed() < Duration::from_secs(3),
        "start waited for the review: {:?}",
        began.elapsed()
    );
    let id = json_of(&o)["run_id"].as_str().unwrap().to_string();
    assert!(id.starts_with("rev-"));
    let running = json_of(&fx.flow(&["review", "fetch", &id]));
    assert_eq!(running["state"], "running", "{running}");
    assert!(running["verdict"].is_null());
    let o = fx.flow(&["review", "fetch", &id, "--wait", "60"]);
    assert_eq!(code(&o), 0);
    let done = json_of(&o);
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["verdict"], "passed");
    assert!(done["report"].as_str().unwrap().ends_with("report.md"));
    // The handoff file does not outlive the start.
    let leftovers: Vec<_> = fs::read_dir(fx.reviews())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with("handoff-"))
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn command_start_of_an_unchanged_candidate_returns_the_existing_run() {
    let fx = Fx::new("start-existing");
    let first = fx.review(&["--json"]);
    let id = json_of(&first)["run_id"].as_str().unwrap().to_string();
    let starts = fx.starts();
    let o = fx.review_start(&[]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
    assert_eq!(json_of(&o)["run_id"], id.as_str());
    assert_eq!(fx.starts(), starts, "no agent for an unchanged candidate");
}

#[test]
fn command_start_surfaces_a_refusal_from_the_background_run() {
    let fx = Fx::new("start-refuse");
    let o = fx.flow(&[
        "review",
        "start",
        "--host",
        "claude",
        "--base",
        "no-such-ref",
    ]);
    assert_eq!(code(&o), 2, "{} {}", out(&o), err(&o));
    assert!(err(&o).contains("no-such-ref"), "{}", err(&o));
}

#[test]
fn command_start_forwards_its_options_to_the_background_run() {
    let fx = Fx::new("start-options");
    fx.cursor("feature", "verify", Some("login"));
    let o = fx.review_start(&["--record", "--continue", "--feature", "login"]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
    let id = json_of(&o)["run_id"].as_str().unwrap().to_string();
    let done = json_of(&fx.flow(&["review", "fetch", &id, "--wait", "60"]));
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["feature"], "login");
    assert_eq!(done["explicit"], true, "--continue reached the run");
    let text =
        fs::read_to_string(fx.repo.join(".vibe/run/flow/evidence/feature-login.md")).unwrap();
    assert!(text.contains(&format!("run: {id}")), "{text}");
}

impl Fx {
    fn review_start(&self, extra: &[&str]) -> Output {
        let mut args = vec!["review", "start", "--host", "claude", "--base", "main"];
        args.extend_from_slice(extra);
        self.flow(&args)
    }
}

// ----------------------------------------------------- report only (R9)

#[test]
fn command_blocking_run_leaves_the_cursor_and_the_candidate_alone() {
    let fx = Fx::new("report-only");
    fx.cursor("feature", "verify", Some("login"));
    blocking(&fx);
    let cursor_path = fx.repo.join(".vibe/run/flow/state.json");
    let cursor_before = fs::read(&cursor_path).unwrap();
    let candidate_before = vibe_flow::candidate::snapshot(&fx.repo).unwrap();
    let status_before = git_status(&fx.repo);
    let o = fx.review(&[]);
    assert_eq!(code(&o), 1, "{} {}", out(&o), err(&o));
    assert_eq!(
        fs::read(&cursor_path).unwrap(),
        cursor_before,
        "cursor bytes"
    );
    assert_eq!(
        vibe_flow::candidate::snapshot(&fx.repo).unwrap(),
        candidate_before,
        "candidate digest"
    );
    assert_eq!(git_status(&fx.repo), status_before, "source tree");
}

fn git_status(root: &Path) -> String {
    let o = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["status", "--porcelain=v1", "--untracked-files=all"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter(|l| !l.contains(".vibe/"))
        .collect::<Vec<_>>()
        .join("\n")
}

// --------------------------------------------------------------- run cap

#[test]
fn command_sixth_automatic_run_stops_with_the_reason() {
    let fx = Fx::new("cap");
    for n in 1..=5 {
        fx.touch_source(n);
        let o = fx.review(&["--feature", "login"]);
        assert_eq!(code(&o), 0, "run {n}: {} {}", out(&o), err(&o));
    }
    let starts = fx.starts();
    fx.touch_source(6);
    let o = fx.review(&["--feature", "login"]);
    assert_eq!(code(&o), 3, "{} {}", out(&o), err(&o));
    assert!(err(&o).contains("stopped"), "{}", err(&o));
    assert!(err(&o).contains("--continue"), "{}", err(&o));
    assert!(err(&o).contains("5 automatic reviews"), "{}", err(&o));
    assert_eq!(fx.starts(), starts, "the stopped run started no agent");
    // An explicit instruction goes on.
    let o = fx.review(&["--feature", "login", "--continue"]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
    // Another feature has its own count.
    fx.touch_source(7);
    let o = fx.review(&["--feature", "other"]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
}

// ------------------------------------------------- record and the cursor

#[test]
fn command_record_outside_a_verify_state_exits_2_and_writes_nothing() {
    let fx = Fx::new("record-refuse");
    let evidence = fx.repo.join(".vibe/run/flow/evidence");
    // No cursor at all is idle.
    let o = fx.review(&["--record"]);
    assert_eq!(code(&o), 2, "{} {}", out(&o), err(&o));
    assert!(
        err(&o).contains("feature.verify or quick.verify"),
        "{}",
        err(&o)
    );
    assert!(err(&o).contains("idle"), "{}", err(&o));
    // An impl cursor is no better.
    fx.cursor("feature", "impl", Some("login"));
    let o = fx.review(&["--record"]);
    assert_eq!(code(&o), 2, "{}", err(&o));
    assert!(err(&o).contains("feature.impl"), "{}", err(&o));
    assert!(!evidence.exists());
    assert_eq!(fx.starts(), 0, "the refusal starts no agent");
    // An unreadable cursor refuses too, naming the problem.
    support::write_cursor(&fx.repo, "{not json");
    let o = fx.review(&["--record"]);
    assert_eq!(code(&o), 2, "{}", err(&o));
    assert!(err(&o).contains("cursor"), "{}", err(&o));
    // Without --record the same cursor is not an obstacle.
    fx.cursor("feature", "impl", Some("login"));
    assert_eq!(code(&fx.review(&[])), 0);
    assert!(!evidence.exists(), "no --record, no evidence");
}

#[test]
fn command_start_record_refusals_relay_the_reason_with_exit_2() {
    let fx = Fx::new("start-record-refuse");
    let base = ["review", "start", "--host", "claude", "--base", "main"];
    let run = |extra: &[&str]| {
        let mut args = base.to_vec();
        args.extend_from_slice(extra);
        fx.flow(&args)
    };
    fx.cursor("feature", "impl", Some("login"));
    let o = run(&["--record"]);
    assert_eq!(code(&o), 2, "{} {}", out(&o), err(&o));
    assert!(err(&o).contains("feature.impl"), "{}", err(&o));
    assert!(!err(&o).contains("before creating a run"), "{}", err(&o));
    fx.cursor("feature", "verify", Some("login"));
    let o = run(&["--record", "--feature", "other"]);
    assert_eq!(code(&o), 2, "{} {}", out(&o), err(&o));
    assert!(err(&o).contains("active feature login"), "{}", err(&o));
    assert!(!err(&o).contains("before creating a run"), "{}", err(&o));
    assert_eq!(fx.starts(), 0, "a refusal starts no agent");
}

#[test]
fn command_record_in_a_verify_state_writes_the_derived_evidence() {
    let fx = Fx::new("record");
    fx.cursor("feature", "verify", Some("login"));
    let o = fx.review(&["--record"]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
    let file = fx.repo.join(".vibe/run/flow/evidence/feature-login.md");
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("verdict: passed"), "{text}");
    assert!(text.contains("run: rev-"), "{text}");
    assert!(text.contains("candidate: git-object:"), "{text}");
    // Blocking findings are recorded as such: the verdict is derived, not chosen.
    fx.touch_source(1);
    blocking(&fx);
    let o = fx.review(&["--record"]);
    assert_eq!(code(&o), 1);
    let text = fs::read_to_string(&file).unwrap();
    assert!(text.contains("verdict: gaps_found"), "{text}");
    // A feature that is not the active one cannot be recorded.
    fx.touch_source(2);
    let o = fx.review(&["--record", "--feature", "other"]);
    assert_eq!(code(&o), 2, "{}", err(&o));
    assert!(err(&o).contains("active feature login"), "{}", err(&o));
    // quick.verify records quick.md.
    fx.cursor("quick", "verify", None);
    fx.touch_source(3);
    let o = fx.review(&["--record"]);
    assert_eq!(code(&o), 1, "{} {}", out(&o), err(&o));
    let quick = fs::read_to_string(fx.repo.join(".vibe/run/flow/evidence/quick.md")).unwrap();
    assert!(quick.contains("verdict: gaps_found"), "{quick}");
}

#[test]
fn command_feature_defaults_to_the_cursor_and_a_flag_overrides_it() {
    let fx = Fx::new("feature");
    fx.cursor("feature", "impl", Some("login"));
    let o = fx.review(&["--json"]);
    let id = json_of(&o)["run_id"].as_str().unwrap().to_string();
    let status = json_of(&fx.flow(&["review", "fetch", &id]));
    assert_eq!(status["feature"], "login");
    fx.touch_source(1);
    let o = fx.review(&["--json", "--feature", "other"]);
    let id = json_of(&o)["run_id"].as_str().unwrap().to_string();
    assert_eq!(
        json_of(&fx.flow(&["review", "fetch", &id]))["feature"],
        "other"
    );
}

// ------------------------------------------------------ nested repositories

#[test]
fn command_review_skips_a_nested_worktree_and_lists_it() {
    let fx = Fx::new("nested");
    let wt = fx.repo.join(".claude/worktrees/agent-x");
    fs::create_dir_all(wt.parent().unwrap()).unwrap();
    git(
        &fx.repo,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            &wt.display().to_string(),
        ],
    );
    fs::create_dir_all(fx.repo.join("vendor/other")).unwrap();
    git(&fx.repo.join("vendor/other"), &["init", "-q", "-b", "main"]);
    let o = fx.review(&["--json"]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
    let v = json_of(&o);
    assert_eq!(v["verdict"], "passed", "{v}");
    assert_eq!(
        v["nested_repositories"],
        json!([".claude/worktrees/agent-x", "vendor/other"]),
        "{v}"
    );
    let report = fs::read_to_string(fx.repo.join(v["report"].as_str().unwrap())).unwrap();
    assert!(report.contains("  - .claude/worktrees/agent-x"), "{report}");
}

// ---------------------------------------------------------------- dismiss

fn dismissed_file(fx: &Fx, feature: &str) -> PathBuf {
    fx.reviews().join(format!("dismissed-{feature}.json"))
}

fn verify_prompts_mentioning(fx: &Fx, needle: &str) -> usize {
    fs::read_dir(&fx.host)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().starts_with("prompt.verify"))
        .filter(|e| fs::read_to_string(e.path()).is_ok_and(|t| t.contains(needle)))
        .count()
}

#[test]
fn command_dismiss_records_ids_and_a_repeat_is_dropped() {
    let fx = Fx::new("dismiss");
    blocking(&fx);
    let o = fx.review(&["--feature", "login"]);
    assert_eq!(code(&o), 1, "{} {}", out(&o), err(&o));
    let o = fx.flow(&[
        "review",
        "dismiss",
        "--feature",
        "login",
        "f-block",
        "f-extra",
    ]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
    assert_eq!(out(&o), "dismissed for login: f-block, f-extra\n");
    let doc: Value =
        serde_json::from_str(&fs::read_to_string(dismissed_file(&fx, "login")).unwrap()).unwrap();
    assert_eq!(doc["ids"], json!(["f-block", "f-extra"]));
    fx.touch_source(1);
    let o = fx.review(&["--feature", "login", "--json"]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
    let v = json_of(&o);
    assert_eq!(v["verdict"], "passed");
    assert!(v["findings"].as_array().unwrap().is_empty(), "{v}");
}

const DISMISS_USAGE: &str = "vibe-flow review dismiss <finding_id>... [--feature <name>] [--json]";

#[test]
fn command_dismiss_help_and_usage_error_show_the_current_form() {
    let fx = Fx::new("dismiss-usage");
    let help = fx.flow(&["review", "dismiss", "--help"]);
    assert_eq!(code(&help), 0, "{} {}", out(&help), err(&help));
    let bad = fx.flow(&["review", "dismiss", "--feature", "login"]);
    assert_eq!(code(&bad), 2, "{} {}", out(&bad), err(&bad));
    for text in [out(&help), err(&bad)] {
        assert!(text.contains(DISMISS_USAGE), "{text}");
        assert!(!text.contains("[<feature>]"), "{text}");
    }
}

#[test]
fn command_dismissal_survives_a_run_that_dropped_the_finding() {
    let fx = Fx::new("dismiss-persists");
    blocking(&fx);
    assert_eq!(code(&fx.review(&["--feature", "login"])), 1);
    let o = fx.flow(&["review", "dismiss", "--feature", "login", "f-block"]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
    fx.touch_source(1);
    fx.script("s2", &json!({"findings": []}));
    let o = fx.review(&["--feature", "login", "--json"]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
    fx.touch_source(2);
    fx.script("s2", &json!({"findings": [finding("f-block", "must_fix")]}));
    let o = fx.review(&["--feature", "login", "--json"]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
    assert!(json_of(&o)["findings"].as_array().unwrap().is_empty());
}

#[test]
fn command_dismiss_json_lists_what_was_dismissed() {
    let fx = Fx::new("dismiss-json");
    let o = fx.flow(&[
        "review",
        "dismiss",
        "--json",
        "--feature",
        "login",
        "f-a",
        "f-a",
        "f-b",
    ]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
    assert_eq!(
        json_of(&o),
        json!({"feature": "login", "dismissed": ["f-a", "f-b"]})
    );
    let o = fx.flow(&["--json", "review", "dismiss", "--feature", "login", "f-c"]);
    assert_eq!(json_of(&o)["dismissed"], json!(["f-c"]));
}

#[test]
fn command_dismiss_a_repeat_marked_worse_is_kept_and_verified() {
    let fx = Fx::new("dismiss-worse");
    blocking(&fx);
    assert_eq!(code(&fx.review(&["--feature", "login"])), 1);
    let o = fx.flow(&["review", "dismiss", "--feature", "login", "f-block"]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
    fx.touch_source(1);
    let mut worse = finding("f-block", "must_fix");
    worse["worse"] = json!(true);
    fx.script("s2", &json!({"findings": [worse]}));
    assert_eq!(
        verify_prompts_mentioning(&fx, "dismissed this finding earlier"),
        0
    );
    let o = fx.review(&["--feature", "login", "--json"]);
    assert_eq!(code(&o), 1, "{} {}", out(&o), err(&o));
    let v = json_of(&o);
    assert_eq!(v["findings"][0]["id"], "f-block");
    assert_eq!(v["findings"][0]["verdict"], "confirmed");
    assert_eq!(
        verify_prompts_mentioning(&fx, "dismissed this finding earlier"),
        1,
        "the verifier is told the finding was dismissed and re-raised as worse"
    );
}

#[test]
fn command_dismiss_refuses_bad_ids_with_exit_2_and_records_nothing() {
    let fx = Fx::new("dismiss-bad");
    for args in [
        vec!["review", "dismiss", "--feature", "login", "bad id"],
        vec![
            "review",
            "dismiss",
            "--feature",
            "login",
            "f-ok",
            "no/slash",
        ],
        vec![
            "review",
            "dismiss",
            "--feature",
            "login",
            "f-ok",
            "semi;colon",
        ],
        vec!["review", "dismiss", "--feature", "login", "has space"],
        vec!["review", "dismiss", "--feature", "bad feature", "f-ok"],
        vec!["review", "dismiss"],
        vec!["review", "dismiss", "--bogus", "login", "f-ok"],
        vec![
            "review",
            "dismiss",
            "--feature",
            "login",
            "f-ok",
            "--host",
            "claude",
        ],
    ] {
        let o = fx.flow(&args);
        assert_eq!(code(&o), 2, "{args:?}: {} {}", out(&o), err(&o));
        assert!(
            err(&o).contains("vibe-flow review"),
            "{args:?}: {}",
            err(&o)
        );
    }
    assert!(!dismissed_file(&fx, "login").exists());
    assert!(!dismissed_file(&fx, "bad feature").exists());
}

#[test]
fn command_dismiss_without_any_feature_exits_2() {
    let fx = Fx::new("dismiss-nofeature");
    let o = fx.flow(&["review", "dismiss", "f-one"]);
    assert_eq!(code(&o), 2, "{} {}", out(&o), err(&o));
    assert!(err(&o).contains("feature"), "{}", err(&o));
    fx.cursor("quick", "fix", None);
    assert_eq!(code(&fx.flow(&["review", "dismiss", "f-one"])), 2);
    assert!(fs::read_dir(fx.reviews()).map_or(true, |d| d.count() == 0));
}

#[test]
fn command_dismiss_feature_defaults_to_the_cursor_and_a_flag_overrides_it() {
    let fx = Fx::new("dismiss-cursor");
    fx.cursor("feature", "impl", Some("login"));
    let o = fx.flow(&["review", "dismiss", "f-one"]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
    assert_eq!(out(&o), "dismissed for login: f-one\n");
    let o = fx.flow(&["review", "dismiss", "--feature", "other", "f-one", "f-two"]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
    assert_eq!(out(&o), "dismissed for other: f-one, f-two\n");
    assert!(dismissed_file(&fx, "login").is_file());
    assert!(dismissed_file(&fx, "other").is_file());
}

#[test]
fn command_dismiss_never_reads_a_positional_as_the_feature() {
    let fx = Fx::new("dismiss-positional");
    fx.cursor("feature", "verify", Some("login"));
    let o = fx.flow(&["review", "dismiss", "f-a", "f-b"]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
    assert_eq!(out(&o), "dismissed for login: f-a, f-b\n");
}

#[test]
fn command_dismiss_then_review_on_an_unchanged_tree_starts_a_new_run() {
    let fx = Fx::new("dismiss-fresh");
    blocking(&fx);
    let first = fx.review(&["--feature", "login", "--json"]);
    assert_eq!(code(&first), 1, "{} {}", out(&first), err(&first));
    let first_id = json_of(&first)["run_id"].as_str().unwrap().to_string();
    let o = fx.flow(&["review", "dismiss", "--feature", "login", "f-block"]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
    let starts = fx.starts();
    fx.script("s2", &json!({"findings": [finding("f-block", "must_fix")]}));
    let o = fx.review(&["--feature", "login", "--json"]);
    assert_eq!(code(&o), 0, "{} {}", out(&o), err(&o));
    let doc = json_of(&o);
    assert_ne!(doc["run_id"].as_str().unwrap(), first_id);
    assert!(doc["findings"].as_array().unwrap().is_empty());
    assert!(fx.starts() > starts, "a new run started agents");
}

#[test]
fn command_without_a_dismissal_the_unchanged_tree_reuses_the_run_and_says_how_to_refresh() {
    let fx = Fx::new("reuse-message");
    blocking(&fx);
    let first = fx.review(&["--feature", "login", "--json"]);
    let first_id = json_of(&first)["run_id"].as_str().unwrap().to_string();
    let starts = fx.starts();
    let o = fx.review(&["--feature", "login"]);
    assert_eq!(fx.starts(), starts, "no agent for an unchanged tree");
    let text = out(&o);
    assert!(text.contains(&first_id), "{text}");
    assert!(text.contains("reused run"), "{text}");
    assert!(text.contains("--continue"), "{text}");
}
