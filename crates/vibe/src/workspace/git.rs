//! Thin wrappers over the `git` command line. Arguments are passed as an argv, never through a shell.
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// One uncommitted path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// The path relative to the worktree root.
    pub path: String,
    /// True for a file git does not track.
    pub untracked: bool,
}

/// Runs `git -C <dir> <args>` and returns the raw output; the error is a failure to start git.
fn output(dir: &Path, args: &[&str]) -> Result<Output, String> {
    Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .output()
        .map_err(|e| format!("git: {e}"))
}

fn failure(out: &Output) -> String {
    let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
    if stderr.is_empty() {
        format!("git exited with {}", out.status)
    } else {
        stderr
    }
}

/// Runs `git -C <dir> <args>`; the error is the trimmed stderr.
pub fn run(dir: &Path, args: &[&str]) -> Result<String, String> {
    let out = output(dir, args)?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        Err(failure(&out))
    }
}

/// Whether `dir` is inside a git work tree.
pub fn is_repo(dir: &Path) -> bool {
    run(dir, &["rev-parse", "--is-inside-work-tree"]).is_ok_and(|s| s.trim() == "true")
}

/// The root of the work tree containing `dir`.
pub fn toplevel(dir: &Path) -> Result<PathBuf, String> {
    run(dir, &["rev-parse", "--show-toplevel"]).map(|s| PathBuf::from(s.trim()))
}

/// The checked-out branch; `None` when `HEAD` is detached.
pub fn head_branch(dir: &Path) -> Result<Option<String>, String> {
    let out = output(dir, &["symbolic-ref", "-q", "--short", "HEAD"])?;
    if out.status.success() {
        return Ok(Some(
            String::from_utf8_lossy(&out.stdout).trim().to_string(),
        ));
    }
    // `-q` exits 1 with no message for a detached `HEAD`; anything else is a real failure.
    if out.status.code() == Some(1) && out.stderr.is_empty() {
        Ok(None)
    } else {
        Err(failure(&out))
    }
}

/// Whether local branch `branch` exists.
pub fn branch_exists(dir: &Path, branch: &str) -> bool {
    let reference = format!("refs/heads/{branch}");
    output(dir, &["show-ref", "--verify", "--quiet", &reference])
        .is_ok_and(|out| out.status.success())
}

/// Adds a worktree at `path` on `branch`, cut from `base` unless the branch already exists.
pub fn worktree_add(main: &Path, path: &Path, branch: &str, base: &str) -> Result<(), String> {
    if branch.starts_with('-') || base.starts_with('-') {
        return Err(format!(
            "invalid ref {:?}",
            if base.starts_with('-') { base } else { branch }
        ));
    }
    let path = path
        .to_str()
        .ok_or_else(|| format!("{}: path is not valid UTF-8", path.display()))?;
    if branch_exists(main, branch) {
        run(main, &["worktree", "add", "--", path, branch])?;
    } else {
        run(main, &["worktree", "add", "-b", branch, "--", path, base])?;
    }
    Ok(())
}

/// Whether `path` is a worktree of `main` with `branch` checked out.
pub fn worktree_on_branch(main: &Path, path: &Path, branch: &str) -> bool {
    let Ok(list) = run(main, &["worktree", "list", "--porcelain"]) else {
        return false;
    };
    let want = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let wanted_ref = format!("refs/heads/{branch}");
    list.split("\n\n").any(|block| {
        let mut dir = None;
        let mut on_branch = false;
        for line in block.lines() {
            if let Some(d) = line.strip_prefix("worktree ") {
                dir = Some(PathBuf::from(d));
            } else if line.strip_prefix("branch ") == Some(wanted_ref.as_str()) {
                on_branch = true;
            }
        }
        on_branch && dir.is_some_and(|d| fs::canonicalize(&d).unwrap_or(d) == want)
    })
}

/// Removes the worktree at `path`, discarding uncommitted files.
pub fn worktree_remove(main: &Path, path: &Path) -> Result<(), String> {
    let path = path
        .to_str()
        .ok_or_else(|| format!("{}: path is not valid UTF-8", path.display()))?;
    run(main, &["worktree", "remove", "--force", "--", path]).map(|_| ())
}

