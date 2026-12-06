#![allow(clippy::unwrap_used, clippy::expect_used)]
//! `vibe task list` and `vibe task status`, through the real binary: real git worktrees, a
//! scratch store holding a hand-written registry, and cursors written straight to disk.
mod common;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::git::{git, init_repo};
use common::{Out, output};
use serde_json::{Value, json};
use vibe::paths::Paths;
use vibe::workspace::registry::{self, Entry, Repo, State};
use vibe_core::dirs::Env;
use vibe_core::testscratch::scratch;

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

    fn store(&self) -> PathBuf {
        self.base.join("store")
    }

    fn paths(&self) -> Paths {
        let env = Env::new(
            [
                ("HOME".to_string(), self.base.display().to_string()),
                ("VIBE_STORE".to_string(), self.store().display().to_string()),
            ],
            false,
        );
        Paths::from_env(&env).unwrap()
    }

    fn vibe(&self, args: &[&str]) -> Out {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_vibe"));
        cmd.current_dir(self.base.join("cwd"))
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", &self.base)
            .env("VIBE_STORE", self.store())
            .env("VIBE_WORKSPACES", self.base.join("ws"))
            .env("LC_ALL", "C")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .args(args);
        let o = output(&mut cmd).unwrap();
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: o.stdout,
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        }
    }

    /// A workspace `<base>/ws/<id>` with one worktree per name in `repos`, on `task/<id>`.
    fn workspace(&self, id: &str, repos: &[&str], state: State) -> Entry {
        let root = self.base.join("ws").join(id);
        fs::create_dir_all(&root).unwrap();
        let branch = format!("task/{id}");
        let repos = repos
            .iter()
            .map(|name| {
                let main = self.base.join("main").join(id).join(name);
                init_repo(&main);
                let path = root.join(name);
                git(
                    &main,
                    &["worktree", "add", "-b", &branch, path.to_str().unwrap()],
                );
                Repo {
                    name: (*name).to_string(),
                    project: format!("p-{name}"),
                    base: "main".to_string(),
                    path,
                    spec_mode: "repo-first".to_string(),
                    main_checkout: main,
                }
            })
            .collect();
        Entry {
            id: id.to_string(),
            root,
            branch,
            created: "2026-11-29T10:00:00Z".to_string(),
            state,
            repos,
        }
    }

    fn register(&self, entries: Vec<Entry>) {
        fs::create_dir_all(self.store()).unwrap();
        registry::update(&self.paths(), |reg| {
            reg.workspaces = entries;
            Ok(())
        })
        .unwrap();
    }
}

fn write_cursor(root: &Path, flow: &str, phase: &str, feature: &str) {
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

fn write_ledger(root: &Path, lines: &[(&str, &str, &str)]) {
    let dir = root.join(".vibe/run/flow");
    fs::create_dir_all(&dir).unwrap();
    let text: String = lines
        .iter()
        .map(|(ts, from, to)| {
            format!(
                "{{\"ts\":\"{ts}\",\"kind\":\"transition\",\"from\":\"{from}\",\"to\":\"{to}\",\"feature\":\"x\"}}\n"
            )
        })
        .collect();
    fs::write(dir.join("ledger.jsonl"), text).unwrap();
}

fn json_of(out: &Out) -> Value {
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("not JSON ({e}): {}", out.text()))
}

fn row<'a>(doc: &'a Value, id: &str) -> &'a Value {
    doc["workspaces"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == id)
        .unwrap_or_else(|| panic!("no row {id} in {doc}"))
}

