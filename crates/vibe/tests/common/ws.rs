//! Task-workspace fixtures shared by the lifecycle tests: a scratch store, a scratch
//! workspaces root, real git repositories registered as vibe-spec projects, and the real
//! `vibe` binary with a scrubbed environment.
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;
use vibe_core::testscratch::scratch;

use super::git::{commit_all, git, init_repo};
use super::{Out, output};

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

/// One scratch world: `<base>/{store,ws,main,cwd}`.
pub struct Fx {
    pub base: PathBuf,
    /// Keeps the reservation alive: `base` lives inside it, and dropping it cleans up.
    /// Dropping the owner at the end of `new` would hand out a path to a directory that
    /// is already gone (#175's trap), and the fixture would leak on every run.
    _owner: vibe_core::testscratch::Scratch,
}

impl Fx {
    pub fn new(name: &str) -> Fx {
        let owner = scratch("vibe", name);
        let base = fs::canonicalize(&*owner).unwrap();
        fs::create_dir_all(base.join("cwd")).unwrap();
        Fx {
            base,
            _owner: owner,
        }
    }

    pub fn ws_root(&self) -> PathBuf {
        self.base.join("ws")
    }

    pub fn ws(&self, id: &str) -> PathBuf {
        self.ws_root().join(id)
    }

    pub fn store(&self) -> PathBuf {
        self.base.join("store")
    }

    /// A directory that is not inside any git repository.
    pub fn plain_dir(&self) -> PathBuf {
        self.base.join("cwd")
    }

    /// The `vibe` binary with a scrubbed environment (no `CLAUDE_PROJECT_DIR`, no `VIBE_ROOT`).
    pub fn command(&self, cwd: &Path) -> Command {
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

    pub fn vibe(&self, cwd: &Path, args: &[&str]) -> Out {
        let mut cmd = self.command(cwd);
        cmd.args(args);
        let o = output(&mut cmd).unwrap();
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: o.stdout,
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        }
    }

    /// A git repository `<base>/main/<dir>` with one commit, registered as vibe-spec project
    /// `name`; `flow` adds committed flow data.
    pub fn registered(&self, dir: &str, name: &str, flow: bool) -> PathBuf {
        let main = self.base.join("main").join(dir);
        init_repo(&main);
        self.register(&main, name, flow, "repo-first");
        main
    }

    /// Like [`Fx::registered`], with a README of its own (so the root commit is unique to the
    /// repository, whatever the clock says) and an explicit vibe-spec storage `mode`.
    pub fn registered_unique(&self, dir: &str, name: &str, flow: bool, mode: &str) -> PathBuf {
        let main = self.base.join("main").join(dir);
        fs::create_dir_all(&main).unwrap();
        git(&main, &["init", "-q", "-b", "main"]);
        fs::write(main.join("README.md"), format!("# {name}\n")).unwrap();
        commit_all(&main, &format!("init {name}"));
        self.register(&main, name, flow, mode);
        main
    }

    fn register(&self, main: &Path, name: &str, flow: bool, mode: &str) {
        if flow {
            add_flow_data(main);
        }
        let out = self.vibe(
            main,
            &["spec", "project", "init", "--mode", mode, "--name", name],
        );
        assert_eq!(out.code, 0, "project init: {}", out.stderr);
    }

    /// Runs `vibe task start <id> <extra…>` from a plain directory and asserts success.
    pub fn start(&self, id: &str, extra: &[&str]) -> Out {
        let mut args = vec!["task", "start", id];
        args.extend_from_slice(extra);
        let out = self.vibe(&self.plain_dir(), &args);
        assert_eq!(out.code, 0, "task start: {}", out.stderr);
        out
    }

    pub fn registry(&self) -> Value {
        match fs::read(self.store().join("workspaces.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).unwrap(),
            Err(_) => serde_json::json!({"v": 1, "workspaces": []}),
        }
    }

    /// Hand-edits the registry entry `id`, as a user with a text editor could.
    pub fn edit_entry(&self, id: &str, edit: impl FnOnce(&mut Value)) {
        let mut reg = self.registry();
        let entry = reg["workspaces"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|e| e["id"] == id)
            .unwrap();
        edit(entry);
        let mut bytes = serde_json::to_vec_pretty(&reg).unwrap();
        bytes.push(b'\n');
        fs::write(self.store().join("workspaces.json"), bytes).unwrap();
    }

    pub fn has_entry(&self, id: &str) -> bool {
        self.registry()["workspaces"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["id"] == id)
    }
}

/// Writes a cursor under `root/.vibe/run/flow/state.json`.
pub fn write_cursor(root: &Path, flow: &str, phase: &str, feature: &str) {
    let dir = root.join(".vibe/run/flow");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("state.json"),
        format!(
            "{{\"flow\":\"{flow}\",\"phase\":\"{phase}\",\"feature\":\"{feature}\",\"updated\":\"2026-11-29T10:00:00Z\"}}\n"
        ),
    )
    .unwrap();
}

/// Writes `text` to `path`, creating the parents.
pub fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Every path under `dir` with its kind and bytes (or link target); `.git` entries are skipped.
pub fn snapshot(dir: &Path) -> BTreeMap<String, String> {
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

/// Every regular file under `dir`, as paths relative to `dir`; empty when `dir` is absent.
pub fn files_under(dir: &Path) -> Vec<String> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        for item in fs::read_dir(dir).unwrap() {
            let path = item.unwrap().path();
            let meta = fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                walk(base, &path, out);
            } else {
                out.push(path.strip_prefix(base).unwrap().display().to_string());
            }
        }
    }
    let mut out = Vec::new();
    if dir.is_dir() {
        walk(dir, dir, &mut out);
    }
    out.sort();
    out
}

/// The worktree paths git lists for `main`.
pub fn worktrees(main: &Path) -> Vec<String> {
    git(main, &["worktree", "list", "--porcelain"])
        .lines()
        .filter_map(|l| l.strip_prefix("worktree "))
        .map(str::to_owned)
        .collect()
}

/// How many uncommitted paths git reports in `dir`.
pub fn uncommitted(dir: &Path) -> usize {
    git(dir, &["status", "--porcelain", "--untracked-files=all"])
        .lines()
        .count()
}