/// Drops the registrations of worktrees whose folder is gone (`git worktree prune`).
pub fn worktree_prune(main: &Path) -> Result<(), String> {
    run(main, &["worktree", "prune"]).map(|_| ())
}

/// The harness's own run folder; it is excluded from git and holds no user data.
const RUN_DIR: &str = ".vibe/run/";

/// The spec areas of a worktree for git's pathspec: the superpowers artifacts and the project's
/// spec root, as [`super::residue::spec_root`] resolves it — never a second literal.
fn spec_areas(root: Option<&str>) -> Vec<String> {
    let mut areas = vec!["docs/superpowers".to_string()];
    if let Some(root) = root
        && !areas.iter().any(|area| area == root)
    {
        areas.push(root.to_string());
    }
    areas
}

/// `git ls-files` for the ignored, untracked paths in `dir`, apart from the harness's own
/// `.vibe/run/` stanza, sorted. `extra` are further arguments (`--directory`, a pathspec).
fn ls_ignored(dir: &Path, extra: &[&str]) -> Result<Vec<String>, String> {
    let mut args = vec![
        "ls-files",
        "--others",
        "--ignored",
        "--exclude-standard",
        "-z",
    ];
    args.extend_from_slice(extra);
    let text = run(dir, &args)?;
    let mut out: Vec<String> = text
        .split('\0')
        .filter(|p| !p.is_empty() && !p.starts_with(RUN_DIR))
        .map(str::to_owned)
        .collect();
    out.sort();
    Ok(out)
}

/// Every git-ignored file under the spec areas of `dir` ([`spec_areas`]), relative to it and
/// sorted. The pathspec keeps git from walking build output elsewhere in the worktree; spec
/// residue is decided per file, so these are never collapsed.
pub fn ignored_spec(dir: &Path, root: Option<&str>) -> Result<Vec<String>, String> {
    let mut extra: Vec<String> = vec!["--".to_string()];
    extra.extend(spec_areas(root));
    let args: Vec<&str> = extra.iter().map(String::as_str).collect();
    ls_ignored(dir, &args)
}

/// Every git-ignored path in `dir` with wholly ignored folders collapsed to one `name/` entry
/// (`target/`, `node_modules/`), relative to it and sorted, apart from the harness's own
/// `.vibe/run/` stanza. `git worktree remove --force` deletes these without a trace, so they
/// are named before removal, but a build folder is one line, not tens of thousands.
pub fn ignored_collapsed(dir: &Path, root: Option<&str>) -> Result<Vec<String>, String> {
    let areas = spec_areas(root);
    let mut out = Vec::new();
    for entry in ls_ignored(dir, &["--directory"])? {
        if must_expand(&entry, &areas) {
            out.extend(ls_ignored(dir, &["--", &entry])?);
        } else {
            out.push(entry);
        }
    }
    out.sort();
    Ok(out)
}

/// Whether a collapsed folder is the harness's run area or a spec area, or holds one: `.vibe/`
/// is collapsed when the run dir is all it holds, `docs/` when only an ignored spec folder is
/// in it. Those are listed file by file, so that only the run dir is left out and spec files
/// stay per file. They are small.
fn must_expand(entry: &str, areas: &[String]) -> bool {
    entry.ends_with('/')
        && (RUN_DIR.starts_with(entry)
            || areas
                .iter()
                .any(|area| format!("{area}/").starts_with(entry)))
}

