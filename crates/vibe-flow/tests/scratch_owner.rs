#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The fixture owner is the instrument, not a convention.
//!
//! Every `vibe-flow` test root is a `vibe_core::testscratch::Scratch`. Its `Drop`
//! removes the directory it made, so a passing suite leaves `$TMPDIR` as it found it.
//! Both assertions fail the moment a helper goes back to returning a bare `PathBuf`:
//! a `PathBuf` still derefs to the same path, so the test compiles, and the directory
//! then survives the drop. That is the shape of the regression (#160) these pin.

mod support;

use std::fs;
use std::path::PathBuf;

#[test]
fn a_support_root_is_reclaimed_when_its_owner_drops() {
    let root = support::root("reclaimed");
    let dir: PathBuf = root.to_path_buf();
    assert!(dir.is_dir(), "a root is a real directory");
    drop(root);
    assert!(!dir.exists(), "a scratch root must not outlive its owner");
}

#[test]
fn a_helper_built_root_is_reclaimed_through_the_support_scratch() {
    // `root()` is built on `scratch()`: if the inner helper handed back a bare path,
    // the outer owner would drop before the test ends and the tree would vanish here.
    let root = support::root("helper-chain");
    let dir: PathBuf = root.to_path_buf();
    let data = root.join(".agents").join("flow").join("state-machine.json");
    assert!(
        data.is_file(),
        "the helper's own writes survive while it is alive"
    );
    drop(root);
    assert!(
        !dir.exists(),
        "the helper chain must reclaim the whole tree"
    );
}

#[test]
fn a_plain_scratch_is_reclaimed_and_leaves_no_sibling_behind() {
    let scratch = support::scratch("plain");
    let dir: PathBuf = scratch.to_path_buf();
    let container = dir
        .parent()
        .expect("scratch lives in a container")
        .to_path_buf();
    fs::write(dir.join("probe"), "x").unwrap();
    drop(scratch);
    assert!(!dir.exists(), "the scratch workspace is gone");
    assert!(
        !container.exists(),
        "the private container goes with the workspace"
    );
}
