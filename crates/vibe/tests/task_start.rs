#![allow(clippy::unwrap_used, clippy::expect_used)]
//! `vibe task start`, end to end through the real binary: real git repositories, a scratch
//! store and a scratch workspaces root.
mod common;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::git::{commit_all, git, init_repo};
use common::{Out, output, spawn_guarded};
use serde_json::Value;
use vibe_core::testscratch::scratch;

const ID: &str = "login-fix";

fn real_flow_dir() -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    fs::canonicalize(root.join(".agents/skills/vibe")).unwrap()
}

fn copy_tree(src: &Path, dst: &Path) {
    fs::create_dir_all(dst).unwrap();
    for item in fs::read_dir(src).unwrap() {
        let item = item.unwrap();
        let (from, to) = (item.path(), dst.join(item.file_name()));
        if from.is_dir() {
            copy_tree(&from, &to);
        } else {
            fs::copy(&from, &to).unwrap();
        }
    }
}

/// Commits the flow data `FlowPaths` needs into `repo/.agents/skills/vibe`.
fn add_flow_data(repo: &Path) {
    let src = real_flow_dir();
    let dst = repo.join(".agents/skills/vibe");
    fs::create_dir_all(&dst).unwrap();
    for file in ["state-machine.json", "SKILL.md"] {
        fs::copy(src.join(file), dst.join(file)).unwrap();
    }
    for dir in ["content", "scripts"] {
        copy_tree(&src.join(dir), &dst.join(dir));
    }
    commit_all(repo, "add flow data");
}

struct Fx {
    base: PathBuf,
    /// Keeps the reservation alive; the owner above `base` would otherwise drop at the end
    /// of `new`, deleting the directory the fixture then uses (#175's trap).
    _owner: vibe_core::testscratch::Scratch,
}

impl Fx {
    fn new(name: &str) -> Fx {
        let owner = scratch("vibe", name);
        let base = fs::canonicalize(&*owner).unwrap();
        fs::create_dir_all(base.join("cwd")).unwrap();
        Fx {
            base,
            _owner: owner,
        }
    }

    fn ws_root(&self) -> PathBuf {
        self.base.join("ws")
    }

    fn ws(&self, id: &str) -> PathBuf {
        self.ws_root().join(id)
    }

    fn store(&self) -> PathBuf {
        self.base.join("store")
    }

    /// A directory that is not inside any git repository.
    fn plain_dir(&self) -> PathBuf {
        self.base.join("cwd")
    }

    fn command(&self, cwd: &Path) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_vibe"));
        cmd.current_dir(cwd)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", &self.base)
            .env("VIBE_STORE", self.store())
            .env("VIBE_WORKSPACES", self.ws_root())
            .env("LC_ALL", "C")
            .env("TZ", "UTC")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "test")
            .env("GIT_AUTHOR_EMAIL", "t@t")
            .env("GIT_COMMITTER_NAME", "test")
            .env("GIT_COMMITTER_EMAIL", "t@t");
        cmd
    }

    fn vibe(&self, cwd: &Path, args: &[&str]) -> Out {
        let mut cmd = self.command(cwd);
        cmd.args(args);
        let o = output(&mut cmd).unwrap();
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: o.stdout,
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        }
    }

    /// A git repository `<base>/main/<dir>` with one commit, registered as vibe-spec project `name`.
    fn registered(&self, dir: &str, name: &str, flow: bool) -> PathBuf {
        let main = self.unregistered(dir);
        if flow {
            add_flow_data(&main);
        }
        let out = self.vibe(
            &main,
            &[
                "spec",
                "project",
                "init",
                "--mode",
                "repo-first",
                "--name",
                name,
            ],
        );
        assert_eq!(out.code, 0, "project init: {}", out.stderr);
        main
    }

    fn unregistered(&self, dir: &str) -> PathBuf {
        let main = self.base.join("main").join(dir);
        init_repo(&main);
        main
    }

    fn project_id(&self, name: &str) -> String {
        let out = self.vibe(&self.plain_dir(), &["spec", "project", "list"]);
        assert_eq!(out.code, 0, "{}", out.stderr);
        let value: Value = serde_json::from_slice(&out.stdout).unwrap();
        value["projects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["name"] == name)
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_string()
    }

    fn registry_bytes(&self) -> Option<Vec<u8>> {
        fs::read(self.store().join("workspaces.json")).ok()
    }

    fn registry(&self) -> Value {
        serde_json::from_slice(&self.registry_bytes().expect("registry written")).unwrap()
    }

    fn entry(&self, id: &str) -> Value {
        self.registry()["workspaces"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["id"] == id)
            .unwrap_or_else(|| panic!("no entry {id}"))
            .clone()
    }
}

