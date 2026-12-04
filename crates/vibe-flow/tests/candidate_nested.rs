#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Nested Git repositories and worktrees are skipped by the candidate digest.
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::atomic::{AtomicU32, Ordering},
};
use vibe_flow::candidate::{nested_repositories, snapshot, snapshot_tracked_untracked};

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

struct Repo {
    base: PathBuf,
    root: PathBuf,
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}

fn repo() -> Repo {
    let base = std::env::temp_dir().join(format!(
        "vibe-nested-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::SeqCst)
    ));
    let _ = fs::remove_dir_all(&base);
    let root = base.join("repo");
    fs::create_dir_all(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "commit.gpgsign", "false"]);
    fs::write(root.join(".gitignore"), "ignored-repo/\n").unwrap();
    fs::write(root.join("a.txt"), "a\n").unwrap();
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "init"]);
    let root = fs::canonicalize(&root).unwrap();
    Repo { base, root }
}

fn nested_init(root: &Path, rel: &str) {
    let dir = root.join(rel);
    fs::create_dir_all(&dir).unwrap();
    git(&dir, &["init", "-q", "-b", "main"]);
    fs::write(dir.join("inner.txt"), "one\n").unwrap();
}

fn worktree(r: &Repo, rel: &str) {
    let dir = r.root.join(rel);
    fs::create_dir_all(dir.parent().unwrap()).unwrap();
    git(
        &r.root,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            &dir.display().to_string(),
        ],
    );
}

fn both(root: &Path) -> (String, String) {
    (
        snapshot(root).unwrap(),
        snapshot_tracked_untracked(root).unwrap(),
    )
}

fn churn(root: &Path, rel: &str) {
    let dir = root.join(rel);
    let before = both(root);
    fs::write(dir.join("added.txt"), "new\n").unwrap();
    assert_eq!(both(root), before, "adding a file");
    fs::write(dir.join("inner.txt"), "edited\n").unwrap();
    assert_eq!(both(root), before, "editing a file");
    fs::remove_file(dir.join("inner.txt")).unwrap();
    assert_eq!(both(root), before, "deleting a file");
}

#[test]
fn ignored_nested_repository_is_skipped() {
    let r = repo();
    let plain = both(&r.root);
    nested_init(&r.root, "ignored-repo");
    assert_eq!(snapshot(&r.root).unwrap(), plain.0);
    churn(&r.root, "ignored-repo");
    assert_eq!(nested_repositories(&r.root).unwrap(), ["ignored-repo"]);
}

#[test]
fn untracked_nested_repository_is_skipped_by_both_snapshots() {
    let r = repo();
    let plain = both(&r.root);
    nested_init(&r.root, "deep/er/other");
    assert_eq!(both(&r.root), plain);
    churn(&r.root, "deep/er/other");
}

#[test]
fn nested_worktree_is_skipped() {
    let r = repo();
    let plain = both(&r.root);
    worktree(&r, ".claude/worktrees/agent-x");
    assert_eq!(both(&r.root), plain);
    let dir = r.root.join(".claude/worktrees/agent-x");
    fs::write(dir.join("a.txt"), "changed in the worktree\n").unwrap();
    fs::write(dir.join("new.txt"), "x\n").unwrap();
    assert_eq!(both(&r.root), plain);
    assert_eq!(
        nested_repositories(&r.root).unwrap(),
        [".claude/worktrees/agent-x"]
    );
}

#[test]
fn live_files_beside_a_nested_repository_still_count() {
    let r = repo();
    nested_init(&r.root, "ignored-repo");
    let before = both(&r.root);
    fs::write(r.root.join("a.txt"), "changed\n").unwrap();
    let after = both(&r.root);
    assert_ne!(after.0, before.0);
    assert_ne!(after.1, before.1);
}

#[test]
fn nested_repositories_is_empty_without_any() {
    let r = repo();
    assert!(nested_repositories(&r.root).unwrap().is_empty());
}

#[test]
fn a_tracked_gitlink_directory_is_still_refused() {
    let r = repo();
    let head = String::from_utf8(
        Command::new("git")
            .arg("-C")
            .arg(&r.root)
            .args(["rev-parse", "HEAD"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    git(
        &r.root,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("160000,{},sub", head.trim()),
        ],
    );
    fs::create_dir_all(r.root.join("sub")).unwrap();
    for result in [snapshot(&r.root), snapshot_tracked_untracked(&r.root)] {
        let e = result.unwrap_err();
        assert!(e.starts_with("unsupported candidate entry sub"), "{e}");
    }
}
