#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(unix)]
//! Two-repo task workspace end to end (#111). Gated by `VIBE_E2E=1`; `VIBE_E2E_REQUIRE=1` turns a
//! missing prerequisite (`git`) into a failure. Everything runs through the real `vibe` binary
//! against two scratch git repositories (one repo-first, one global-first) in a scratch store,
//! with real worktrees. The facts the run proved are written to
//! `target/e2e-evidence/task-two-repo.json`.
mod common;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::Out;
use common::git::{commit_all, git};
use common::ws::Fx;
use serde_json::{Value, json};

const ID: &str = "feat";
/// `task start` waits about a minute for another holder of the workspace lock.
const LOCK_WAIT_CEILING: Duration = Duration::from_secs(150);

fn gate_open() -> bool {
    if std::env::var_os("VIBE_E2E").is_none() {
        eprintln!(
            "skipped: set VIBE_E2E=1 to run the two-repo task proof (real git worktrees; the stale-lock case waits about a minute)"
        );
        return false;
    }
    let git_ok = std::process::Command::new("git")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success());
    if !git_ok {
        assert!(
            std::env::var_os("VIBE_E2E_REQUIRE").is_none(),
            "VIBE_E2E_REQUIRE=1 but `git` is not on PATH"
        );
        eprintln!("skipped: `git` not on PATH");
        return false;
    }
    true
}

/// The facts the run proved, in the order they were asserted.
#[derive(Default)]
struct Facts(Vec<String>);

impl Facts {
    fn check(&mut self, name: &str, cond: bool, detail: impl FnOnce() -> String) {
        assert!(cond, "{name}: {}", detail());
        self.0.push(name.to_string());
    }
}

fn flow(fx: &Fx, ws: &Path, args: &[&str]) -> Out {
    let mut argv = vec!["flow", "--root", ws.to_str().unwrap()];
    argv.extend_from_slice(args);
    fx.vibe(&fx.plain_dir(), &argv)
}

fn cursor_state(ws: &Path) -> String {
    let text = fs::read_to_string(ws.join(".vibe/run/flow/state.json")).unwrap();
    let doc: Value = serde_json::from_str(&text).unwrap();
    format!(
        "{}.{}",
        doc["flow"].as_str().unwrap(),
        doc["phase"].as_str().unwrap()
    )
}

fn detail(out: &Out) -> String {
    format!("exit {}\n{}\n{}", out.code, out.text(), out.stderr)
}

fn status_json(fx: &Fx, id: &str) -> (i32, Value) {
    let out = fx.vibe(&fx.plain_dir(), &["task", "status", id, "--json"]);
    let doc: Value = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("status --json: {e}\n{}", detail(&out)));
    (out.code, doc["workspaces"][0].clone())
}

fn entry_state(fx: &Fx, id: &str) -> Option<String> {
    fx.registry()["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == id)
        .map(|e| e["state"].as_str().unwrap().to_string())
}

fn commits(dir: &Path) -> BTreeSet<String> {
    git(dir, &["rev-list", "HEAD"])
        .lines()
        .map(str::to_string)
        .collect()
}

fn has_object(repo: &Path, sha: &str) -> bool {
    std::process::Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["cat-file", "-e", &format!("{sha}^{{commit}}")])
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap()
        .status
        .success()
}

fn write_evidence(facts: &Facts, extra: Value) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/e2e-evidence");
    fs::create_dir_all(&dir).unwrap();
    let version = std::process::Command::new(env!("CARGO_BIN_EXE_vibe"))
        .arg("--version")
        .output()
        .unwrap();
    let doc = json!({
        "v": 1,
        "test": "two_repo_task_runs_to_ship_gate",
        "timestamp": vibe_flow::cursor::now_utc_seconds(),
        "binary_version": String::from_utf8_lossy(&version.stdout).trim(),
        "facts": facts.0,
        "details": extra,
    });
    let path = dir.join("task-two-repo.json");
    fs::write(&path, serde_json::to_string_pretty(&doc).unwrap() + "\n").unwrap();
    path
}