#[test]
fn list_shows_idle_midflow_and_corrupt_rows() {
    let fx = Fx::new("st-three");
    let idle = fx.workspace("idle-one", &["api"], State::Ready);
    let mid = fx.workspace("mid-one", &["api"], State::Ready);
    let bad = fx.workspace("bad-one", &["api"], State::Ready);
    write_cursor(&mid.root, "feature", "impl", "login");
    fs::create_dir_all(bad.root.join(".vibe/run/flow")).unwrap();
    fs::write(bad.root.join(".vibe/run/flow/state.json"), "{not json").unwrap();
    fx.register(vec![idle, mid, bad]);

    let out = fx.vibe(&["task", "list"]);
    assert_eq!(out.code, 1, "{}{}", out.text(), out.stderr);
    let text = out.text();
    // The corrupt row does not hide the other two.
    assert!(text.contains("idle-one"), "{text}");
    assert!(text.contains("mid-one"), "{text}");
    assert!(text.contains("feature.impl"), "{text}");
    assert!(text.contains("login"), "{text}");
    assert!(text.contains("bad-one"), "{text}");
    assert!(
        text.contains("problem:") && text.contains("malformed"),
        "{text}"
    );

    let out = fx.vibe(&["task", "list", "--json"]);
    assert_eq!(out.code, 1);
    let doc = json_of(&out);
    assert_eq!(row(&doc, "idle-one")["flow"], "idle");
    assert_eq!(row(&doc, "idle-one")["problems"], json!([]));
    assert_eq!(row(&doc, "mid-one")["flow"], "feature");
    assert_eq!(row(&doc, "mid-one")["phase"], "impl");
    assert_eq!(row(&doc, "mid-one")["feature"], "login");
    assert_eq!(row(&doc, "bad-one")["flow"], "unknown");
    assert!(
        row(&doc, "bad-one")["problems"][0]
            .as_str()
            .unwrap()
            .contains("malformed")
    );
}

#[test]
fn list_counts_uncommitted_across_repos() {
    let fx = Fx::new("st-dirty");
    let ws = fx.workspace("two", &["api", "web"], State::Ready);
    fs::write(ws.repos[0].path.join("a.txt"), "x").unwrap();
    fs::write(ws.repos[0].path.join("b.txt"), "x").unwrap();
    fs::write(ws.repos[1].path.join("c.txt"), "x").unwrap();
    fx.register(vec![ws]);

    let out = fx.vibe(&["task", "status", "two", "--json"]);
    assert_eq!(out.code, 0, "{}{}", out.text(), out.stderr);
    let doc = json_of(&out);
    let r = row(&doc, "two");
    assert_eq!(r["uncommitted"], 3);
    assert_eq!(r["repos"][0]["name"], "api");
    assert_eq!(r["repos"][0]["uncommitted"], 2);
    assert_eq!(r["repos"][1]["uncommitted"], 1);
    assert_eq!(r["repos"][0]["branch"], "task/two");
    assert_eq!(r["repos"][0]["ahead"], 0);
    assert_eq!(r["repos"][0]["behind"], 0);

    let out = fx.vibe(&["task", "list"]);
    assert_eq!(out.code, 0);
    assert!(
        out.text()
            .lines()
            .any(|l| l.contains("two") && l.contains('3'))
    );
}

#[test]
fn ahead_and_behind_count_against_the_base() {
    let fx = Fx::new("st-ahead");
    let ws = fx.workspace("ab", &["api"], State::Ready);
    let repo = &ws.repos[0];
    fs::write(repo.path.join("one.txt"), "1").unwrap();
    common::git::commit_all(&repo.path, "task work");
    fs::write(repo.main_checkout.join("two.txt"), "2").unwrap();
    common::git::commit_all(&repo.main_checkout, "main moved");
    fs::write(repo.main_checkout.join("three.txt"), "3").unwrap();
    common::git::commit_all(&repo.main_checkout, "main moved again");
    fx.register(vec![ws]);

    let doc = json_of(&fx.vibe(&["task", "status", "ab", "--json"]));
    let r = &row(&doc, "ab")["repos"][0];
    assert_eq!(r["ahead"], 1, "{doc}");
    assert_eq!(r["behind"], 2, "{doc}");
}

#[test]
fn deleted_main_checkout_is_a_problem_row_not_a_crash() {
    let fx = Fx::new("st-gone");
    let ok = fx.workspace("fine", &["api"], State::Ready);
    let broken = fx.workspace("broken", &["api", "web"], State::Ready);
    fs::remove_dir_all(&broken.repos[0].main_checkout).unwrap();
    fs::remove_dir_all(&broken.repos[1].path).unwrap();
    fx.register(vec![broken, ok]);

    let out = fx.vibe(&["task", "list", "--json"]);
    assert_eq!(out.code, 1, "{}{}", out.text(), out.stderr);
    let doc = json_of(&out);
    let problems = row(&doc, "broken")["problems"].to_string();
    assert!(problems.contains("main checkout"), "{problems}");
    assert!(problems.contains("worktree"), "{problems}");
    assert!(
        problems.contains("api") && problems.contains("web"),
        "{problems}"
    );
    assert_eq!(row(&doc, "fine")["problems"], json!([]));
}

