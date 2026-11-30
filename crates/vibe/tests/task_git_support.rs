#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The git fixtures behind the task-workspace tests.
mod common;
use common::git::{commit_all, git, init_repo};
use vibe::workspace::git as wgit;
use vibe_core::testscratch::scratch;

#[test]
fn init_repo_makes_one_commit_on_main() {
    let dir = scratch("vibe", "support-init");
    let repo = dir.join("r");
    init_repo(&repo);
    assert_eq!(git(&repo, &["rev-list", "--count", "HEAD"]).trim(), "1");
    assert_eq!(wgit::head_branch(&repo).unwrap().as_deref(), Some("main"));
    assert!(wgit::is_repo(&repo));
}

#[test]
fn commit_all_commits_new_files() {
    let dir = scratch("vibe", "support-commit");
    let repo = dir.join("r");
    init_repo(&repo);
    std::fs::write(repo.join("new.txt"), "x\n").unwrap();
    assert_eq!(wgit::changes(&repo).unwrap().len(), 1);
    commit_all(&repo, "add new");
    assert!(wgit::changes(&repo).unwrap().is_empty());
    assert_eq!(git(&repo, &["rev-list", "--count", "HEAD"]).trim(), "2");
}