#[test]
fn two_repo_task_runs_to_ship_gate() {
    if !gate_open() {
        return;
    }
    let mut f = Facts::default();
    let fx = Fx::new("e2e-task");
    let a_main = fx.registered_unique("a", "a", true, "repo-first");
    let b_main = fx.registered_unique("b", "b", true, "global-first");
    let plain = fx.plain_dir();
    let ws = fx.ws(ID);
    let (a_wt, b_wt) = (ws.join("a"), ws.join("b"));

    // 1. Start the two-repo task with a brief.
    let out = fx.vibe(
        &plain,
        &[
            "task",
            "start",
            ID,
            "--repo",
            "a",
            "--repo",
            "b",
            "--brief",
            "Add the shared widget",
        ],
    );
    f.check("start exits 0", out.code == 0, || detail(&out));
    f.check(
        "one worktree per repo on the shared branch",
        git(&a_wt, &["rev-parse", "--abbrev-ref", "HEAD"]).trim() == "task/feat"
            && git(&b_wt, &["rev-parse", "--abbrev-ref", "HEAD"]).trim() == "task/feat",
        || "branches".into(),
    );
    f.check(
        "brief and spec folder seeded at the workspace root",
        fs::read_to_string(ws.join("brief.md"))
            .unwrap()
            .contains("shared widget")
            && ws.join("spec/docs/superpowers").is_dir()
            && ws.join("AGENTS.md").is_file(),
        || "root files".into(),
    );
    f.check(
        "flow cursor seeded at feature.design",
        cursor_state(&ws) == "feature.design",
        || cursor_state(&ws),
    );
    f.check(
        "entry is ready with the two repos, one per spec mode",
        entry_state(&fx, ID).as_deref() == Some("ready")
            && fx.registry()["workspaces"][0]["repos"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| r["spec_mode"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
                == ["repo-first", "global-first"],
        || fx.registry().to_string(),
    );

    // 2. Drive the root cursor design -> plan -> impl -> verify; both human gates hold.
    let out = flow(&fx, &ws, &["state", "set", "feature.plan"]);
    f.check(
        "design -> plan",
        out.code == 0 && cursor_state(&ws) == "feature.plan",
        || detail(&out),
    );
    let out = flow(&fx, &ws, &["state", "set", "feature.impl"]);
    f.check(
        "plan -> impl without --confirm is refused at the plan gate",
        out.code == 1
            && out.stderr.contains("human gate")
            && out.stderr.contains("--confirm")
            && cursor_state(&ws) == "feature.plan",
        || detail(&out),
    );
    let out = flow(&fx, &ws, &["state", "set", "feature.impl", "--confirm"]);
    f.check(
        "plan -> impl with --confirm",
        out.code == 0 && cursor_state(&ws) == "feature.impl",
        || detail(&out),
    );
    let out = flow(&fx, &ws, &["state", "set", "feature.verify"]);
    f.check(
        "impl -> verify",
        out.code == 0 && cursor_state(&ws) == "feature.verify",
        || detail(&out),
    );

    // 3. One commit in each repo worktree; the histories stay independent.
    fs::write(a_wt.join("widget-a.txt"), "a side\n").unwrap();
    fs::write(b_wt.join("widget-b.txt"), "b side\n").unwrap();
    commit_all(&a_wt, "feat(a): widget");
    commit_all(&b_wt, "feat(b): widget");
    let (a_set, b_set) = (commits(&a_wt), commits(&b_wt));
    let a_tip = git(&a_wt, &["rev-parse", "HEAD"]).trim().to_string();
    let b_tip = git(&b_wt, &["rev-parse", "HEAD"]).trim().to_string();
    f.check(
        "each repo's branch is one commit ahead of its own main",
        git(&a_wt, &["rev-list", "--count", "main..HEAD"]).trim() == "1"
            && git(&b_wt, &["rev-list", "--count", "main..HEAD"]).trim() == "1",
        || "ahead counts".into(),
    );
    f.check(
        "no commit is shared between the two histories",
        a_set.is_disjoint(&b_set),
        || format!("{:?}", a_set.intersection(&b_set).collect::<Vec<_>>()),
    );
    f.check(
        "a commit of one repo does not exist in the other repo",
        !has_object(&b_main, &a_tip) && !has_object(&a_main, &b_tip),
        || "cross objects".into(),
    );
    f.check(
        "the root cursor did not move when the repos were committed",
        cursor_state(&ws) == "feature.verify",
        || cursor_state(&ws),
    );
    let (code, row) = status_json(&fx, ID);
    f.check(
        "status of the healthy workspace: exit 0, phase verify, both repos ahead by 1, no problems",
        code == 0
            && row["phase"] == "verify"
            && row["problems"] == json!([])
            && row["repos"]
                .as_array()
                .unwrap()
                .iter()
                .all(|r| r["ahead"] == 1 && r["uncommitted"] == 0),
        || row.to_string(),
    );

    // 4. Interrupted start: repo b cannot take its worktree, so the start fails after a's was
    //    created. The registry keeps the intent as `creating`; the retry completes it.
    let squat = fx.base.join("squat");
    git(
        &b_main,
        &[
            "worktree",
            "add",
            "-q",
            squat.to_str().unwrap(),
            "-b",
            "task/intr",
        ],
    );
    let intr = fx.ws("intr");
    let start_intr = [
        "task",
        "start",
        "intr",
        "--repo",
        "a",
        "--repo",
        "b",
        "--brief",
        "Resume proof",
    ];
    let out = fx.vibe(&plain, &start_intr);
    f.check(
        "interrupted start fails with one line naming repo b",
        out.code == 1
            && out.stderr.starts_with("vibe: ")
            && out.stderr.trim_end().lines().count() == 1
            && out.stderr.contains("b:"),
        || detail(&out),
    );
    f.check(
        "the interruption left a `creating` entry and only a's worktree",
        entry_state(&fx, "intr").as_deref() == Some("creating")
            && intr.join("a").is_dir()
            && !intr.join("b").exists(),
        || fx.registry().to_string(),
    );
    git(
        &b_main,
        &["worktree", "remove", "--force", squat.to_str().unwrap()],
    );
    let out = fx.vibe(&plain, &start_intr);
    f.check("resumed start exits 0", out.code == 0, || detail(&out));
    f.check(
        "resume completed the workspace: ready, both worktrees on the branch, a's not duplicated",
        entry_state(&fx, "intr").as_deref() == Some("ready")
            && git(&intr.join("a"), &["rev-parse", "--abbrev-ref", "HEAD"]).trim() == "task/intr"
            && git(&intr.join("b"), &["rev-parse", "--abbrev-ref", "HEAD"]).trim() == "task/intr"
            && git(&a_main, &["worktree", "list", "--porcelain"])
                .matches("worktree ")
                .count()
                == 3
            && cursor_state(&intr) == "feature.design",
        || fx.registry().to_string(),
    );

    // 5. Stale lock: a holder that died leaves `workspace-<id>.lock`. The start waits, then
    //    refuses with the path to remove; after removal the start succeeds.
    let lock = fx.store().join("workspace-locked.lock");
    fs::create_dir_all(fx.store()).unwrap();
    fs::write(&lock, "999999:0:0").unwrap();
    let began = Instant::now();
    let out = fx.vibe(
        &plain,
        &["task", "start", "locked", "--repo", "a", "--repo", "b"],
    );
    let waited = began.elapsed();
    f.check(
        "stale lock: start refuses within its wait with one line naming the lock path",
        out.code == 1
            && waited < LOCK_WAIT_CEILING
            && out.stderr.starts_with("vibe: ")
            && out.stderr.trim_end().lines().count() == 1
            && out.stderr.contains(lock.to_str().unwrap()),
        || format!("{waited:?}\n{}", detail(&out)),
    );
    f.check(
        "the refused start created nothing",
        entry_state(&fx, "locked").is_none() && !fx.ws("locked").exists(),
        || fx.registry().to_string(),
    );
    fs::remove_file(&lock).unwrap();
    let out = fx.vibe(
        &plain,
        &["task", "start", "locked", "--repo", "a", "--repo", "b"],
    );
    f.check(
        "after removing the lock the start succeeds",
        out.code == 0 && entry_state(&fx, "locked").as_deref() == Some("ready"),
        || detail(&out),
    );

    // 6. Per-repo failure: delete b's worktree of `feat`; status names b, exits 1, a stays fine.
    fs::remove_dir_all(&b_wt).unwrap();
    let out = fx.vibe(&plain, &["task", "status", ID]);
    let text = out.text();
    f.check(
        "broken b worktree: status exits 1 with a problem row naming b",
        out.code == 1
            && text
                .lines()
                .any(|l| l.trim_start().starts_with("problem: b: worktree ")),
        || detail(&out),
    );
    let (code, row) = status_json(&fx, ID);
    let problems: Vec<String> = row["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p.as_str().unwrap().to_string())
        .collect();
    f.check(
        "only b is reported; a's row is intact",
        code == 1
            && !problems.is_empty()
            && problems.iter().all(|p| p.starts_with("b: "))
            && row["repos"]
                .as_array()
                .unwrap()
                .iter()
                .any(|r| r["name"] == "a" && r["ahead"] == 1),
        || row.to_string(),
    );

    // 7. The ship gate: verify -> compound needs the human's confirmation.
    let before = fs::read(ws.join(".vibe/run/flow/state.json")).unwrap();
    let out = flow(&fx, &ws, &["state", "set", "feature.compound"]);
    f.check(
        "verify -> compound without --confirm is refused at the ship gate; cursor unchanged",
        out.code == 1
            && out.stderr.contains("human gate")
            && out.stderr.contains("approves ship")
            && fs::read(ws.join(".vibe/run/flow/state.json")).unwrap() == before
            && cursor_state(&ws) == "feature.verify",
        || detail(&out),
    );

    let path = write_evidence(
        &f,
        json!({
            "repos": {"a": "repo-first", "b": "global-first"},
            "workspace": ID,
            "branch": "task/feat",
            "a_tip": a_tip,
            "b_tip": b_tip,
            "final_cursor": cursor_state(&ws),
        }),
    );
    eprintln!("evidence: {}", path.display());
}

/// Waits until `path` exists; panics with `what` after `within`.
fn wait_for(path: &Path, within: Duration, what: &str) {
    let began = Instant::now();
    while !path.exists() {
        assert!(began.elapsed() < within, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// A real `vibe task start` is SIGKILLed while it holds its workspace lock. Git's
/// `post-checkout` hook is the seam: it runs inside `git worktree add`, which `task start` runs
/// under the lock, and blocks until the test lets it go, so the kill lands at a known point and
/// not on a race. Proves the lock outlives the process, `vibe config doctor` names it, and removing it
/// by hand lets `task start` resume the `creating` workspace.
#[test]
fn killed_start_leaves_a_lock_that_doctor_names_and_removing_it_resumes() {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::process::ExitStatusExt;
    use std::process::Stdio;

    if !gate_open() {
        return;
    }
    let mut f = Facts::default();
    let fx = Fx::new("e2e-kill");
    let main = fx.registered_unique("a", "a", true, "repo-first");
    let plain = fx.plain_dir();
    let ws = fx.ws(ID);
    let lock = fx.store().join(format!("workspace-{ID}.lock"));

    let gates = fx.base.join("gates");
    fs::create_dir_all(&gates).unwrap();
    let (entered, release, done) = (
        gates.join("entered"),
        gates.join("release"),
        gates.join("done"),
    );
    let hook = main.join(".git/hooks/post-checkout");
    fs::write(
        &hook,
        format!(
            "#!/bin/sh\n: > '{}'\nwhile [ ! -e '{}' ]; do sleep 0.05; done\n: > '{}'\n",
            entered.display(),
            release.display(),
            done.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();

    let start_args = ["task", "start", ID, "--repo", "a", "--brief", "Kill proof"];
    let mut cmd = fx.command(&plain);
    cmd.args(start_args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = common::spawn_guarded(&mut cmd).unwrap();
    wait_for(&entered, Duration::from_secs(60), "the start to reach git");

    // The start is inside `git worktree add`, under both its locks' protection.
    f.check(
        "the running start holds workspace-<id>.lock",
        fs::read_to_string(&lock).is_ok_and(|t| t.starts_with(&format!("{}:", child.id()))),
        || format!("{:?}", fs::read_to_string(&lock)),
    );
    child.kill().unwrap();
    let status = child.wait().unwrap();
    f.check(
        "the start died from SIGKILL, so it released nothing",
        status.signal() == Some(9),
        || format!("{status:?}"),
    );
    // Let the orphaned hook, and so git, finish; the resume must not block on it.
    fs::write(&release, "").unwrap();
    wait_for(
        &done,
        Duration::from_secs(60),
        "the orphaned hook to finish",
    );
    fs::remove_file(&hook).unwrap();

    f.check("the lock remains after the kill", lock.is_file(), || {
        format!("{} is gone", lock.display())
    });
    f.check(
        "the interrupted start left a `creating` entry",
        entry_state(&fx, ID).as_deref() == Some("creating"),
        || fx.registry().to_string(),
    );

    let out = fx.vibe(&plain, &["config", "doctor"]);
    let text = out.text();
    let named = text
        .lines()
        .find(|l| l.starts_with("workspace lock ") && l.contains(lock.to_str().unwrap()));
    f.check(
        "doctor names the lock file with its holder and age",
        named.is_some_and(|l| l.contains(&format!("held by {}", child.id())) && l.contains("age ")),
        || detail(&out),
    );

    fs::remove_file(&lock).unwrap();
    let out = fx.vibe(&plain, &start_args);
    f.check("the resumed start exits 0", out.code == 0, || detail(&out));
    f.check(
        "the resume completed the workspace: ready, worktree on the branch, cursor seeded",
        entry_state(&fx, ID).as_deref() == Some("ready")
            && git(&ws.join("a"), &["rev-parse", "--abbrev-ref", "HEAD"]).trim() == "task/feat"
            && cursor_state(&ws) == "feature.design",
        || fx.registry().to_string(),
    );
    f.check("the resume released its own lock", !lock.exists(), || {
        format!("{} is back", lock.display())
    });
    f.check(
        "doctor no longer lists a workspace lock",
        !fx.vibe(&plain, &["config", "doctor"])
            .text()
            .lines()
            .any(|l| l.starts_with("workspace lock ")),
        || "still listed".into(),
    );
}
