#![allow(clippy::unwrap_used, clippy::expect_used)]
//! `vibe flow`: the embedded flow tool, run in-process.
mod common;
use common::Home;
use std::ffi::OsString;
use vibe_core::dirs::Env;

#[test]
fn vibe_flow_state_prints_idle_without_cursor() {
    let home = Home::new("flow-state-idle");
    let root = home.path("scratch");
    std::fs::create_dir_all(&root).unwrap();
    let root_arg = root.to_str().unwrap();
    let out = home.vibe(&["flow", "--root", root_arg, "state", "get"], &[]);
    assert_eq!(out.code, 0, "{}", out.stderr);

    let argv: Vec<OsString> = ["vibe-flow", "--root", root_arg, "state", "get"]
        .iter()
        .map(OsString::from)
        .collect();
    let (code, stdout, stderr) = vibe_flow::cli::run(&root, &argv, &vibe_flow::paths::Process);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&stderr));
    assert_eq!(out.stdout, stdout);
    assert!(out.text().contains("idle"), "{}", out.text());
}

#[test]
fn run_flow_reads_env_through_the_adapter() {
    let home = Home::new("flow-adapter");
    let root = home.path("scratch");
    std::fs::create_dir_all(&root).unwrap();
    let env = Env::new(
        [("VIBE_ROOT".to_string(), root.to_string_lossy().into_owned())],
        false,
    );
    let (code, stdout, stderr) = vibe::flow::run_flow(&home.dir, &["state", "get"], &env);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&stderr));
    assert!(String::from_utf8_lossy(&stdout).contains("idle"));
}

#[test]
fn flow_usage_error_exits_1_not_2() {
    let home = Home::new("flow-usage");
    let out = home.vibe(&["flow", "frobnicate"], &[]);
    assert_eq!(out.code, 1, "{}", out.stderr);
}
