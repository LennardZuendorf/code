#![allow(clippy::unwrap_used, clippy::expect_used)]
//! vibe-review/9: stages and verifiers, driven through the fake host installed
//! as `claude` on a private PATH. Each guard has a test that plants the defect
//! it catches.
mod support;

use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};
use support::NoEnv;
use vibe_flow::paths::FlowPaths;
use vibe_flow::review::report::EvidenceTarget;
use vibe_flow::review::run::{Context, Executed, Options, RunError, execute};
use vibe_flow::review::stage::{Requirements, resolve_requirements, unwrap_answer};
use vibe_flow::review::store::Store;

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

/// A repo with `main` and a `feature` branch that changes `src/lib.rs` and adds `extra`.
fn make_repo(base: &Path, name: &str, extra: &[(&str, &str)]) -> PathBuf {
    let root = base.join(name);
    fs::create_dir_all(root.join("src")).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    fs::write(root.join("src/lib.rs"), "pub fn one() {}\n").unwrap();
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "initial"]);
    git(&root, &["checkout", "-q", "-b", "feature"]);
    fs::write(root.join("src/lib.rs"), "pub fn one() { /* changed */ }\n").unwrap();
    for (path, text) in extra {
        let full = root.join(path);
        fs::create_dir_all(full.parent().unwrap()).unwrap();
        fs::write(full, text).unwrap();
    }
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "change the library"]);
    fs::canonicalize(&root).unwrap()
}

fn wrap(answer: &Value) -> String {
    json!({"type":"result","subtype":"success","is_error":false,"result": answer.to_string()})
        .to_string()
}

fn wrap_text(text: &str) -> String {
    json!({"type":"result","subtype":"success","is_error":false,"result": text}).to_string()
}

fn fnd(id: &str, severity: &str, file: &str, line: u64) -> Value {
    json!({
        "id": id, "severity": severity, "category": "correctness",
        "summary": format!("summary of {id}"),
        "evidence": [{"file": file, "line": line}]
    })
}

fn answer(findings: Vec<Value>) -> Value {
    json!({ "findings": findings })
}

fn verdict(v: &str) -> Value {
    json!({ "verdict": v, "check": format!("check for {v}") })
}

struct Fx {
    base: PathBuf,
    repo: PathBuf,
    state: PathBuf,
    store: PathBuf,
    bin: PathBuf,
    host: PathBuf,
    paths: FlowPaths,
}

