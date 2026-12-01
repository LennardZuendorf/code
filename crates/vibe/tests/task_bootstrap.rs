#![allow(clippy::unwrap_used, clippy::expect_used)]
//! Bootstrap of a task workspace: the root tree, the AGENTS.md blocks, the cursor seed and
//! the per-repo run directories, over real git scratch repositories.
mod common;
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use common::git::{commit_all, git, init_repo};
use vibe::paths::Paths;
use vibe::workspace::bootstrap;
use vibe::workspace::registry::{Entry, Repo, State};
use vibe_core::dirs::Env;
use vibe_core::markers::{self, Style};
use vibe_core::testscratch::scratch;

const ID: &str = "login-fix";

/// The real flow data shipped by this repository, copied into a fixture repo.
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

/// Puts the data `FlowPaths` needs into `repo/.agents/skills/vibe` and commits it.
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

struct Fixture {
    base: PathBuf,
    env: Env,
    paths: Paths,
    root: PathBuf,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let base = scratch("vibe", name).to_path_buf();
        let env = Env::new(
            [
                ("HOME".to_string(), base.display().to_string()),
                (
                    "VIBE_STORE".to_string(),
                    base.join("store").display().to_string(),
                ),
                (
                    "VIBE_WORKSPACES".to_string(),
                    base.join("ws").display().to_string(),
                ),
            ],
            false,
        );
        let paths = Paths::from_env(&env).unwrap();
        let root = base.join("ws").join(ID);
        fs::create_dir_all(&root).unwrap();
        Fixture {
            base,
            env,
            paths,
            root,
        }
    }

    /// A main checkout `<base>/main/<name>` plus its worktree `<root>/<name>` on the task branch.
    fn repo(&self, name: &str, flow: bool) -> Repo {
        let main = self.base.join("main").join(name);
        init_repo(&main);
        if flow {
            add_flow_data(&main);
        }
        let path = self.root.join(name);
        let branch = format!("task/{ID}");
        git(
            &main,
            &["worktree", "add", "-b", &branch, path.to_str().unwrap()],
        );
        Repo {
            name: name.to_string(),
            project: format!("p-{name}"),
            base: "main".to_string(),
            path,
            spec_mode: "repo-first".to_string(),
            main_checkout: main,
        }
    }

    fn entry(&self, repos: Vec<Repo>) -> Entry {
        Entry {
            id: ID.to_string(),
            root: self.root.clone(),
            branch: format!("task/{ID}"),
            created: "2026-11-29T10:00:00Z".to_string(),
            state: State::Creating,
            repos,
        }
    }

    fn run(&self, entry: &Entry, brief: Option<&str>) -> Result<Vec<String>, String> {
        bootstrap::run(&self.env, &self.paths, entry, brief)
    }
}