#[test]
fn missing_workspace_root_is_a_problem_row() {
    let fx = Fx::new("st-noroot");
    let ws = fx.workspace("lost", &["api"], State::Ready);
    fs::remove_dir_all(&ws.root).unwrap();
    fx.register(vec![ws]);

    let out = fx.vibe(&["task", "list", "--json"]);
    assert_eq!(out.code, 1);
    let doc = json_of(&out);
    assert!(
        row(&doc, "lost")["problems"].to_string().contains("root"),
        "{doc}"
    );
}

#[test]
fn status_lists_last_five_transitions() {
    let fx = Fx::new("st-trans");
    let ws = fx.workspace("tr", &["api"], State::Ready);
    write_cursor(&ws.root, "feature", "plan", "x");
    write_ledger(
        &ws.root,
        &[
            ("2026-11-20T10:00:00Z", "idle", "feature.design"),
            ("2026-11-21T10:00:00Z", "feature.design", "feature.plan"),
            ("2026-11-22T10:00:00Z", "feature.plan", "feature.design"),
            ("2026-11-23T10:00:00Z", "feature.design", "feature.plan"),
            ("2026-11-24T10:00:00Z", "feature.plan", "feature.impl"),
            ("2026-11-25T10:00:00Z", "feature.impl", "feature.verify"),
            ("2026-11-26T10:00:00Z", "feature.verify", "feature.impl"),
        ],
    );
    fx.register(vec![ws]);

    let doc = json_of(&fx.vibe(&["task", "status", "tr", "--json"]));
    let t = row(&doc, "tr")["transitions"].as_array().unwrap().clone();
    assert_eq!(t.len(), 5, "{t:?}");
    assert!(t[0].as_str().unwrap().contains("2026-11-22T10:00:00Z"));
    assert!(
        t[4].as_str().unwrap().contains("feature.verify")
            && t[4].as_str().unwrap().contains("feature.impl")
    );

    let out = fx.vibe(&["task", "status", "tr"]);
    assert_eq!(out.code, 0);
    let text = out.text();
    assert!(text.contains("2026-11-26T10:00:00Z"), "{text}");
    assert!(!text.contains("2026-11-20T10:00:00Z"), "{text}");
    assert!(text.contains("api") && text.contains("task/tr"), "{text}");
}

#[test]
fn age_comes_from_the_last_ledger_event_and_flags_stale() {
    let fx = Fx::new("st-stale");
    let old = fx.workspace("old", &["api"], State::Ready);
    write_ledger(
        &old.root,
        &[("2020-01-01T00:00:00Z", "idle", "feature.design")],
    );
    let fresh = fx.workspace("fresh", &["api"], State::Ready);
    // A ledger that carries no readable timestamp falls back to the file's mtime (now).
    let dir = fresh.root.join(".vibe/run/flow");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("ledger.jsonl"), "garbage\n").unwrap();
    fx.register(vec![old, fresh]);

    let doc = json_of(&fx.vibe(&["task", "list", "--json"]));
    let o = row(&doc, "old");
    assert!(o["age_days"].as_u64().unwrap() > 365, "{o}");
    assert_eq!(o["stale"], true);
    let f = row(&doc, "fresh");
    assert_eq!(f["age_days"], 0, "{f}");
    assert_eq!(f["stale"], false);
}

#[test]
fn incomplete_state_is_flagged() {
    let fx = Fx::new("st-incomplete");
    let ws = fx.workspace("half", &["api"], State::Creating);
    fx.register(vec![ws]);

    let doc = json_of(&fx.vibe(&["task", "list", "--json"]));
    assert_eq!(row(&doc, "half")["state"], "incomplete");
    let out = fx.vibe(&["task", "list"]);
    assert!(out.text().contains("incomplete"), "{}", out.text());
}