/// Every path under `dir` with its kind and bytes (or link target); `.git` files are skipped.
fn snapshot(dir: &Path) -> BTreeMap<String, String> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        for item in fs::read_dir(dir).unwrap() {
            let path = item.unwrap().path();
            let rel = path.strip_prefix(base).unwrap().display().to_string();
            let meta = fs::symlink_metadata(&path).unwrap();
            if path.file_name().is_some_and(|n| n == ".git") {
                continue;
            }
            if meta.file_type().is_symlink() {
                out.insert(
                    rel,
                    format!("link {}", fs::read_link(&path).unwrap().display()),
                );
            } else if meta.is_dir() {
                out.insert(rel, "dir".to_string());
                walk(base, &path, out);
            } else {
                let bytes = fs::read(&path).unwrap();
                out.insert(rel, format!("file {}", String::from_utf8_lossy(&bytes)));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

fn branch_of(worktree: &Path) -> String {
    git(worktree, &["rev-parse", "--abbrev-ref", "HEAD"])
        .trim()
        .to_string()
}

fn lines(text: &str) -> Vec<&str> {
    text.lines().collect()
}

#[test]
fn start_single_repo_creates_workspace_and_registry_ready() {
    let fx = Fx::new("ts-single");
    let main = fx.registered("api", "api", true);
    let out = fx.vibe(&main, &["task", "start", ID]);
    assert_eq!(out.code, 0, "{}", out.stderr);

    let ws = fx.ws(ID);
    let text = out.text();
    let shown = lines(&text);
    assert_eq!(
        shown.first().copied(),
        Some(format!("created {}", ws.display()).as_str())
    );
    assert_eq!(
        shown.last().copied(),
        Some(format!("next: cd {} && claude", ws.display()).as_str())
    );
    assert_eq!(branch_of(&ws.join("api")), format!("task/{ID}"));
    assert!(ws.join("AGENTS.md").is_file());
    assert!(ws.join(".vibe/run").is_dir());
    assert!(ws.join("api/.vibe/run").is_dir());
    assert!(!ws.join("brief.md").exists());

    let entry = fx.entry(ID);
    assert_eq!(entry["state"], "ready");
    assert_eq!(entry["branch"], format!("task/{ID}"));
    assert_eq!(entry["root"], ws.to_str().unwrap());
    let repos = entry["repos"].as_array().unwrap();
    assert_eq!(repos.len(), 1);
    assert_eq!(repos[0]["name"], "api");
    assert_eq!(repos[0]["project"], fx.project_id("api"));
    assert_eq!(repos[0]["base"], "main");
    assert_eq!(repos[0]["spec_mode"], "repo-first");
    assert_eq!(repos[0]["path"], ws.join("api").to_str().unwrap());
    assert_eq!(repos[0]["main_checkout"], main.to_str().unwrap());
}

#[test]
fn start_two_repos_share_branch_and_independent_histories() {
    let fx = Fx::new("ts-two");
    let api = fx.registered("api", "api", true);
    let web = fx.registered("web", "web", false);
    let out = fx.vibe(
        &fx.plain_dir(),
        &["task", "start", ID, "--repo", "api", "--repo", "web"],
    );
    assert_eq!(out.code, 0, "{}", out.stderr);

    let ws = fx.ws(ID);
    let branch = format!("task/{ID}");
    assert_eq!(branch_of(&ws.join("api")), branch);
    assert_eq!(branch_of(&ws.join("web")), branch);
    let names: Vec<String> = fx.entry(ID)["repos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(names, ["api", "web"], "primary first");
    assert_eq!(
        fs::read_link(ws.join(".agents/flow")).unwrap(),
        PathBuf::from("../api/.agents/skills/vibe")
    );

    let web_before = git(&web, &["rev-parse", &branch]);
    fs::write(ws.join("api/change.txt"), "x").unwrap();
    commit_all(&ws.join("api"), "api only");
    assert_ne!(
        git(&api, &["rev-parse", &branch]).trim(),
        git(&api, &["rev-parse", "main"]).trim(),
        "api's branch moved"
    );
    assert_eq!(git(&web, &["rev-parse", &branch]), web_before);
    assert_eq!(
        git(&ws.join("web"), &["rev-parse", "HEAD"]),
        git(&web, &["rev-parse", "main"])
    );
}

#[test]
fn start_with_brief_seeds_cursor_and_prints_next_line() {
    let fx = Fx::new("ts-brief");
    let main = fx.registered("api", "api", true);
    let out = fx.vibe(
        &main,
        &["task", "start", ID, "--brief", "Fix the login bug"],
    );
    assert_eq!(out.code, 0, "{}", out.stderr);

    let ws = fx.ws(ID);
    assert_eq!(
        fs::read_to_string(ws.join("brief.md")).unwrap(),
        "Fix the login bug\n"
    );
    let cursor = fs::read_to_string(ws.join(".vibe/run/flow/state.json")).unwrap();
    assert!(
        cursor.contains("design") && cursor.contains(ID),
        "cursor seeded at feature.design: {cursor}"
    );
    let text = out.text();
    assert_eq!(
        text.lines().last(),
        Some(format!("next: cd {} && claude", ws.display()).as_str())
    );
    assert!(
        fs::read_to_string(ws.join("AGENTS.md"))
            .unwrap()
            .contains("Fix the login bug")
    );

    let file = fx.base.join("brief-in.md");
    fs::write(&file, "From a file\n").unwrap();
    let out = fx.vibe(
        &main,
        &[
            "task",
            "start",
            "from-file",
            "--brief-file",
            file.to_str().unwrap(),
        ],
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(
        fs::read_to_string(fx.ws("from-file").join("brief.md")).unwrap(),
        "From a file\n"
    );
}

#[test]
fn brief_and_brief_file_together_exit_2() {
    let fx = Fx::new("ts-brief-both");
    let main = fx.registered("api", "api", true);
    let file = fx.base.join("b.md");
    fs::write(&file, "x\n").unwrap();
    let out = fx.vibe(
        &main,
        &[
            "task",
            "start",
            ID,
            "--brief",
            "a",
            "--brief-file",
            file.to_str().unwrap(),
        ],
    );
    assert_eq!(out.code, 2, "{}", out.stderr);
    assert!(!fx.ws(ID).exists());
    assert!(fx.registry_bytes().is_none());
}

#[test]
fn differing_brief_on_rerun_is_refused_and_changes_nothing() {
    let fx = Fx::new("ts-brief-differs");
    let main = fx.registered("api", "api", true);
    let first = fx.vibe(&main, &["task", "start", ID, "--brief", "one"]);
    assert_eq!(first.code, 0, "{}", first.stderr);
    let (tree, registry) = (snapshot(&fx.ws(ID)), fx.registry_bytes());
    let out = fx.vibe(&main, &["task", "start", ID, "--brief", "two"]);
    assert_eq!(out.code, 1);
    assert!(out.stderr.starts_with("vibe: ") && out.stderr.contains("brief differs"));
    assert_eq!(out.stderr.trim_end().lines().count(), 1, "{}", out.stderr);
    assert_eq!(snapshot(&fx.ws(ID)), tree);
    assert_eq!(fx.registry_bytes(), registry);
}

#[test]
fn rerun_identical_changes_nothing() {
    let fx = Fx::new("ts-rerun");
    let main = fx.registered("api", "api", true);
    let first = fx.vibe(&main, &["task", "start", ID, "--brief", "Fix it"]);
    assert_eq!(first.code, 0, "{}", first.stderr);
    let (tree, registry) = (snapshot(&fx.ws(ID)), fx.registry_bytes());
    let worktrees = git(&main, &["worktree", "list", "--porcelain"]);

    let again = fx.vibe(&main, &["task", "start", ID, "--brief", "Fix it"]);
    assert_eq!(again.code, 0, "{}", again.stderr);
    assert_eq!(
        snapshot(&fx.ws(ID)),
        tree,
        "workspace tree is byte-identical"
    );
    assert_eq!(fx.registry_bytes(), registry, "registry is byte-identical");
    assert_eq!(git(&main, &["worktree", "list", "--porcelain"]), worktrees);
    assert!(
        again
            .text()
            .lines()
            .last()
            .is_some_and(|l| l.starts_with("next: cd "))
    );
}

#[test]
fn rerun_with_extra_repo_adds_only_that_repo() {
    let fx = Fx::new("ts-extra");
    let api = fx.registered("api", "api", true);
    fx.registered("web", "web", false);
    let first = fx.vibe(&api, &["task", "start", ID, "--repo", "api"]);
    assert_eq!(first.code, 0, "{}", first.stderr);

    let ws = fx.ws(ID);
    fs::write(ws.join("api/local-note.txt"), "keep me").unwrap();
    let api_before = snapshot(&ws.join("api"));
    let created = fx.entry(ID)["created"].clone();
    assert!(!ws.join("web").exists());

    let out = fx.vibe(
        &api,
        &["task", "start", ID, "--repo", "api", "--repo", "web"],
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(branch_of(&ws.join("web")), format!("task/{ID}"));
    assert_eq!(
        snapshot(&ws.join("api")),
        api_before,
        "existing repo untouched"
    );

    let entry = fx.entry(ID);
    assert_eq!(entry["state"], "ready");
    assert_eq!(entry["created"], created);
    let names: Vec<&str> = entry["repos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["api", "web"]);
    let agents = fs::read_to_string(ws.join("AGENTS.md")).unwrap();
    assert!(
        agents.contains("web"),
        "blocks re-rendered with the new repo"
    );
    assert!(ws.join("web/.vibe/run").is_dir());
}

#[test]
fn duplicate_id_different_request_refused() {
    let fx = Fx::new("ts-dup");
    let main = fx.registered("api", "api", true);
    let first = fx.vibe(&main, &["task", "start", ID]);
    assert_eq!(first.code, 0, "{}", first.stderr);
    let (tree, registry) = (snapshot(&fx.ws(ID)), fx.registry_bytes());

    for extra in [
        vec!["--branch", "other/branch"],
        vec!["--from", "HEAD~0", "--branch", "task/login-fix"],
    ] {
        let mut args = vec!["task", "start", ID];
        args.extend(extra.iter());
        let out = fx.vibe(&main, &args);
        assert_eq!(out.code, 1, "{args:?}: {}", out.stderr);
        assert!(out.stderr.starts_with("vibe: "), "{}", out.stderr);
        assert_eq!(out.stderr.trim_end().lines().count(), 1, "{}", out.stderr);
    }
    assert_eq!(snapshot(&fx.ws(ID)), tree);
    assert_eq!(fx.registry_bytes(), registry);
}

#[test]
fn partial_create_resumes() {
    let fx = Fx::new("ts-partial");
    let api = fx.registered("api", "api", true);
    let web = fx.registered("web", "web", false);
    let args = ["task", "start", ID, "--repo", "api", "--repo", "web"];
    let first = fx.vibe(&fx.plain_dir(), &args);
    assert_eq!(first.code, 0, "{}", first.stderr);

    // Leave the shape an interrupted start leaves: `creating`, and one worktree missing.
    let ws = fx.ws(ID);
    git(
        &web,
        &[
            "worktree",
            "remove",
            "--force",
            ws.join("web").to_str().unwrap(),
        ],
    );
    let path = fx.store().join("workspaces.json");
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("\"state\": \"ready\""));
    fs::write(
        &path,
        text.replace("\"state\": \"ready\"", "\"state\": \"creating\""),
    )
    .unwrap();
    assert!(!ws.join("web").exists());

    let again = fx.vibe(&fx.plain_dir(), &args);
    assert_eq!(again.code, 0, "{}", again.stderr);
    assert_eq!(branch_of(&ws.join("web")), format!("task/{ID}"));
    assert_eq!(branch_of(&ws.join("api")), format!("task/{ID}"));
    assert_eq!(fx.entry(ID)["state"], "ready");
    assert_eq!(
        git(&api, &["worktree", "list", "--porcelain"])
            .matches("worktree ")
            .count(),
        2,
        "api's worktree was not duplicated"
    );
}

#[test]
fn duplicate_repo_folder_names_refused_before_any_worktree() {
    let fx = Fx::new("ts-dupname");
    let one = fx.registered("one", "same", false);
    let two = fx.registered("two", "same", false);
    let (id_one, id_two) = {
        let out = fx.vibe(&fx.plain_dir(), &["spec", "project", "list"]);
        let value: Value = serde_json::from_slice(&out.stdout).unwrap();
        let ids: Vec<String> = value["projects"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["id"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(ids.len(), 2, "{value}");
        (ids[0].clone(), ids[1].clone())
    };
    let out = fx.vibe(
        &fx.plain_dir(),
        &["task", "start", ID, "--repo", &id_one, "--repo", &id_two],
    );
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert!(out.stderr.starts_with("vibe: "), "{}", out.stderr);
    assert_eq!(out.stderr.trim_end().lines().count(), 1, "{}", out.stderr);
    assert!(!fx.ws(ID).exists(), "no worktree or folder was created");
    assert!(fx.registry_bytes().is_none());
    for main in [&one, &two] {
        assert_eq!(
            git(main, &["worktree", "list", "--porcelain"])
                .matches("worktree ")
                .count(),
            1
        );
    }

    // A name that is ambiguous on its own is refused the same way.
    let out = fx.vibe(&fx.plain_dir(), &["task", "start", ID, "--repo", "same"]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert!(!fx.ws(ID).exists());
}

#[test]
fn reserved_repo_folder_names_refused() {
    let fx = Fx::new("ts-reserved");
    for name in ["spec", ".vibe", ".agents"] {
        fx.registered(&format!("r{}", name.trim_start_matches('.')), name, false);
        let out = fx.vibe(&fx.plain_dir(), &["task", "start", ID, "--repo", name]);
        assert_eq!(out.code, 1, "{name}: {}", out.stderr);
        assert!(out.stderr.starts_with("vibe: "), "{}", out.stderr);
        assert_eq!(out.stderr.trim_end().lines().count(), 1, "{}", out.stderr);
        assert!(!fx.ws(ID).exists(), "{name}");
        assert!(fx.registry_bytes().is_none(), "{name}");
    }
}

#[test]
fn path_collision_is_refused_before_the_registry_is_written() {
    let fx = Fx::new("ts-collide");
    let main = fx.registered("api", "api", false);
    fs::create_dir_all(fx.ws(ID).join("api")).unwrap();
    fs::write(fx.ws(ID).join("api/precious.txt"), "mine").unwrap();
    let out = fx.vibe(&main, &["task", "start", ID]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert!(out.stderr.starts_with("vibe: "), "{}", out.stderr);
    assert_eq!(out.stderr.trim_end().lines().count(), 1, "{}", out.stderr);
    assert_eq!(
        fs::read_to_string(fx.ws(ID).join("api/precious.txt")).unwrap(),
        "mine"
    );
    assert!(fx.registry_bytes().is_none());
}

#[test]
fn non_git_cwd_without_repo_exits_1_one_line() {
    let fx = Fx::new("ts-nogit");
    let out = fx.vibe(&fx.plain_dir(), &["task", "start", ID]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert!(out.stderr.starts_with("vibe: "), "{}", out.stderr);
    assert_eq!(out.stderr.trim_end().lines().count(), 1, "{}", out.stderr);
    assert!(!fx.ws(ID).exists());
    assert!(fx.registry_bytes().is_none());
}

#[cfg(unix)]
#[test]
fn symlinked_store_reports_the_real_cause_not_unregistered() {
    let fx = Fx::new("ts-symstore");
    let real = fx.base.join("real-store");
    fs::create_dir_all(&real).unwrap();
    let link = fx.base.join("link-store");
    std::os::unix::fs::symlink(&real, &link).unwrap();

    let mut cmd = fx.command(&fx.unregistered("loose"));
    cmd.env("VIBE_STORE", &link).args(["task", "start", ID]);
    let o = output(&mut cmd).unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr);
    let cause = "symlink in managed storage path";
    assert_eq!(o.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains(cause), "{stderr}");
    assert!(!stderr.contains("not registered"), "{stderr}");
    assert!(!fx.ws(ID).exists());
}

#[test]
fn unregistered_repo_exits_1_with_advice() {
    let fx = Fx::new("ts-unreg");
    let main = fx.unregistered("loose");
    let out = fx.vibe(&main, &["task", "start", ID]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert!(
        out.stderr
            .contains("not registered: run vibe spec project init --mode repo-first"),
        "{}",
        out.stderr
    );
    assert!(out.stderr.contains("global-first"), "{}", out.stderr);
    assert_eq!(out.stderr.trim_end().lines().count(), 1, "{}", out.stderr);

    let named = fx.vibe(&main, &["task", "start", ID, "--repo", "nosuch"]);
    assert_eq!(named.code, 1, "{}", named.stderr);
    assert!(
        named
            .stderr
            .contains("not registered: run vibe spec project init --mode repo-first"),
        "{}",
        named.stderr
    );
    assert!(!fx.ws(ID).exists());
    assert!(fx.registry_bytes().is_none());
}

#[test]
fn detached_head_without_from_exits_2() {
    let fx = Fx::new("ts-detached");
    let main = fx.registered("api", "api", false);
    git(&main, &["checkout", "-q", "--detach"]);
    let out = fx.vibe(&main, &["task", "start", ID]);
    assert_eq!(out.code, 2, "{}", out.stderr);
    assert!(
        out.stderr.contains("detached HEAD in api") && out.stderr.contains("--from"),
        "{}",
        out.stderr
    );
    assert_eq!(out.stderr.trim_end().lines().count(), 1, "{}", out.stderr);
    assert!(!fx.ws(ID).exists());
    assert!(fx.registry_bytes().is_none());

    let ok = fx.vibe(&main, &["task", "start", ID, "--from", "main"]);
    assert_eq!(ok.code, 0, "{}", ok.stderr);
    assert_eq!(fx.entry(ID)["repos"][0]["base"], "main");
    assert_eq!(branch_of(&fx.ws(ID).join("api")), format!("task/{ID}"));
}

#[test]
fn unresolvable_from_is_refused() {
    let fx = Fx::new("ts-badfrom");
    let main = fx.registered("api", "api", false);
    let out = fx.vibe(&main, &["task", "start", ID, "--from", "no-such-ref"]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert_eq!(out.stderr.trim_end().lines().count(), 1, "{}", out.stderr);
    assert!(!fx.ws(ID).exists());
    assert!(fx.registry_bytes().is_none());
}

#[test]
fn invalid_id_exits_2_and_writes_nothing() {
    let fx = Fx::new("ts-badid");
    let main = fx.registered("api", "api", false);
    let long = "a".repeat(64);
    for bad in ["..", "a/b", "Bad", "trailing-", long.as_str()] {
        let out = fx.vibe(&main, &["task", "start", bad]);
        assert_eq!(out.code, 2, "{bad:?}: {}", out.stderr);
        assert!(out.stderr.starts_with("vibe: "), "{}", out.stderr);
    }
    let out = fx.vibe(&main, &["task", "start", "--", "-x"]);
    assert_eq!(out.code, 2, "{}", out.stderr);
    assert!(!fx.ws_root().exists(), "no folder was created");
    assert!(fx.registry_bytes().is_none());
    assert_eq!(
        git(&main, &["worktree", "list", "--porcelain"])
            .matches("worktree ")
            .count(),
        1
    );
}

#[test]
fn concurrent_starts_same_id_one_wins() {
    let fx = Fx::new("ts-race");
    let main = fx.registered("api", "api", true);
    let spawn = || {
        let mut cmd = fx.command(&main);
        cmd.args(["task", "start", ID, "--brief", "race"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        spawn_guarded(&mut cmd).unwrap()
    };
    let (a, b) = (spawn(), spawn());
    let outs = [a.wait_with_output().unwrap(), b.wait_with_output().unwrap()];

    let created = outs
        .iter()
        .filter(|o| String::from_utf8_lossy(&o.stdout).starts_with("created "))
        .count();
    assert_eq!(created, 1, "exactly one creates: {outs:?}");
    for o in &outs {
        let code = o.status.code().unwrap_or(-1);
        let stderr = String::from_utf8_lossy(&o.stderr);
        assert!(
            code == 0 || (code == 1 && stderr.trim_end().lines().count() == 1),
            "the loser resumes or refuses cleanly: {code} {stderr}"
        );
    }
    let entry = fx.entry(ID);
    assert_eq!(entry["state"], "ready");
    assert_eq!(fx.registry()["workspaces"].as_array().unwrap().len(), 1);
    assert_eq!(entry["repos"].as_array().unwrap().len(), 1);
    let listing = git(&main, &["worktree", "list", "--porcelain"]);
    assert_eq!(
        listing
            .matches(fx.ws(ID).join("api").to_str().unwrap())
            .count(),
        1,
        "{listing}"
    );
    assert_eq!(branch_of(&fx.ws(ID).join("api")), format!("task/{ID}"));
}