impl Drop for Fx {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

impl Fx {
    fn new(tag: &str) -> Fx {
        let base = std::env::temp_dir().join(format!(
            "vibe-run-{tag}-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&base);
        fs::create_dir_all(&base).unwrap();
        let base = fs::canonicalize(&base).unwrap();
        let repo = make_repo(&base, "repo", &[("src/extra.rs", "pub fn two() {}\n")]);
        Fx::around(base, repo)
    }

    fn around(base: PathBuf, repo: PathBuf) -> Fx {
        let state = base.join("state");
        let store = base.join("store");
        let bin = base.join("bin");
        let host = base.join("host");
        for d in [&state, &store, &bin, &host] {
            fs::create_dir_all(d).unwrap();
        }
        let fake = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/fakehost");
        for name in ["claude", "opencode"] {
            fs::copy(&fake, bin.join(name)).unwrap();
        }
        let paths = FlowPaths::resolve(Some(&repo), None, &repo, &NoEnv);
        Fx {
            base,
            repo,
            state,
            store,
            bin,
            host,
            paths,
        }
    }

    fn settings(&self, review: Value) {
        fs::write(
            self.store.join("store.json"),
            json!({"v": 1, "review": review}).to_string(),
        )
        .unwrap();
    }

    /// No feature in these tests unless said so: let S-1 be skipped.
    fn skip_s1(&self) {
        self.settings(json!({"skip_without_requirements": true}));
    }

    fn put(&self, name: &str, text: &str) {
        fs::write(self.host.join(name), text).unwrap();
    }

    fn script(&self, name: &str, a: &Value) {
        self.put(name, &wrap(a));
    }

    fn vars(&self) -> Vec<(String, String)> {
        let path = format!("{}:/usr/bin:/bin", self.bin.display());
        vec![
            ("PATH".into(), path),
            ("HOME".into(), self.base.display().to_string()),
            ("VIBE_STATE".into(), self.state.display().to_string()),
            ("VIBE_STORE".into(), self.store.display().to_string()),
            ("VIBE_FAKEHOST_MODE".into(), "script".into()),
            ("VIBE_FAKEHOST_DIR".into(), self.host.display().to_string()),
            (
                "VIBE_FAKEHOST_MARKER".into(),
                self.host.join("marker").display().to_string(),
            ),
        ]
    }

    fn run_with(&self, opts: &Opts) -> Result<Executed, RunError> {
        let cx = Context {
            paths: &self.paths,
            env: &NoEnv,
            vars: self.vars(),
        };
        let target = opts.record.clone();
        execute(
            &cx,
            &Options {
                host: Some(opts.host),
                base: Some(opts.base),
                worktrees: &opts.worktrees,
                feature: opts.feature,
                record: target.as_ref(),
                explicit: opts.explicit,
            },
            &|_, _| {},
        )
    }

    fn run(&self) -> Executed {
        self.run_with(&Opts::default()).unwrap()
    }

    fn calls(&self, key: &str) -> usize {
        fs::read_to_string(self.host.join(format!("calls.{key}"))).map_or(0, |t| t.lines().count())
    }

    fn lines(&self, name: &str) -> Vec<String> {
        fs::read_to_string(self.host.join(name))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn prompt(&self, key: &str, n: usize) -> String {
        fs::read_to_string(self.host.join(format!("prompt.{key}.{n}"))).unwrap()
    }

    fn max_concurrency(&self) -> usize {
        self.lines("concurrency.log")
            .iter()
            .map(|l| l.trim().parse::<usize>().unwrap())
            .max()
            .unwrap_or(0)
    }
}

struct Opts {
    base: &'static str,
    host: &'static str,
    feature: Option<&'static str>,
    worktrees: Vec<PathBuf>,
    record: Option<EvidenceTarget>,
    explicit: bool,
}

impl Default for Opts {
    fn default() -> Self {
        Opts {
            base: "main",
            host: "claude",
            feature: None,
            worktrees: Vec::new(),
            record: None,
            explicit: false,
        }
    }
}

fn stage<'a>(r: &'a Executed, id: &str) -> &'a Value {
    r.result["stages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["id"] == id)
        .unwrap_or_else(|| panic!("no stage {id} in {}", r.result))
}

fn finding<'a>(r: &'a Executed, id: &str) -> &'a Value {
    r.result["findings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["id"] == id)
        .unwrap_or_else(|| panic!("no finding {id} in {}", r.result))
}

fn verdict_of(r: &Executed) -> &str {
    r.result["verdict"].as_str().unwrap()
}

// ------------------------------------------------------------------ stages

#[test]
fn stage_one_worktree_skips_s3_with_reason_and_does_not_block() {
    let fx = Fx::new("one");
    fx.skip_s1();
    let r = fx.run();
    let s3 = stage(&r, "S-3");
    assert_eq!(s3["outcome"], "skipped");
    assert_eq!(s3["reason"], "one worktree");
    assert_eq!(fx.calls("s3"), 0, "no agent for a skipped stage");
    assert_eq!(stage(&r, "S-2")["outcome"], "ran");
    assert_eq!(verdict_of(&r), "passed", "{}", r.result);
    assert_eq!(r.exit, 0);
}

#[test]
fn stage_two_worktrees_mismatch_gives_s3_finding_citing_both_sides() {
    let fx = Fx::new("two");
    fx.skip_s1();
    let consumer = make_repo(
        &fx.base,
        "consumer",
        &[("src/client.rs", "pub fn read() {}\n")],
    );
    let provider = fx.repo.clone();
    let contract = json!({
        "id": "f-contract", "severity": "must_fix", "category": "contract",
        "summary": "provider renamed the response field the consumer reads",
        "evidence": [
            {"file": "repo/src/extra.rs", "line": 1},
            {"file": "consumer/src/client.rs", "line": 1}
        ]
    });
    fx.script("s3", &answer(vec![contract]));
    fx.script("verify", &verdict("confirmed"));
    let r = fx
        .run_with(&Opts {
            worktrees: vec![provider, consumer],
            ..Opts::default()
        })
        .unwrap();
    assert_eq!(stage(&r, "S-3")["outcome"], "ran", "{}", r.result);
    let f = finding(&r, "f-contract");
    assert_eq!(f["stage"], "S-3");
    let files: Vec<&str> = f["evidence"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["file"].as_str().unwrap())
        .collect();
    assert_eq!(files, ["repo/src/extra.rs", "consumer/src/client.rs"]);
    assert_eq!(verdict_of(&r), "gaps_found");
    assert_eq!(r.exit, 1);
    // S-3 reads the earlier stage reports as fenced data, and both worktrees are in its brief.
    let p = fx.prompt("s3", 1);
    assert!(p.contains("stage report S-2"), "{p}");
    assert!(
        p.contains("- repo: ./") && p.contains("- consumer: ./"),
        "{p}"
    );
    // The S-3 agent starts in the directory that holds both scratch copies.
    let cwds = fx.lines("cwd.log");
    assert!(
        cwds.iter()
            .any(|c| Path::new(c).file_name().is_some_and(|n| *n == *r.run_id)),
        "S-3 starts in the run directory that holds both copies: {cwds:?}"
    );
    assert!(
        p.contains("./s3-repo") && p.contains("./s3-consumer"),
        "{p}"
    );
}

#[test]
fn stage_no_feature_skips_s1_and_can_pass_but_a_named_feature_does_not() {
    // No feature, default settings: S-1 is skipped with its own reason.
    let fx = Fx::new("no-feature");
    let r = fx.run();
    let s1 = stage(&r, "S-1");
    assert_eq!(s1["outcome"], "skipped", "{s1}");
    assert_eq!(s1["reason"], "no feature");
    assert_eq!(fx.calls("s1"), 0, "no agent for a skipped stage");
    assert_eq!(verdict_of(&r), "passed", "{}", r.result);
    assert_eq!(r.exit, 0);

    // A named feature whose requirements cannot be resolved is not skipped.
    let fx = Fx::new("named-unresolved");
    let r = fx
        .run_with(&Opts {
            feature: Some("login"),
            ..Opts::default()
        })
        .unwrap();
    let s1 = stage(&r, "S-1");
    assert_eq!(s1["outcome"], "could_not_run", "{s1}");
    assert_eq!(verdict_of(&r), "human_needed");
}

fn evidence_files(r: &Executed, id: &str) -> Vec<String> {
    finding(r, id)["evidence"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["file"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn stage_paths_are_prefixed_with_the_worktree_label_exactly_once() {
    let fx = Fx::new("prefix-once");
    let consumer = make_repo(&fx.base, "consumer", &[]);
    // Each S-2 reviewer cites `src/lib.rs` exactly as its own diff shows it.
    fx.script(
        "s2.1",
        &answer(vec![fnd("f-one", "should_fix", "src/lib.rs", 1)]),
    );
    fx.script(
        "s2.2",
        &answer(vec![fnd("f-two", "should_fix", "src/lib.rs", 1)]),
    );
    // The S-3 reviewer cites the labelled path exactly as the joint diff shows it.
    let contract = json!({
        "id": "f-three", "severity": "should_fix", "category": "contract",
        "summary": "mismatch",
        "evidence": [
            {"file": "repo/src/lib.rs", "line": 1},
            {"file": "consumer/src/lib.rs", "line": 1}
        ]
    });
    fx.script("s3", &answer(vec![contract]));
    fx.script("verify", &verdict("confirmed"));
    let r = fx
        .run_with(&Opts {
            worktrees: vec![fx.repo.clone(), consumer],
            ..Opts::default()
        })
        .unwrap();
    assert_eq!(evidence_files(&r, "f-one"), ["repo/src/lib.rs"]);
    assert_eq!(evidence_files(&r, "f-two"), ["consumer/src/lib.rs"]);
    assert_eq!(
        evidence_files(&r, "f-three"),
        ["repo/src/lib.rs", "consumer/src/lib.rs"]
    );
    // S-2 sees plain diff paths, S-3 sees labelled ones.
    for n in [1, 2] {
        let p = fx.prompt("s2", n);
        assert!(p.contains("+++ b/src/lib.rs"), "S-2 diff is plain: {p}");
        assert!(
            !p.contains("b/repo/src") && !p.contains("b/consumer/src"),
            "{p}"
        );
    }
    let p = fx.prompt("s3", 1);
    assert!(p.contains("+++ b/repo/src/lib.rs"), "{p}");
    assert!(p.contains("+++ b/consumer/src/lib.rs"), "{p}");
    assert!(
        !p.contains("repo/repo/") && !p.contains("consumer/consumer/"),
        "{p}"
    );
}

#[test]
fn stage_s2_runs_one_reviewer_per_worktree() {
    let fx = Fx::new("per-wt");
    fx.skip_s1();
    let other = make_repo(&fx.base, "other", &[]);
    let _ = fx
        .run_with(&Opts {
            worktrees: vec![fx.repo.clone(), other],
            ..Opts::default()
        })
        .unwrap();
    assert_eq!(fx.calls("s2"), 2);
    assert_eq!(fx.calls("s3"), 1);
}

#[test]
fn stage_early_exit_is_could_not_run_never_nothing_found() {
    let fx = Fx::new("exit");
    fx.skip_s1();
    fx.put("s2.exit", "3");
    let r = fx.run();
    let s2 = stage(&r, "S-2");
    assert_eq!(s2["outcome"], "could_not_run");
    assert!(
        s2["reason"].as_str().unwrap().contains("status 3"),
        "{}",
        s2["reason"]
    );
    assert_eq!(fx.calls("s2"), 1, "an exit is not retried");
    assert_eq!(verdict_of(&r), "human_needed");
    assert_eq!(r.exit, 3);
}

#[test]
fn stage_invalid_then_valid_answer_is_retried_once_with_errors_and_first_answer() {
    let fx = Fx::new("retry");
    fx.skip_s1();
    fx.put("s2.1", &wrap_text("here is my review, no JSON in it"));
    fx.script(
        "s2.2",
        &answer(vec![fnd("f-late", "should_fix", "src/lib.rs", 1)]),
    );
    fx.script("verify", &verdict("confirmed"));
    let r = fx.run();
    assert_eq!(fx.calls("s2"), 2, "one retry, in a new process");
    assert_eq!(stage(&r, "S-2")["outcome"], "ran");
    finding(&r, "f-late");
    let retry = fx.prompt("s2", 2);
    assert!(
        retry.contains("Your previous answer was invalid"),
        "{retry}"
    );
    assert!(retry.contains("not a JSON document"), "{retry}");
    assert!(
        retry.contains("here is my review, no JSON in it"),
        "{retry}"
    );
    assert!(
        retry.contains("quoted as data") && retry.contains("<<<DATA-"),
        "the first answer is fenced data: {retry}"
    );
}

#[test]
fn stage_invalid_twice_is_could_not_run() {
    let fx = Fx::new("twice");
    fx.skip_s1();
    let bad = answer(vec![json!({
        "severity": "catastrophic", "category": "correctness",
        "summary": "bad tier", "evidence": [{"file": "a", "line": 1}]
    })]);
    fx.script("s2.1", &bad);
    fx.script("s2.2", &bad);
    let r = fx.run();
    let s2 = stage(&r, "S-2");
    assert_eq!(s2["outcome"], "could_not_run");
    let why = s2["reason"].as_str().unwrap();
    assert!(
        why.contains("after one retry") && why.contains("severity"),
        "{why}"
    );
    assert_eq!(fx.calls("s2"), 2, "exactly one retry, never a third try");
    assert_eq!(verdict_of(&r), "human_needed");
}

#[test]
fn stage_finding_without_evidence_is_dropped_and_counted() {
    let fx = Fx::new("noev");
    fx.skip_s1();
    let bare = json!({"severity":"must_fix","category":"correctness","summary":"vague worry"});
    fx.script(
        "s2",
        &answer(vec![bare, fnd("f-real", "should_fix", "src/lib.rs", 1)]),
    );
    fx.script("verify", &verdict("confirmed"));
    let r = fx.run();
    assert_eq!(r.result["findings"].as_array().unwrap().len(), 1);
    finding(&r, "f-real");
    let report: Value = serde_json::from_str(
        &fs::read_to_string(
            fx.paths
                .reviews_dir()
                .join(&r.run_id)
                .join("stages/S-2.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(report["dropped_without_evidence"], 1);
    assert_eq!(
        verdict_of(&r),
        "passed",
        "an evidence-free must_fix never blocks"
    );
}

#[test]
fn stage_timeout_is_could_not_run() {
    let fx = Fx::new("timeout");
    fx.settings(json!({"skip_without_requirements": true, "limits": {"wall_seconds": 1}}));
    fx.put("s2.hang", "");
    let started = Instant::now();
    let r = fx.run();
    assert!(started.elapsed() < Duration::from_secs(30));
    let s2 = stage(&r, "S-2");
    assert_eq!(s2["outcome"], "could_not_run");
    assert!(s2["reason"].as_str().unwrap().contains("timed out"), "{s2}");
}

#[test]
fn stage_s1_shells_out_to_vibe_spec_and_fences_the_requirement() {
    let fx = Fx::new("s1");
    git(&fx.repo, &["checkout", "-q", "feature"]);
    let doc = "docs/spec/features/login/product.md";
    fs::create_dir_all(fx.repo.join("docs/spec/features/login")).unwrap();
    fs::write(
        fx.repo.join(doc),
        "# Login\nThe user MUST be locked out after five tries.\n",
    )
    .unwrap();
    git(&fx.repo, &["add", "-A"]);
    git(&fx.repo, &["commit", "-q", "-m", "add the spec"]);
    let spec = fx.bin.join("vibe-spec");
    fs::write(
        &spec,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" >\"$VIBE_FAKEHOST_DIR/spec.args\"\nprintf '%s\\n' '{{\"v\":1,\"feature\":\"login\",\"layer\":\"fallback\",\"docs\":[{{\"kind\":\"product\",\"path\":\"{doc}\"}}]}}'\n"
        ),
    )
    .unwrap();
    let mut perm = fs::metadata(&spec).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut perm, 0o755);
    fs::set_permissions(&spec, perm).unwrap();
    let req = json!({
        "findings": [{
            "id": "f-lockout", "severity": "must_fix", "category": "requirement",
            "summary": "no lockout after five tries",
            "evidence": [{"file": "src/lib.rs", "line": 1}]
        }],
        "human_checks": ["Check the lockout message wording in the app"]
    });
    fx.script("s1", &req);
    fx.script("verify", &verdict("disputed"));
    let r = fx
        .run_with(&Opts {
            feature: Some("login"),
            ..Opts::default()
        })
        .unwrap();
    let args = fs::read_to_string(fx.host.join("spec.args")).unwrap();
    assert_eq!(
        args.lines().collect::<Vec<_>>(),
        ["feature", "login", "--json"]
    );
    let p = fx.prompt("s1", 1);
    assert!(p.contains("locked out after five tries"), "{p}");
    assert!(p.contains("<<<DATA-1 requirement"), "fenced as data: {p}");
    assert_eq!(stage(&r, "S-1")["outcome"], "ran");
    assert_eq!(finding(&r, "f-lockout")["category"], "requirement");
    // A requirement only a human can settle keeps the run from passing.
    assert_eq!(verdict_of(&r), "human_needed");
    assert!(r.reason.as_deref().unwrap().contains("human check"));
}

#[test]
fn stage_s1_without_requirements_follows_the_settings() {
    // Not resolvable (no vibe-spec on PATH), settings do not allow a skip.
    let fx = Fx::new("s1-missing");
    let r = fx
        .run_with(&Opts {
            feature: Some("login"),
            ..Opts::default()
        })
        .unwrap();
    let s1 = stage(&r, "S-1");
    assert_eq!(s1["outcome"], "could_not_run", "{s1}");
    assert!(s1["reason"].as_str().unwrap().contains("vibe-spec"), "{s1}");
    assert_eq!(verdict_of(&r), "human_needed");
    assert_eq!(fx.calls("s1"), 0, "no requirements, no S-1 agent");

    // The same, with the settings allowing the skip.
    let fx = Fx::new("s1-skip");
    fx.skip_s1();
    let r = fx
        .run_with(&Opts {
            feature: Some("login"),
            ..Opts::default()
        })
        .unwrap();
    let s1 = stage(&r, "S-1");
    assert_eq!(s1["outcome"], "skipped");
    assert_eq!(s1["reason"], "no requirements");
    assert_eq!(verdict_of(&r), "passed");
}

#[test]
fn stage_s1_vibe_spec_refusal_is_no_requirements() {
    let fx = Fx::new("s1-refuse");
    let spec = fx.bin.join("vibe-spec");
    fs::write(&spec, "#!/bin/sh\necho 'no such feature' >&2\nexit 1\n").unwrap();
    let mut perm = fs::metadata(&spec).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut perm, 0o755);
    fs::set_permissions(&spec, perm).unwrap();
    match resolve_requirements(&fx.repo, Some("login"), &fx.vars()) {
        Requirements::Missing(why) => assert!(why.contains("no such feature"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        resolve_requirements(&fx.repo, None, &fx.vars()),
        Requirements::NoFeature
    );
    assert!(matches!(
        resolve_requirements(&fx.repo, Some("-rf"), &fx.vars()),
        Requirements::Missing(_)
    ));
}

#[test]
fn stage_s1_ignores_doc_paths_outside_the_repo() {
    let fx = Fx::new("s1-escape");
    fs::write(fx.base.join("outside.md"), "SECRET OUTSIDE TEXT").unwrap();
    let spec = fx.bin.join("vibe-spec");
    fs::write(
        &spec,
        "#!/bin/sh\nprintf '%s\\n' '{\"v\":1,\"docs\":[{\"kind\":\"product\",\"path\":\"../outside.md\"},{\"kind\":\"design\",\"path\":\"/etc/hostname\"}]}'\n",
    )
    .unwrap();
    let mut perm = fs::metadata(&spec).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut perm, 0o755);
    fs::set_permissions(&spec, perm).unwrap();
    assert!(matches!(
        resolve_requirements(&fx.repo, Some("login"), &fx.vars()),
        Requirements::Missing(_)
    ));
}

#[test]
fn stage_unwrap_answer_handles_the_claude_wrapper_in_one_place() {
    let inner = r#"{"findings":[]}"#;
    let wrapped = json!({"type":"result","result": inner}).to_string();
    assert_eq!(
        unwrap_answer("claude", &wrapped).unwrap(),
        json!({"findings":[]})
    );
    let fenced = json!({"type":"result","result": format!("```json\n{inner}\n```")}).to_string();
    assert_eq!(
        unwrap_answer("claude", &fenced).unwrap(),
        json!({"findings":[]})
    );
    let events = json!([{"type":"system"},{"type":"result","result": inner}]).to_string();
    assert_eq!(
        unwrap_answer("claude", &events).unwrap(),
        json!({"findings":[]})
    );
    assert!(unwrap_answer("claude", "plain text").is_err());
    let err = json!({"type":"result","is_error":true,"subtype":"error_max_turns"}).to_string();
    assert!(
        unwrap_answer("claude", &err)
            .unwrap_err()
            .contains("error_max_turns")
    );
    // Other hosts print the answer itself.
    assert_eq!(
        unwrap_answer("codex", inner).unwrap(),
        json!({"findings":[]})
    );
}

// --------------------------------------------------------------- verifiers

fn raise(fx: &Fx, findings: Vec<Value>) {
    fx.script("s2", &answer(findings));
}

#[test]
fn stage_verifier_disproves_finding_and_it_leaves_the_report() {
    let fx = Fx::new("reject");
    fx.skip_s1();
    raise(&fx, vec![fnd("f-wrong", "must_fix", "src/lib.rs", 1)]);
    fx.script("verify", &verdict("rejected"));
    let r = fx.run();
    assert!(r.result["findings"].as_array().unwrap().is_empty());
    assert_eq!(r.result["rejected"][0]["id"], "f-wrong");
    assert_eq!(verdict_of(&r), "passed");
    let report =
        fs::read_to_string(fx.paths.reviews_dir().join(&r.run_id).join("report.md")).unwrap();
    assert!(
        !report.contains("f-wrong"),
        "rejected findings stay out of report.md"
    );
}

#[test]
fn stage_verifier_unsure_is_disputed_with_its_check_and_does_not_block() {
    let fx = Fx::new("dispute");
    fx.skip_s1();
    raise(&fx, vec![fnd("f-maybe", "must_fix", "src/lib.rs", 1)]);
    fx.script("verify", &verdict("disputed"));
    let r = fx.run();
    let f = finding(&r, "f-maybe");
    assert_eq!(f["verdict"], "disputed");
    assert_eq!(f["check"], "check for disputed");
    assert_eq!(verdict_of(&r), "passed");
}

#[test]
fn stage_verifier_confirms_and_can_rerate_and_acknowledge() {
    let fx = Fx::new("confirm");
    fx.skip_s1();
    raise(
        &fx,
        vec![
            fnd("f-block", "must_fix", "src/lib.rs", 1),
            fnd("f-known", "must_fix", "src/extra.rs", 1),
            fnd("f-lower", "must_fix", "src/extra.rs", 1),
        ],
    );
    fx.script("verify@f-block", &verdict("confirmed"));
    fx.script(
        "verify@f-known",
        &json!({"verdict": "confirmed", "acknowledged": true}),
    );
    fx.script(
        "verify@f-lower",
        &json!({"verdict": "confirmed", "severity": "could_fix"}),
    );
    let r = fx.run();
    assert_eq!(finding(&r, "f-block")["verdict"], "confirmed");
    assert_eq!(finding(&r, "f-known")["acknowledged"], true);
    assert_eq!(finding(&r, "f-lower")["severity"], "could_fix");
    assert_eq!(verdict_of(&r), "gaps_found");
    assert_eq!(r.exit, 1);
}

#[test]
fn stage_must_fix_that_cannot_be_verified_makes_its_stage_could_not_run() {
    let fx = Fx::new("unverifiable");
    fx.skip_s1();
    raise(&fx, vec![fnd("f-hard", "must_fix", "src/lib.rs", 1)]);
    fx.put("verify.exit", "3");
    let r = fx.run();
    let s2 = stage(&r, "S-2");
    assert_eq!(s2["outcome"], "could_not_run", "{}", r.result);
    assert!(s2["reason"].as_str().unwrap().contains("must_fix"));
    let f = finding(&r, "f-hard");
    assert_eq!(f["verdict"], "disputed");
    assert_eq!(f["check"], "could not be verified");
    assert_eq!(verdict_of(&r), "human_needed");
    assert_eq!(r.exit, 3);
}

#[test]
fn stage_lower_severity_that_cannot_be_verified_is_disputed_and_the_stage_ran() {
    let fx = Fx::new("unverifiable-low");
    fx.skip_s1();
    raise(&fx, vec![fnd("f-soft", "should_fix", "src/lib.rs", 1)]);
    fx.put("verify.exit", "3");
    let r = fx.run();
    assert_eq!(stage(&r, "S-2")["outcome"], "ran");
    let f = finding(&r, "f-soft");
    assert_eq!(f["verdict"], "disputed");
    assert_eq!(f["check"], "could not be verified");
    assert_eq!(verdict_of(&r), "passed");
}

#[test]
fn stage_blocking_tier_should_fix_that_cannot_be_verified_fails_closed() {
    let fx = Fx::new("unverifiable-should-blocking");
    fx.settings(json!({
        "skip_without_requirements": true,
        "blocking_tiers": ["must_fix", "should_fix"],
    }));
    raise(&fx, vec![fnd("f-soft", "should_fix", "src/lib.rs", 1)]);
    fx.put("verify.exit", "3");
    let r = fx.run();
    let s2 = stage(&r, "S-2");
    assert_eq!(s2["outcome"], "could_not_run", "{}", r.result);
    assert!(s2["reason"].as_str().unwrap().contains("should_fix"));
    let f = finding(&r, "f-soft");
    assert_eq!(f["verdict"], "disputed");
    assert_eq!(f["check"], "could not be verified");
    assert_ne!(verdict_of(&r), "passed");
}

#[test]
fn stage_could_fix_that_cannot_be_verified_stays_disputed_under_wider_tiers() {
    let fx = Fx::new("unverifiable-could-blocking");
    fx.settings(json!({
        "skip_without_requirements": true,
        "blocking_tiers": ["must_fix", "should_fix"],
    }));
    raise(&fx, vec![fnd("f-nit", "could_fix", "src/lib.rs", 1)]);
    fx.put("verify.exit", "3");
    let r = fx.run();
    assert_eq!(stage(&r, "S-2")["outcome"], "ran", "{}", r.result);
    assert_eq!(finding(&r, "f-nit")["verdict"], "disputed");
    assert_eq!(verdict_of(&r), "passed");
}

#[test]
fn stage_verifier_answer_is_retried_once_and_then_fails_closed() {
    let fx = Fx::new("verify-invalid");
    fx.skip_s1();
    raise(&fx, vec![fnd("f-hard", "must_fix", "src/lib.rs", 1)]);
    // A disputed verdict with no check is invalid: the retry hears why.
    fx.script("verify", &json!({"verdict": "disputed"}));
    let r = fx.run();
    assert_eq!(fx.calls("verify"), 2);
    assert!(fx.prompt("verify", 2).contains("needs a check"));
    assert_eq!(stage(&r, "S-2")["outcome"], "could_not_run");
}

fn finding_set(n: usize, severity: &str) -> Vec<Value> {
    (0..n)
        .map(|i| fnd(&format!("f-{severity}-{i}"), severity, "src/lib.rs", 1))
        .collect()
}

#[test]
fn stage_verifiers_never_exceed_the_limit() {
    // Population guard first: the default allows 4, and six findings overlap.
    let fx = Fx::new("parallel-default");
    fx.skip_s1();
    raise(&fx, finding_set(6, "should_fix"));
    fx.script("verify", &verdict("confirmed"));
    fx.put("delay.verify", "1.5");
    let r = fx.run();
    assert_eq!(fx.calls("verify"), 6);
    let max = fx.max_concurrency();
    assert!(
        (3..=4).contains(&max),
        "default fans out to at most 4, saw {max}"
    );
    assert_eq!(verdict_of(&r), "passed");

    // A lower limit from the settings holds.
    let fx = Fx::new("parallel-two");
    fx.settings(json!({"skip_without_requirements": true, "limits": {"verifiers_parallel": 2}}));
    raise(&fx, finding_set(5, "should_fix"));
    fx.script("verify", &verdict("confirmed"));
    fx.put("delay.verify", "1.5");
    fx.run();
    assert_eq!(fx.calls("verify"), 5);
    assert_eq!(fx.max_concurrency(), 2);
}

#[test]
fn stage_verifiers_start_highest_severity_first() {
    let fx = Fx::new("order");
    fx.settings(json!({"skip_without_requirements": true, "limits": {"verifiers_parallel": 1}}));
    raise(
        &fx,
        vec![
            fnd("f-c", "could_fix", "src/lib.rs", 1),
            fnd("f-s", "should_fix", "src/lib.rs", 1),
            fnd("f-m", "must_fix", "src/lib.rs", 1),
        ],
    );
    for id in ["f-c", "f-s", "f-m"] {
        fx.script(&format!("verify@{id}"), &verdict("confirmed"));
    }
    fx.run();
    let verifies: Vec<String> = fx
        .lines("starts.log")
        .into_iter()
        .filter(|k| k.starts_with("verify@"))
        .collect();
    assert_eq!(verifies, ["verify@f-m", "verify@f-s", "verify@f-c"]);
}

#[test]
fn stage_findings_cap_leaves_the_lowest_severities_unverified() {
    let fx = Fx::new("cap");
    fx.settings(json!({"skip_without_requirements": true, "findings_cap": 2}));
    let mut findings = finding_set(2, "could_fix");
    findings.extend(finding_set(2, "should_fix"));
    raise(&fx, findings);
    fx.script("verify", &verdict("confirmed"));
    let r = fx.run();
    assert_eq!(fx.calls("verify"), 2, "only the cap is verified");
    for i in 0..2 {
        assert_eq!(
            finding(&r, &format!("f-should_fix-{i}"))["verdict"],
            "confirmed"
        );
        let low = finding(&r, &format!("f-could_fix-{i}"));
        assert_eq!(low["verdict"], "disputed");
        assert_eq!(low["check"], "not verified: findings cap");
    }
    assert_eq!(verdict_of(&r), "passed");
}

#[test]
fn stage_findings_cap_fails_closed_for_a_must_fix_past_it() {
    let fx = Fx::new("cap-must");
    fx.settings(json!({"skip_without_requirements": true, "findings_cap": 1}));
    raise(&fx, finding_set(2, "must_fix"));
    fx.script("verify", &verdict("rejected"));
    let r = fx.run();
    assert_eq!(stage(&r, "S-2")["outcome"], "could_not_run");
    assert_eq!(verdict_of(&r), "human_needed");
}

#[test]
fn stage_findings_cap_fails_closed_for_a_blocking_tier_should_fix_past_it() {
    let fx = Fx::new("cap-should-blocking");
    fx.settings(json!({
        "skip_without_requirements": true,
        "findings_cap": 1,
        "blocking_tiers": ["must_fix", "should_fix"],
    }));
    raise(&fx, finding_set(2, "should_fix"));
    fx.script("verify", &verdict("rejected"));
    let r = fx.run();
    let s2 = stage(&r, "S-2");
    assert_eq!(s2["outcome"], "could_not_run", "{}", r.result);
    assert!(s2["reason"].as_str().unwrap().contains("should_fix"));
    assert_ne!(verdict_of(&r), "passed");
}

#[test]
fn stage_findings_cap_with_default_tiers_leaves_should_fix_disputed_and_can_pass() {
    let fx = Fx::new("cap-should-default");
    fx.settings(json!({"skip_without_requirements": true, "findings_cap": 1}));
    raise(&fx, finding_set(2, "should_fix"));
    fx.script("verify", &verdict("confirmed"));
    let r = fx.run();
    assert_eq!(stage(&r, "S-2")["outcome"], "ran", "{}", r.result);
    let capped = r.result["findings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["check"] == "not verified: findings cap")
        .count();
    assert_eq!(capped, 1);
}

// --------------------------------------------------------------------- run

#[test]
fn run_capability_gap_names_it_and_starts_no_process() {
    let fx = Fx::new("gap");
    fx.skip_s1();
    let r = fx
        .run_with(&Opts {
            host: "opencode",
            ..Opts::default()
        })
        .unwrap();
    for id in ["S-1", "S-2", "S-3"] {
        let s = stage(&r, id);
        assert_eq!(s["outcome"], "could_not_run", "{id}");
        assert!(
            s["reason"].as_str().unwrap().contains("tool restriction"),
            "{id}"
        );
    }
    assert!(!fx.host.join("marker").exists(), "a process started");
    assert_eq!(verdict_of(&r), "human_needed");
    assert_eq!(r.exit, 3);
}

#[test]
fn run_unchanged_candidate_returns_the_existing_run_and_starts_no_agent() {
    let fx = Fx::new("existing");
    fx.skip_s1();
    let first = fx.run();
    let starts = fx.lines("starts.log").len();
    assert!(starts > 0);
    let again = fx.run();
    assert!(again.existing);
    assert_eq!(again.run_id, first.run_id);
    assert_eq!(fx.lines("starts.log").len(), starts, "no agent started");
    assert_eq!(again.exit, first.exit);
    assert_eq!(again.result["verdict"], first.result["verdict"]);
    // A changed candidate is a new run.
    fs::write(fx.repo.join("src/lib.rs"), "pub fn one() { /* again */ }\n").unwrap();
    let third = fx.run();
    assert!(!third.existing);
    assert_ne!(third.run_id, first.run_id);
}

#[test]
fn run_a_failed_stage_is_retried_on_the_unchanged_tree_once_the_host_works() {
    let fx = Fx::new("retry-after-failure");
    fx.skip_s1();
    fx.put("s2.exit", "3");
    let first = fx.run();
    assert_eq!(verdict_of(&first), "human_needed");
    fs::remove_file(fx.host.join("s2.exit")).unwrap();
    let starts = fx.lines("starts.log").len();
    let second = fx.run();
    assert!(!second.existing, "an incomplete run is not reused");
    assert_ne!(second.run_id, first.run_id);
    assert!(fx.lines("starts.log").len() > starts, "an agent started");
    assert_eq!(verdict_of(&second), "passed", "{}", second.result);
    assert_eq!(second.exit, 0);
    let third = fx.run();
    assert!(third.existing, "the complete run is reused");
    assert_eq!(third.run_id, second.run_id);
}

#[test]
fn run_continue_starts_a_new_run_even_when_a_reusable_one_exists() {
    let fx = Fx::new("continue-fresh");
    fx.skip_s1();
    let first = fx.run();
    assert_eq!(verdict_of(&first), "passed");
    let starts = fx.lines("starts.log").len();
    let again = fx
        .run_with(&Opts {
            explicit: true,
            ..Opts::default()
        })
        .unwrap();
    assert!(!again.existing);
    assert_ne!(again.run_id, first.run_id);
    assert!(fx.lines("starts.log").len() > starts, "an agent started");
}

#[test]
fn run_a_run_for_another_host_or_feature_is_not_reused() {
    let fx = Fx::new("other-host-feature");
    fx.skip_s1();
    let first = fx.run_with(&Opts::default()).unwrap();
    let other_host = fx
        .run_with(&Opts {
            host: "opencode",
            ..Opts::default()
        })
        .unwrap();
    assert!(!other_host.existing);
    assert_ne!(other_host.run_id, first.run_id);
    let other_feature = fx
        .run_with(&Opts {
            feature: Some("login"),
            ..Opts::default()
        })
        .unwrap();
    assert!(!other_feature.existing);
    assert_ne!(other_feature.run_id, first.run_id);
}

#[test]
fn run_existing_run_with_record_writes_evidence_from_the_stored_verdict() {
    let fx = Fx::new("existing-record");
    fx.skip_s1();
    let first = fx.run();
    let ev = fx.paths.evidence_dir().join("feature-login.md");
    assert!(!ev.exists());
    let again = fx
        .run_with(&Opts {
            record: Some(EvidenceTarget::Feature("login".into())),
            ..Opts::default()
        })
        .unwrap();
    assert!(again.existing);
    let text = fs::read_to_string(&ev).unwrap();
    assert!(text.contains("verdict: passed"), "{text}");
    assert!(text.contains(&format!("run: {}", first.run_id)), "{text}");
}

fn rev_parse(root: &Path, rev: &str) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["rev-parse", rev])
        .output()
        .unwrap();
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

#[test]
fn run_a_run_made_against_another_base_is_not_reused_and_record_uses_the_new_run() {
    let fx = Fx::new("other-base");
    fx.skip_s1();
    fs::write(fx.repo.join("src/extra.rs"), "pub fn two() { /* x */ }\n").unwrap();
    git(&fx.repo, &["add", "-A"]);
    git(&fx.repo, &["commit", "-q", "-m", "second change"]);
    let narrow = fx
        .run_with(&Opts {
            base: "HEAD~1",
            ..Opts::default()
        })
        .unwrap();
    assert!(!narrow.existing);
    let calls = fx.calls("s2");
    let ev = fx.paths.evidence_dir().join("feature-login.md");
    let wide = fx
        .run_with(&Opts {
            record: Some(EvidenceTarget::Feature("login".into())),
            ..Opts::default()
        })
        .unwrap();
    assert!(!wide.existing, "a wider base must not reuse the narrow run");
    assert_ne!(wide.run_id, narrow.run_id);
    assert!(fx.calls("s2") > calls, "a new agent run started");
    let text = fs::read_to_string(&ev).unwrap();
    assert!(text.contains(&format!("run: {}", wide.run_id)), "{text}");
    assert!(!text.contains(&narrow.run_id), "{text}");
}

#[test]
fn run_the_same_base_by_ref_or_by_sha_reuses_the_run() {
    let fx = Fx::new("same-base");
    fx.skip_s1();
    let first = fx.run();
    let sha = rev_parse(&fx.repo, "main");
    let again = fx
        .run_with(&Opts {
            base: Box::leak(sha.into_boxed_str()),
            ..Opts::default()
        })
        .unwrap();
    assert!(again.existing);
    assert_eq!(again.run_id, first.run_id);
}

#[test]
fn run_candidate_that_changes_during_the_review_is_stale_not_passed() {
    let fx = Fx::new("stale");
    fx.skip_s1();
    fx.put(
        "touch.s2",
        &fx.repo.join("src/extra.rs").display().to_string(),
    );
    let r = fx.run();
    assert_eq!(verdict_of(&r), "human_needed");
    assert!(
        r.reason.as_deref().unwrap().starts_with("stale"),
        "{:?}",
        r.reason
    );
    assert_eq!(r.exit, 3);
}

#[test]
fn run_scratch_copies_live_outside_the_repo_and_are_removed() {
    let fx = Fx::new("scratch");
    fx.skip_s1();
    raise(&fx, vec![fnd("f-a", "should_fix", "src/lib.rs", 1)]);
    fx.script("verify", &verdict("confirmed"));
    fx.run();
    let cwds = fx.lines("cwd.log");
    assert!(cwds.len() >= 2, "{cwds:?}");
    for c in &cwds {
        assert!(!c.starts_with(fx.repo.to_str().unwrap()), "{c}");
        assert!(c.starts_with(fx.state.to_str().unwrap()), "{c}");
        assert!(!Path::new(c).exists(), "scratch {c} was not removed");
    }
    let listing = Command::new("git")
        .arg("-C")
        .arg(&fx.repo)
        .args(["worktree", "list", "--porcelain"])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&listing.stdout);
    assert_eq!(text.matches("worktree ").count(), 1, "{text}");
}

#[test]
fn run_writes_each_stage_report_and_progress_marks_findings_pending() {
    let fx = Fx::new("progress");
    fx.skip_s1();
    raise(&fx, vec![fnd("f-slow", "should_fix", "src/lib.rs", 1)]);
    fx.script("verify", &verdict("confirmed"));
    fx.put("delay.verify", "2.5");
    let reviews = fx.paths.reviews_dir();
    let paths = fx.paths.clone();
    let vars = fx.vars();
    let handle = std::thread::spawn(move || {
        let cx = Context {
            paths: &paths,
            env: &NoEnv,
            vars,
        };
        execute(
            &cx,
            &Options {
                host: Some("claude"),
                base: Some("main"),
                worktrees: &[],
                feature: None,
                record: None,
                explicit: false,
            },
            &|_, _| {},
        )
        .unwrap()
    });
    let store = Store::new(&fx.paths);
    let started = Instant::now();
    let mut seen: Option<Value> = None;
    while started.elapsed() < Duration::from_secs(30) {
        if let Ok(ids) = store.list_runs()
            && let Some(id) = ids.first()
            && let Ok(st) = store.status(id)
            && st["counts"]["pending"] == 1
        {
            seen = Some(st);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let st = seen.expect("never saw a pending finding");
    assert_eq!(st["state"], "running");
    assert!(
        st["verdict"].is_null(),
        "no verdict while findings are pending"
    );
    assert_eq!(st["findings"][0]["verdict"], "pending");
    // Progress is published as soon as S-2 raises its finding, so the poll may
    // land before S-3's skip is recorded: S-1 and S-2 must be there, S-3 may be.
    let ids: Vec<&str> = st["stages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["id"].as_str().unwrap())
        .collect();
    assert!(
        ids == ["S-1", "S-2"] || ids == ["S-1", "S-2", "S-3"],
        "stages done so far, in order: {ids:?}"
    );
    let r = handle.join().unwrap();
    for id in ["S-1", "S-2", "S-3"] {
        assert!(
            reviews
                .join(&r.run_id)
                .join(format!("stages/{id}.json"))
                .is_file()
        );
    }
    assert_eq!(r.result["findings"][0]["verdict"], "confirmed");
}

#[test]
fn run_dismissed_finding_is_not_raised_again() {
    let fx = Fx::new("dismissed");
    fx.skip_s1();
    raise(&fx, vec![fnd("f-old", "should_fix", "src/lib.rs", 1)]);
    fx.script("verify", &verdict("confirmed"));
    let opts = || Opts {
        feature: Some("login"),
        ..Opts::default()
    };
    let first = fx.run_with(&opts()).unwrap();
    finding(&first, "f-old");
    Store::new(&fx.paths).dismiss("login", "f-old").unwrap();
    fs::write(fx.repo.join("src/lib.rs"), "pub fn one() { /* worse */ }\n").unwrap();
    raise(
        &fx,
        vec![
            fnd("f-old", "should_fix", "src/lib.rs", 1),
            fnd("f-new", "should_fix", "src/lib.rs", 1),
        ],
    );
    let second = fx.run_with(&opts()).unwrap();
    finding(&second, "f-new");
    assert!(
        second.result["findings"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["id"] != "f-old")
    );
    let report: Value = serde_json::from_str(
        &fs::read_to_string(
            fx.paths
                .reviews_dir()
                .join(&second.run_id)
                .join("stages/S-2.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(report["dropped_dismissed"], 1);
    // The earlier finding was carried into the reviewer's brief with its state.
    assert!(fx.prompt("s2", 2).contains("[dismissed]"));
}

/// Run 1 raises `f-old`, it is dismissed, run 2 omits it, and run 3 starts
/// from a prior that no longer holds it.
fn dismissed_then_dropped_by_run_two(fx: &Fx) {
    fx.skip_s1();
    raise(fx, vec![fnd("f-old", "should_fix", "src/lib.rs", 1)]);
    fx.script("verify", &verdict("confirmed"));
    let opts = Opts {
        feature: Some("login"),
        ..Opts::default()
    };
    finding(&fx.run_with(&opts).unwrap(), "f-old");
    Store::new(&fx.paths).dismiss("login", "f-old").unwrap();
    fs::write(fx.repo.join("src/lib.rs"), "pub fn one() { /* two */ }\n").unwrap();
    raise(fx, vec![]);
    let second = fx.run_with(&opts).unwrap();
    assert!(second.result["findings"].as_array().unwrap().is_empty());
    fs::write(fx.repo.join("src/lib.rs"), "pub fn one() { /* three */ }\n").unwrap();
}

#[test]
fn run_dismissal_survives_a_run_that_dropped_the_finding() {
    let fx = Fx::new("dismiss-persists");
    dismissed_then_dropped_by_run_two(&fx);
    raise(
        &fx,
        vec![
            fnd("f-old", "should_fix", "src/lib.rs", 1),
            fnd("f-new", "should_fix", "src/lib.rs", 1),
        ],
    );
    let third = fx
        .run_with(&Opts {
            feature: Some("login"),
            ..Opts::default()
        })
        .unwrap();
    finding(&third, "f-new");
    assert!(
        third.result["findings"]
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["id"] != "f-old")
    );
    let report: Value = serde_json::from_str(
        &fs::read_to_string(
            fx.paths
                .reviews_dir()
                .join(&third.run_id)
                .join("stages/S-2.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(report["dropped_dismissed"], 1);
}

#[test]
fn run_worse_flag_reraises_a_dismissal_the_latest_run_dropped() {
    let fx = Fx::new("dismiss-persists-worse");
    dismissed_then_dropped_by_run_two(&fx);
    let mut worse = fnd("f-old", "should_fix", "src/lib.rs", 1);
    worse["worse"] = json!(true);
    raise(&fx, vec![worse]);
    let third = fx
        .run_with(&Opts {
            feature: Some("login"),
            ..Opts::default()
        })
        .unwrap();
    assert_eq!(finding(&third, "f-old")["verdict"], "confirmed");
}

#[test]
fn run_brief_lists_a_dismissed_id_absent_from_the_latest_run() {
    let fx = Fx::new("dismiss-brief");
    dismissed_then_dropped_by_run_two(&fx);
    raise(&fx, vec![]);
    fx.run_with(&Opts {
        feature: Some("login"),
        ..Opts::default()
    })
    .unwrap();
    let p = fx.prompt("s2", 3);
    assert!(p.contains("Dismissed ids: f-old"), "{p}");
    assert!(
        !p.contains("[dismissed]"),
        "latest run held no findings: {p}"
    );
}

#[test]
fn run_refuses_before_any_work_on_an_undetermined_host() {
    let fx = Fx::new("nohost");
    let cx = Context {
        paths: &fx.paths,
        env: &NoEnv,
        vars: fx.vars(),
    };
    let err = execute(
        &cx,
        &Options {
            host: None,
            base: Some("main"),
            worktrees: &[],
            feature: None,
            record: None,
            explicit: false,
        },
        &|_, _| {},
    )
    .unwrap_err();
    assert!(matches!(err, RunError::Usage(_)), "{err}");
    assert!(err.message().contains("claude"), "{err}");
    assert!(fx.lines("starts.log").is_empty());
    assert!(
        Store::new(&fx.paths).list_runs().unwrap().is_empty(),
        "no run for a refusal"
    );
}

#[test]
fn every_brief_carries_the_diff_and_the_cut_is_reported() {
    let fx = Fx::new("diff-brief");
    fx.skip_s1();
    fs::write(
        fx.repo.join("src/lib.rs"),
        "pub fn one() { /* worktree_marker */ }\n",
    )
    .unwrap();
    fs::write(fx.repo.join("src/new.rs"), "pub fn untracked_marker() {}\n").unwrap();
    let big: String = (0..4500).map(|i| format!("big_{i}\n")).collect();
    fs::write(fx.repo.join("src/zz_big.txt"), big).unwrap();
    fs::create_dir_all(fx.repo.join(".vibe/run/flow")).unwrap();
    fs::write(fx.repo.join(".vibe/run/flow/noise.txt"), "engine_marker\n").unwrap();
    fx.script(
        "s2",
        &answer(vec![fnd("f-a", "should_fix", "src/lib.rs", 1)]),
    );
    fx.script("verify", &verdict("confirmed"));
    let r = fx.run();
    for p in [fx.prompt("s2", 1), fx.prompt("verify", 1)] {
        assert!(
            p.contains("## The change under review (diff against the branch point)"),
            "{p}"
        );
        assert!(
            p.contains("+pub fn one() { /* worktree_marker */ }"),
            "working tree: {p}"
        );
        assert!(p.contains("+pub fn two() {}"), "committed new file: {p}");
        assert!(
            p.contains("+pub fn untracked_marker() {}"),
            "untracked: {p}"
        );
        assert!(!p.contains("engine_marker"), "engine output: {p}");
        assert!(p.contains("never pre_existing"), "{p}");
        assert!(p.contains("diff cut at 4000 of"), "{p}");
    }
    let report: Value = serde_json::from_str(
        &fs::read_to_string(
            fx.paths
                .reviews_dir()
                .join(&r.run_id)
                .join("stages/S-2.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let note = report["diff_cut"].as_str().unwrap();
    assert!(note.starts_with("diff cut at 4000 of"), "{note}");
}

#[test]
fn run_a_brief_larger_than_arg_max_reaches_the_reviewer_whole() {
    let base = std::env::temp_dir().join(format!(
        "vibe-run-huge-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&base);
    fs::create_dir_all(&base).unwrap();
    let base = fs::canonicalize(&base).unwrap();
    let huge: String = (0..4000)
        .map(|i| format!("huge_{i:05}_{}\n", "z".repeat(600)))
        .collect();
    let repo = make_repo(&base, "repo", &[("src/huge.txt", huge.as_str())]);
    let fx = Fx::around(base, repo);
    fx.skip_s1();
    fx.script(
        "s2",
        &answer(vec![fnd("f-a", "should_fix", "src/lib.rs", 1)]),
    );
    fx.script("verify", &verdict("confirmed"));
    let r = fx.run();
    assert_eq!(stage(&r, "S-2")["outcome"], "ran", "{}", r.result);
    let p = fx.prompt("s2", 1);
    assert!(p.len() > 2_000_000, "brief only {} bytes", p.len());
    assert!(p.contains("+huge_00000_"), "diff head missing");
    assert!(p.contains("+huge_03899_"), "diff tail missing");
    assert!(p.contains("never pre_existing"), "contract missing");
}

#[test]
fn run_dismissed_repeat_marked_worse_is_kept_and_verified() {
    let fx = Fx::new("worse");
    fx.skip_s1();
    raise(&fx, vec![fnd("f-old", "should_fix", "src/lib.rs", 1)]);
    fx.script("verify", &verdict("confirmed"));
    let opts = || Opts {
        feature: Some("login"),
        ..Opts::default()
    };
    let first = fx.run_with(&opts()).unwrap();
    finding(&first, "f-old");
    Store::new(&fx.paths).dismiss("login", "f-old").unwrap();
    fs::write(fx.repo.join("src/lib.rs"), "pub fn one() { /* worse */ }\n").unwrap();
    let mut worse = fnd("f-old", "should_fix", "src/lib.rs", 1);
    worse["worse"] = json!(true);
    raise(
        &fx,
        vec![worse, fnd("f-new", "should_fix", "src/lib.rs", 1)],
    );
    let second = fx.run_with(&opts()).unwrap();
    assert_eq!(finding(&second, "f-old")["verdict"], "confirmed");
    finding(&second, "f-new");
    let report: Value = serde_json::from_str(
        &fs::read_to_string(
            fx.paths
                .reviews_dir()
                .join(&second.run_id)
                .join("stages/S-2.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(report["dropped_dismissed"], 0);
    let told = |n: usize| fx.prompt("verify", n).contains("Earlier dismissal");
    let flagged = (1..=4)
        .filter(|n| fx.host.join(format!("prompt.verify.{n}")).is_file() && told(*n))
        .count();
    assert_eq!(
        flagged, 1,
        "exactly the re-raised finding's verifier is told"
    );
    let o = fx.prompt("s2", 2);
    assert!(o.contains("`worse`") || o.contains("worse"), "{o}");
}

#[test]
fn run_a_worse_flag_on_a_finding_that_was_not_dismissed_changes_nothing() {
    let fx = Fx::new("worse-undismissed");
    fx.skip_s1();
    let mut f = fnd("f-fresh", "should_fix", "src/lib.rs", 1);
    f["worse"] = json!(true);
    raise(&fx, vec![f]);
    fx.script("verify", &verdict("confirmed"));
    let r = fx.run();
    finding(&r, "f-fresh");
    assert!(!fx.prompt("verify", 1).contains("Earlier dismissal"));
}

#[test]
fn run_a_non_boolean_worse_is_a_shape_error() {
    let fx = Fx::new("worse-shape");
    fx.skip_s1();
    let mut f = fnd("f-x", "should_fix", "src/lib.rs", 1);
    f["worse"] = json!("yes");
    raise(&fx, vec![f]);
    fx.script("verify", &verdict("confirmed"));
    let r = fx.run();
    assert!(
        r.result["findings"].as_array().unwrap().is_empty(),
        "{}",
        r.result
    );
}

#[test]
fn run_reviewer_brief_documents_worse() {
    let fx = Fx::new("worse-brief");
    fx.skip_s1();
    let _ = fx.run();
    let p = fx.prompt("s2", 1);
    assert!(p.contains("\"worse\":false"), "{p}");
    assert!(
        p.contains("Set worse to true only when you repeat a dismissed finding under its id because the code got worse"),
        "{p}"
    );
}