/// Every path under `dir` with its kind and bytes (or link target), for whole-tree comparison.
fn snapshot(dir: &Path) -> BTreeMap<String, String> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, String>) {
        for item in fs::read_dir(dir).unwrap() {
            let path = item.unwrap().path();
            let rel = path.strip_prefix(base).unwrap().display().to_string();
            let meta = fs::symlink_metadata(&path).unwrap();
            if meta.file_type().is_symlink() {
                out.insert(
                    rel,
                    format!("link {}", fs::read_link(&path).unwrap().display()),
                );
            } else if meta.is_dir() {
                out.insert(rel.clone(), "dir".to_string());
                // A worktree's git dir is not ours to compare.
                if path.file_name().is_some_and(|n| n == ".git") {
                    continue;
                }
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

fn exclude_file(repo: &Repo) -> PathBuf {
    let common = git(&repo.path, &["rev-parse", "--git-common-dir"]);
    let common = PathBuf::from(common.trim());
    let common = if common.is_absolute() {
        common
    } else {
        repo.path.join(common)
    };
    common.join("info/exclude")
}

fn agents_md(fx: &Fixture) -> String {
    fs::read_to_string(fx.root.join("AGENTS.md")).unwrap()
}

fn cursor(fx: &Fixture) -> PathBuf {
    fx.root.join(".vibe/run/flow/state.json")
}

fn flow_state_get(fx: &Fixture) -> String {
    let root = fx.root.to_str().unwrap();
    let (code, stdout, stderr) =
        vibe::flow::run_flow(&fx.root, &["--root", root, "state", "get"], &fx.env);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&stderr));
    String::from_utf8_lossy(&stdout).into_owned()
}

#[test]
fn bootstrap_creates_expected_tree() {
    let fx = Fixture::new("bs-tree");
    let primary = fx.repo("api", true);
    let other = fx.repo("web", false);
    fs::create_dir_all(primary.path.join("docs/spec")).unwrap();
    fs::write(
        primary.path.join("docs/spec/lessons.md"),
        "# Lessons\n\n### Pin the api version\n\n**Rule:** Pin the api version.\n**Tags:** api, deps\n",
    )
    .unwrap();
    let entry = fx.entry(vec![primary.clone(), other.clone()]);
    let advice = fx.run(&entry, None).unwrap();

    let r = &fx.root;
    assert_eq!(
        fs::read_to_string(r.join(".vibe/spec.json")).unwrap(),
        "{\"root\":\"spec\"}\n"
    );
    for dir in ["specs", "plans"] {
        assert!(
            r.join("spec/docs/superpowers")
                .join(dir)
                .join(".gitkeep")
                .is_file()
        );
    }
    assert!(r.join(".vibe/run").is_dir());
    assert!(r.join(".vibe/providers/flow.json").is_file());
    assert_eq!(
        fs::read_link(r.join(".agents/flow")).unwrap(),
        PathBuf::from("../api/.agents/skills/vibe")
    );
    assert!(r.join(".agents/flow/state-machine.json").is_file());
    assert_eq!(
        fs::read_link(r.join("CLAUDE.md")).unwrap(),
        PathBuf::from("AGENTS.md")
    );
    assert!(!r.join("brief.md").exists());
    assert!(!cursor(&fx).exists(), "no brief, so the cursor stays idle");

    let text = agents_md(&fx);
    for owner in ["workspace", "lessons", "flow"] {
        assert!(
            markers::find(&text, Style::Html, owner).unwrap().is_some(),
            "missing block {owner}"
        );
    }
    assert!(text.contains("## What this is"));
    assert!(text.contains("Pin the api version"), "{text}");
    for fragment in ["05-workspace.md", "07-lessons.md", "20-flow.md"] {
        assert!(r.join(".vibe/run/agents-md").join(fragment).is_file());
    }

    for repo in [&primary, &other] {
        assert!(repo.path.join(".vibe/run").is_dir());
        fs::write(repo.path.join(".vibe/run/probe"), "x").unwrap();
        // Only this test's own untracked `docs/` fixture may show; nothing of bootstrap's.
        let status = git(&repo.path, &["status", "--porcelain"]);
        assert!(
            status.lines().all(|l| l == "?? docs/"),
            "{}: .vibe/run must be ignored and no tracked file touched: {status}",
            repo.name
        );
        let exclude = fs::read_to_string(exclude_file(repo)).unwrap();
        assert_eq!(exclude.lines().filter(|l| *l == "/.vibe/run/").count(), 1);
    }

    assert_eq!(
        advice,
        vec!["advice: no spec root in web — its lessons were skipped".to_string()]
    );
}

#[test]
fn second_run_is_byte_identical() {
    let fx = Fixture::new("bs-idem");
    let primary = fx.repo("api", true);
    let other = fx.repo("web", false);
    let entry = fx.entry(vec![primary.clone(), other.clone()]);
    let first_advice = fx.run(&entry, Some("Fix the login redirect.\n")).unwrap();
    let before = snapshot(&fx.root);
    let exclude_before = fs::read(exclude_file(&primary)).unwrap();

    let second_advice = fx.run(&entry, Some("Fix the login redirect.\n")).unwrap();
    assert_eq!(snapshot(&fx.root), before);
    assert_eq!(fs::read(exclude_file(&primary)).unwrap(), exclude_before);
    assert_eq!(first_advice, second_advice);

    // A resume without the brief argument keeps the stored brief and the same instructions.
    fx.run(&entry, None).unwrap();
    assert_eq!(snapshot(&fx.root), before);
}

#[test]
fn never_seeds_over_existing_cursor() {
    let fx = Fixture::new("bs-cursor");
    let primary = fx.repo("api", true);
    let entry = fx.entry(vec![primary]);
    fs::create_dir_all(cursor(&fx).parent().unwrap()).unwrap();
    let existing = "{\n  \"flow\": \"feature\",\n  \"phase\": \"plan\",\n  \"feature\": \"other\",\n  \"updated\": \"2026-01-01T00:00:00Z\"\n}\n";
    fs::write(cursor(&fx), existing).unwrap();

    fx.run(&entry, Some("Fix the login redirect.\n")).unwrap();
    assert_eq!(fs::read_to_string(cursor(&fx)).unwrap(), existing);
    assert!(fx.root.join("brief.md").is_file());
}

#[test]
fn resume_without_a_brief_does_not_seed_a_missing_cursor() {
    let fx = Fixture::new("bs-resume-nobrief");
    let primary = fx.repo("api", true);
    let entry = fx.entry(vec![primary]);
    fx.run(&entry, Some("Fix the login redirect.\n")).unwrap();
    assert!(cursor(&fx).is_file(), "the first run seeds the cursor");
    fs::remove_file(cursor(&fx)).unwrap();

    // brief.md is still there, but this run was given no brief: design 5.5 seeds only on a brief.
    fx.run(&entry, None).unwrap();
    assert!(fx.root.join("brief.md").is_file(), "the stored brief stays");
    assert!(
        !cursor(&fx).exists(),
        "a resume without --brief must not seed the cursor"
    );
}

#[test]
fn missing_flow_data_gives_advice_and_continues() {
    let fx = Fixture::new("bs-noflow");
    let primary = fx.repo("api", false);
    let entry = fx.entry(vec![primary.clone()]);
    let advice = fx.run(&entry, Some("Fix the login redirect.\n")).unwrap();

    let expected = "advice: no repo flow data in api — .agents/flow/ or .agents/skills/vibe/ has no state-machine.json; the workspace runs without the flow".to_string();
    assert!(advice.contains(&expected), "{advice:?}");
    assert!(fs::symlink_metadata(fx.root.join(".agents/flow")).is_err());
    assert!(!cursor(&fx).exists(), "no flow, so no cursor seed");
    assert!(!fx.root.join(".vibe/providers/flow.json").exists());
    let text = agents_md(&fx);
    assert!(markers::find(&text, Style::Html, "flow").unwrap().is_none());
    assert!(
        markers::find(&text, Style::Html, "workspace")
            .unwrap()
            .is_some()
    );
    assert!(
        markers::find(&text, Style::Html, "lessons")
            .unwrap()
            .is_some()
    );
    // The rest of the workspace is still provisioned.
    assert!(fx.root.join(".vibe/spec.json").is_file());
    assert!(fx.root.join("brief.md").is_file());
    assert!(primary.path.join(".vibe/run").is_dir());
}

#[test]
fn brief_seeds_feature_design_cursor() {
    let fx = Fixture::new("bs-brief");
    let primary = fx.repo("api", true);
    let entry = fx.entry(vec![primary]);
    fx.run(&entry, Some("Fix the login redirect.\n")).unwrap();

    assert_eq!(
        fs::read_to_string(fx.root.join("brief.md")).unwrap(),
        "Fix the login redirect.\n"
    );
    assert!(cursor(&fx).is_file());
    let state = flow_state_get(&fx);
    assert!(state.contains("\"phase\": \"design\""), "{state}");
    assert!(state.contains(&format!("\"feature\": \"{ID}\"")), "{state}");
    assert!(agents_md(&fx).contains("Fix the login redirect."));
}

#[test]
fn differing_brief_is_refused() {
    let fx = Fixture::new("bs-differ");
    let primary = fx.repo("api", true);
    let entry = fx.entry(vec![primary]);
    fx.run(&entry, Some("First brief.\n")).unwrap();
    let before = snapshot(&fx.root);

    let err = fx.run(&entry, Some("A different brief.\n")).unwrap_err();
    assert_eq!(
        err,
        format!("brief differs — edit {}/brief.md", fx.root.display())
    );
    assert_eq!(snapshot(&fx.root), before, "a refused run changes nothing");
    // The same brief is a no-op, not an error.
    fx.run(&entry, Some("First brief.\n")).unwrap();
    assert_eq!(snapshot(&fx.root), before);
}

#[test]
fn refuses_a_claude_md_that_is_not_our_link() {
    let fx = Fixture::new("bs-claude-md");
    let primary = fx.repo("api", true);
    let entry = fx.entry(vec![primary]);
    fs::write(fx.root.join("CLAUDE.md"), "mine\n").unwrap();
    let err = fx.run(&entry, None).unwrap_err();
    assert!(err.contains("CLAUDE.md"), "{err}");
    assert_eq!(
        fs::read_to_string(fx.root.join("CLAUDE.md")).unwrap(),
        "mine\n"
    );
}

#[test]
fn refuses_a_flow_link_to_somewhere_else() {
    let fx = Fixture::new("bs-flow-link");
    let primary = fx.repo("api", true);
    let entry = fx.entry(vec![primary]);
    fs::create_dir_all(fx.root.join(".agents")).unwrap();
    std::os::unix::fs::symlink("/elsewhere", fx.root.join(".agents/flow")).unwrap();
    let err = fx.run(&entry, None).unwrap_err();
    assert!(err.contains(".agents/flow"), "{err}");
    assert_eq!(
        fs::read_link(fx.root.join(".agents/flow")).unwrap(),
        PathBuf::from("/elsewhere")
    );
}

#[test]
fn spec_project_show_resolves_inside_worktree() {
    let fx = Fixture::new("bs-spec-show");
    let primary = fx.repo("api", true);
    let entry = fx.entry(vec![primary.clone()]);
    fx.run(&entry, None).unwrap();

    let runtime = vibe_spec::Runtime {
        cwd: primary.main_checkout.clone(),
        env: [
            ("HOME", fx.base.to_str().unwrap()),
            ("VIBE_STORE", fx.base.join("store").to_str().unwrap()),
        ]
        .into_iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)))
        .collect(),
    };
    let spec = |cwd: &Path, args: &[&str]| {
        let mut runtime = runtime.clone();
        runtime.cwd = cwd.to_path_buf();
        let mut argv = vec![OsString::from("vibe-spec")];
        argv.extend(args.iter().map(OsString::from));
        vibe_spec::run_cli(&argv, &runtime, &mut std::io::empty())
    };
    let init = spec(
        &primary.main_checkout,
        &[
            "project",
            "init",
            "--mode",
            "repo-first",
            "--name",
            "api-proj",
        ],
    );
    assert_eq!(init.exit, 0, "{}", String::from_utf8_lossy(&init.stderr));

    let main_show = spec(&primary.main_checkout, &["project", "show"]);
    assert_eq!(
        main_show.exit,
        0,
        "{}",
        String::from_utf8_lossy(&main_show.stderr)
    );
    let show = spec(&primary.path, &["project", "show"]);
    assert_eq!(show.exit, 0, "{}", String::from_utf8_lossy(&show.stderr));
    let text = String::from_utf8_lossy(&show.stdout);
    assert!(text.contains("api-proj"), "{text}");
    assert_eq!(
        show.stdout, main_show.stdout,
        "same project from a worktree"
    );
}
