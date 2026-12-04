#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The flow crate cannot depend on `vibe-spec`, so `vibe_flow::orders::spec_less`
//! repeats spec-root discovery. This test pins that repetition to the authority:
//! for the same tree and environment, flow's answer must equal
//! `vibe_spec::discover(..) == Err(Miss::NotFound)`. A divergence (an env root,
//! a config `root`, an ancestor, a broken config) goes red here.

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use vibe_core::testscratch::{Scratch, scratch};
use vibe_flow::paths::{Env, FlowPaths};

struct MapEnv(BTreeMap<String, String>);

impl MapEnv {
    fn new(pairs: &[(&str, &str)]) -> MapEnv {
        MapEnv(
            pairs
                .iter()
                .map(|(key, value)| ((*key).to_string(), (*value).to_string()))
                .collect(),
        )
    }
}

impl Env for MapEnv {
    fn get(&self, key: &str) -> Option<String> {
        self.0.get(key).cloned().filter(|value| !value.is_empty())
    }
}

/// `vibe-spec`'s verdict: spec-less only on `NotFound`.
fn spec_says_spec_less(root: &Path, env: Option<&OsStr>) -> bool {
    matches!(
        vibe_spec::discover_root(root, None, env),
        Err(vibe_spec::RootMiss::NotFound)
    )
}

fn flow_says_spec_less(root: &Path, env: &MapEnv) -> bool {
    let paths = FlowPaths::resolve(Some(root), None, root, env);
    vibe_flow::orders::spec_less(&paths)
}

fn assert_agree(name: &str, root: &Path, env: &MapEnv) {
    let spec = spec_says_spec_less(root, env.get("VIBE_SPEC_ROOT").as_deref().map(OsStr::new));
    let flow = flow_says_spec_less(root, env);
    assert_eq!(
        flow, spec,
        "case {name}: flow and vibe-spec disagree on spec-less"
    );
}

fn dir(parent: &Path, rel: &str) -> PathBuf {
    let path = parent.join(rel);
    fs::create_dir_all(&path).expect("fixture dir");
    path
}

fn config(root: &Path, body: &str) {
    dir(root, ".vibe");
    fs::write(root.join(".vibe").join("spec.json"), body).expect("fixture config");
}

fn bare_case(name: &str) -> Scratch {
    scratch("parity", name)
}

#[test]
fn a_bare_directory_is_spec_less() {
    let root = bare_case("bare");
    assert_agree("bare", &root, &MapEnv::new(&[]));
}

#[test]
fn both_root_directories_are_a_root() {
    let roots = ["docs/spec", ".spec"]; // literal
    for rel in roots {
        let root = bare_case("docs-spec");
        dir(&root, rel);
        assert_agree(rel, &root, &MapEnv::new(&[]));
    }
}

#[test]
fn a_git_marker_stops_the_walk_at_the_project() {
    let root = bare_case("git-stop");
    dir(&root, ".git");
    assert_agree("git marker, no root", &root, &MapEnv::new(&[]));
}

#[test]
fn an_ancestor_root_is_found() {
    let root = bare_case("ancestor");
    dir(&root, ".git");
    dir(&root, "docs/spec");
    let nested = root.join("sub/deep");
    fs::create_dir_all(&nested).expect("nested");
    assert_agree("ancestor root", &nested, &MapEnv::new(&[]));
}

#[test]
fn a_config_root_is_found() {
    let root = bare_case("config-root");
    dir(&root, "spec");
    config(&root, "{\"root\": \"spec\"}\n");
    assert_agree("config root", &root, &MapEnv::new(&[]));
}

#[test]
fn a_relative_config_root_resolves_from_its_directory() {
    let root = bare_case("config-ancestor");
    dir(&root, ".git");
    dir(&root, "spec");
    config(&root, "{\"root\": \"spec\"}\n");
    let nested = root.join("sub");
    fs::create_dir_all(&nested).expect("nested");
    assert_agree("ancestor config root", &nested, &MapEnv::new(&[]));
}

#[test]
fn a_config_root_that_names_nothing_is_not_spec_less() {
    let root = bare_case("config-missing");
    dir(&root, ".git");
    config(&root, "{\"root\": \"absent\"}\n");
    assert_agree("missing config root", &root, &MapEnv::new(&[]));
}

#[test]
fn a_malformed_config_is_not_spec_less() {
    let root = bare_case("config-broken");
    dir(&root, ".git");
    config(&root, "{ nope\n");
    assert_agree("malformed config", &root, &MapEnv::new(&[]));
}

#[test]
fn a_non_string_config_root_is_not_spec_less() {
    let root = bare_case("config-type");
    config(&root, "{\"root\": 7}\n");
    assert_agree("typed config root", &root, &MapEnv::new(&[]));
}

#[test]
fn an_env_root_is_found() {
    let root = bare_case("env-root");
    let store = bare_case("env-store");
    dir(&store, "docs/spec");
    let env = MapEnv::new(&[("VIBE_SPEC_ROOT", store.to_str().expect("utf8"))]);
    assert_agree("env root", &root, &env);
}

#[test]
fn an_env_root_that_names_nothing_is_not_spec_less() {
    let root = bare_case("env-missing");
    let env = MapEnv::new(&[("VIBE_SPEC_ROOT", "/nonexistent/vibe-spec/store")]);
    assert_agree("missing env root", &root, &env);
}

#[test]
fn an_empty_env_value_is_ignored() {
    let root = bare_case("env-empty");
    let env = MapEnv::new(&[("VIBE_SPEC_ROOT", "")]);
    assert_agree("empty env root", &root, &env);
}
