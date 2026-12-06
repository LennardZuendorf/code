#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The fixture harness's own cost, pinned.
//!
//! Two properties keep the suite's disk use bounded, and each of them is one line away
//! from being lost again: a fixture home is reclaimed when it goes out of scope, and an
//! execut'd copy of the binary is a hardlink rather than 108 MB of bytes. Both
//! assertions fail the moment the property is removed, so neither can pass vacuously.
mod common;

use common::{Home, copy_exec};
use std::path::Path;

#[test]
fn a_fixture_home_is_reclaimed_when_it_goes_out_of_scope() {
    let home = Home::new("cost-home");
    let dir = home.dir.clone();
    let container = dir.parent().unwrap().to_path_buf();
    assert!(dir.is_dir(), "a home is a real directory");
    drop(home);
    assert!(
        !dir.exists(),
        "a home must not outlive the test that made it"
    );
    assert!(
        !container.exists(),
        "the container goes with it, not only the workspace"
    );
}

#[test]
fn a_task_fixture_keeps_its_scratch_root_alive_and_reclaims_it() {
    let fx = common::ws::Fx::new("cost-owner");
    assert!(
        fx.base.is_dir(),
        "the fixture handed out a path it had already deleted: the scratch owner was \
         dropped at the end of `new` instead of being held by the fixture (#175's trap)"
    );
    let base = fx.base.clone();
    drop(fx);
    assert!(!base.exists(), "the fixture root must not outlive the test");
}

#[cfg(unix)]
#[test]
fn a_copied_binary_shares_the_source_inode() {
    use std::os::unix::fs::MetadataExt;
    let home = Home::new("cost-exec");
    let dest = home.path("bin/vibe");
    let src = Path::new(env!("CARGO_BIN_EXE_vibe"));
    copy_exec(src, &dest);
    let cost = std::fs::metadata(src).unwrap().len() / (1024 * 1024);
    // `assert_eq!` (not `assert!`) prints both identities on a failure, which is what
    // tells a reader the fixture went back to a full copy.
    assert_eq!(
        (
            std::fs::metadata(&dest).unwrap().dev(),
            std::fs::metadata(&dest).unwrap().ino()
        ),
        (
            std::fs::metadata(src).unwrap().dev(),
            std::fs::metadata(src).unwrap().ino()
        ),
        "a private copy would cost {cost} MB per fixture"
    );
}