/// The uncommitted paths in `dir`, untracked files included.
pub fn changes(dir: &Path) -> Result<Vec<Change>, String> {
    let text = run(
        dir,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )?;
    let mut entries = text.split('\0');
    let mut out = Vec::new();
    while let Some(entry) = entries.next() {
        let Some((status, path)) = entry.split_at_checked(3) else {
            continue; // the empty tail after the last NUL
        };
        let status = status.trim_end();
        if status.contains(['R', 'C']) {
            entries.next(); // the rename source follows as its own entry
        }
        out.push(Change {
            path: path.to_string(),
            untracked: status == "??",
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]
    use super::*;
    use std::fs;
    use vibe_core::testscratch::scratch;

    /// Runs git with the user's and the system's config out of the way.
    fn git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=test",
                "-c",
                "user.email=t@t",
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=",
            ])
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    fn init_repo(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        git(dir, &["init", "-q", "-b", "main"]);
        fs::write(dir.join("a.txt"), "one\n").unwrap();
        git(dir, &["add", "-A"]);
        git(dir, &["commit", "-q", "-m", "init"]);
    }

    #[test]
    fn is_repo_and_toplevel() {
        let s = scratch("vibe", "git-top");
        let repo = s.join("r");
        init_repo(&repo);
        fs::create_dir_all(repo.join("sub")).unwrap();
        assert!(is_repo(&repo.join("sub")));
        assert_eq!(
            fs::canonicalize(toplevel(&repo.join("sub")).unwrap()).unwrap(),
            fs::canonicalize(&repo).unwrap()
        );
        let plain = s.join("plain");
        fs::create_dir_all(&plain).unwrap();
        assert!(!is_repo(&plain));
        assert!(toplevel(&plain).is_err());
    }

    #[test]
    fn run_reports_stderr() {
        let s = scratch("vibe", "git-run");
        let repo = s.join("r");
        init_repo(&repo);
        assert_eq!(
            run(&repo, &["rev-parse", "--abbrev-ref", "HEAD"])
                .unwrap()
                .trim(),
            "main"
        );
        let err = run(&repo, &["checkout", "no-such-branch"]).unwrap_err();
        assert!(err.contains("no-such-branch"), "{err}");
    }

    #[test]
    fn worktree_add_creates_branch_and_dir() {
        let s = scratch("vibe", "git-wt-add");
        let repo = s.join("r");
        init_repo(&repo);
        let wt = s.join("wt");
        worktree_add(&repo, &wt, "task/x", "main").unwrap();
        assert!(wt.join("a.txt").is_file());
        assert!(branch_exists(&repo, "task/x"));
        assert_eq!(head_branch(&wt).unwrap().as_deref(), Some("task/x"));
        assert!(worktree_on_branch(&repo, &wt, "task/x"));
        assert!(!worktree_on_branch(&repo, &wt, "main"));
        assert!(!worktree_on_branch(&repo, &s.join("elsewhere"), "task/x"));
    }

    #[test]
    fn worktree_add_is_noop_safe_when_branch_exists() {
        let s = scratch("vibe", "git-wt-exists");
        let repo = s.join("r");
        init_repo(&repo);
        git(&repo, &["branch", "task/y"]);
        let wt = s.join("wt");
        worktree_add(&repo, &wt, "task/y", "main").unwrap();
        assert_eq!(head_branch(&wt).unwrap().as_deref(), Some("task/y"));
        // The same branch cannot be checked out twice: the error comes from git.
        assert!(worktree_add(&repo, &s.join("wt2"), "task/y", "main").is_err());
    }

    #[test]
    fn worktree_add_refuses_an_option_like_ref() {
        let s = scratch("vibe", "git-wt-opt");
        let repo = s.join("r");
        init_repo(&repo);
        assert!(worktree_add(&repo, &s.join("wt"), "task/z", "--detach").is_err());
        assert!(worktree_add(&repo, &s.join("wt"), "-b", "main").is_err());
        assert!(!s.join("wt").exists());
    }

    #[test]
    fn head_branch_none_when_detached() {
        let s = scratch("vibe", "git-detached");
        let repo = s.join("r");
        init_repo(&repo);
        assert_eq!(head_branch(&repo).unwrap().as_deref(), Some("main"));
        git(&repo, &["checkout", "-q", "--detach"]);
        assert_eq!(head_branch(&repo).unwrap(), None);
        assert!(
            head_branch(&s).is_err(),
            "not a repo is an error, not detached"
        );
    }

    #[test]
    fn changes_reports_untracked_and_modified() {
        let s = scratch("vibe", "git-changes");
        let repo = s.join("r");
        init_repo(&repo);
        assert_eq!(changes(&repo).unwrap(), vec![]);
        fs::write(repo.join("a.txt"), "two\n").unwrap();
        fs::create_dir_all(repo.join("spec/deep")).unwrap();
        fs::write(repo.join("spec/deep/new.md"), "x\n").unwrap();
        let mut got = changes(&repo).unwrap();
        got.sort_by(|a, b| a.path.cmp(&b.path));
        assert_eq!(
            got,
            vec![
                Change {
                    path: "a.txt".into(),
                    untracked: false
                },
                Change {
                    path: "spec/deep/new.md".into(),
                    untracked: true
                },
            ]
        );
    }

    #[test]
    fn changes_handles_renames_and_odd_names() {
        let s = scratch("vibe", "git-rename");
        let repo = s.join("r");
        init_repo(&repo);
        git(&repo, &["mv", "a.txt", "b c.txt"]);
        fs::write(repo.join("naïve \"q\".md"), "x\n").unwrap();
        let mut got = changes(&repo).unwrap();
        got.sort_by(|a, b| a.path.cmp(&b.path));
        let paths: Vec<_> = got.iter().map(|c| c.path.as_str()).collect();
        assert_eq!(paths, ["b c.txt", "naïve \"q\".md"], "{got:?}");
        assert!(!got[0].untracked);
        assert!(got[1].untracked);
    }

    #[test]
    fn ignored_collapsed_names_folders_once_and_skips_the_harness_run_dir() {
        let s = scratch("vibe", "git-ignored");
        let repo = s.join("r");
        init_repo(&repo);
        fs::write(repo.join(".gitignore"), ".env\nbuild/\n/.vibe/run/\n").unwrap();
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "ignore"]);
        assert_eq!(
            ignored_collapsed(&repo, Some("docs/spec")).unwrap(),
            Vec::<String>::new()
        );
        fs::create_dir_all(repo.join("build/deep")).unwrap();
        fs::create_dir_all(repo.join(".vibe/run/flow")).unwrap();
        fs::write(repo.join(".env"), "x\n").unwrap();
        fs::write(repo.join("build/deep/a.bin"), "x\n").unwrap();
        fs::write(repo.join("build/b.bin"), "x\n").unwrap();
        fs::write(repo.join(".vibe/run/flow/state.json"), "{}\n").unwrap();
        fs::write(repo.join("tracked-not-ignored.txt"), "x\n").unwrap();
        assert_eq!(
            ignored_collapsed(&repo, Some("docs/spec")).unwrap(),
            [".env", "build/"]
        );
    }

    #[test]
    fn ignored_spec_lists_spec_files_one_by_one_and_nothing_else() {
        let s = scratch("vibe", "git-ignored-spec");
        let repo = s.join("r");
        init_repo(&repo);
        fs::write(
            repo.join(".gitignore"),
            ".env\nbuild/\ndocs/spec/features/x/\ndocs/superpowers/plans/*.md\n",
        )
        .unwrap();
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "ignore"]);
        for rel in [
            ".env",
            "build/a.bin",
            "docs/spec/features/x/spec.md",
            "docs/spec/features/x/deep/more.md",
            "docs/superpowers/plans/p.md",
        ] {
            let path = repo.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "x\n").unwrap();
        }
        assert_eq!(
            ignored_spec(&repo, Some("docs/spec")).unwrap(),
            [
                "docs/spec/features/x/deep/more.md",
                "docs/spec/features/x/spec.md",
                "docs/superpowers/plans/p.md"
            ]
        );
    }

    #[test]
    fn worktree_prune_drops_a_registration_whose_folder_is_gone() {
        let s = scratch("vibe", "git-wt-prune");
        let repo = s.join("r");
        init_repo(&repo);
        let wt = s.join("wt");
        worktree_add(&repo, &wt, "task/p", "main").unwrap();
        fs::remove_dir_all(&wt).unwrap();
        assert!(git(&repo, &["worktree", "list", "--porcelain"]).contains("/wt"));
        worktree_prune(&repo).unwrap();
        assert!(!git(&repo, &["worktree", "list", "--porcelain"]).contains("/wt"));
    }

    #[test]
    fn worktree_remove_deletes_dir() {
        let s = scratch("vibe", "git-wt-rm");
        let repo = s.join("r");
        init_repo(&repo);
        let wt = s.join("wt");
        worktree_add(&repo, &wt, "task/r", "main").unwrap();
        fs::write(wt.join("dirty.txt"), "x\n").unwrap();
        worktree_remove(&repo, &wt).unwrap();
        assert!(!wt.exists());
        let list = git(&repo, &["worktree", "list", "--porcelain"]);
        assert!(!list.lines().any(|l| l.ends_with("/wt")), "{list}");
        assert!(branch_exists(&repo, "task/r"), "the branch is kept");
    }
}