#[test]
fn one_workspace_cursor_is_never_read_for_another() {
    let fx = Fx::new("st-isolated");
    let a = fx.workspace("aaa", &["api"], State::Ready);
    let b = fx.workspace("bbb", &["api"], State::Ready);
    write_cursor(&a.root, "feature", "impl", "only-a");
    fx.register(vec![a, b]);

    let doc = json_of(&fx.vibe(&["task", "list", "--json"]));
    assert_eq!(row(&doc, "aaa")["feature"], "only-a");
    assert_eq!(row(&doc, "bbb")["flow"], "idle");
    assert_eq!(row(&doc, "bbb")["feature"], Value::Null);
}

#[test]
fn json_matches_schema_fixture() {
    let fx = Fx::new("st-json");
    let ws = fx.workspace("shape", &["api"], State::Ready);
    write_cursor(&ws.root, "feature", "impl", "login");
    write_ledger(
        &ws.root,
        &[("2026-11-24T10:00:00Z", "idle", "feature.design")],
    );
    fx.register(vec![ws]);

    let doc = json_of(&fx.vibe(&["task", "status", "--json"]));
    let contracts = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts");
    let golden: Value = serde_json::from_str(
        &fs::read_to_string(contracts.join("fixtures/task-status/status/valid/full.json")).unwrap(),
    )
    .unwrap();
    let schema: Value = serde_json::from_str(
        &fs::read_to_string(contracts.join("task-status.schema.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(doc["v"], 1);
    assert_eq!(same_shape(&doc, &golden, "$"), Vec::<String>::new());
    // Every field the schema requires is present in the output.
    let required = |def: &str| -> Vec<String> {
        schema["$defs"][def]["required"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_string())
            .collect()
    };
    for key in required("status") {
        assert!(doc.get(&key).is_some(), "status lacks {key}");
    }
    for key in required("workspace") {
        assert!(row(&doc, "shape").get(&key).is_some(), "row lacks {key}");
    }
    for key in required("repo") {
        assert!(
            row(&doc, "shape")["repos"][0].get(&key).is_some(),
            "repo lacks {key}"
        );
    }
}

/// Differences in object keys and JSON types between `got` and the golden `want`; `null` in
/// the golden matches any type (an optional field), and arrays compare their first element.
fn same_shape(got: &Value, want: &Value, at: &str) -> Vec<String> {
    let mut out = Vec::new();
    match (got, want) {
        (Value::Object(g), Value::Object(w)) => {
            for key in w.keys() {
                match g.get(key) {
                    None => out.push(format!("{at}.{key}: missing")),
                    Some(v) => out.extend(same_shape(v, &w[key], &format!("{at}.{key}"))),
                }
            }
            for key in g.keys().filter(|k| !w.contains_key(*k)) {
                out.push(format!("{at}.{key}: not in the golden"));
            }
        }
        (Value::Array(g), Value::Array(w)) => {
            if let (Some(g0), Some(w0)) = (g.first(), w.first()) {
                out.extend(same_shape(g0, w0, &format!("{at}[0]")));
            }
        }
        (_, Value::Null) => {}
        (g, w) if std::mem::discriminant(g) == std::mem::discriminant(w) => {}
        (g, w) => out.push(format!("{at}: got {g}, golden {w}")),
    }
    out
}

#[test]
fn empty_registry_prints_nothing_exit_0() {
    let fx = Fx::new("st-empty");
    let out = fx.vibe(&["task", "list"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert_eq!(out.text(), "");
    let out = fx.vibe(&["task", "list", "--json"]);
    assert_eq!(out.code, 0);
    assert_eq!(json_of(&out), json!({"v": 1, "workspaces": []}));
}

#[test]
fn unknown_id_and_corrupt_registry_exit_1() {
    let fx = Fx::new("st-errors");
    fx.register(vec![fx.workspace("known", &["api"], State::Ready)]);
    let out = fx.vibe(&["task", "status", "nope"]);
    assert_eq!(out.code, 1);
    assert!(out.stderr.starts_with("vibe: "), "{}", out.stderr);
    assert!(out.stderr.contains("nope"));

    fs::write(fx.store().join("workspaces.json"), "{broken").unwrap();
    let out = fx.vibe(&["task", "list"]);
    assert_eq!(out.code, 1);
    assert!(out.stderr.starts_with("vibe: "), "{}", out.stderr);
    assert_eq!(
        fs::read_to_string(fx.store().join("workspaces.json")).unwrap(),
        "{broken"
    );
}
