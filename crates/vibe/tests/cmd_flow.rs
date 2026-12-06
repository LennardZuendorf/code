#![allow(clippy::unwrap_used, clippy::expect_used)]
//! `vibe flow` and argv0 multicall: thin passthroughs to the `vibe-flow` and `vibe-spec` tools.
mod common;
use common::{Home, Out};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Runs `bin` in `dir` with a clean environment.
fn run_bin(bin: &Path, args: &[&str], dir: &Path) -> Out {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .current_dir(dir)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", dir)
        .env("LC_ALL", "C")
        .env("TZ", "UTC");
    let o = common::output(&mut cmd).unwrap();
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: o.stdout,
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
    }
}

/// The `vibe-flow` binary next to the `vibe` one, built on demand: a bin of another package
/// has no `CARGO_BIN_EXE_` variable.
fn vibe_flow_bin() -> PathBuf {
    let vibe = PathBuf::from(env!("CARGO_BIN_EXE_vibe"));
    let sibling = vibe.with_file_name(format!("vibe-flow{}", std::env::consts::EXE_SUFFIX));
    if !sibling.exists() {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let status =
            common::status(Command::new(cargo).args(["build", "-p", "vibe-flow"])).unwrap();
        assert!(status.success(), "cargo build -p vibe-flow failed");
    }
    assert!(sibling.exists(), "missing {}", sibling.display());
    sibling
}

/// A copy of the `vibe` binary named `name` in a fresh directory.
fn renamed_vibe(home: &Home, name: &str) -> PathBuf {
    let dest = home.path(&format!("multicall/{name}{}", std::env::consts::EXE_SUFFIX));
    common::copy_exec(Path::new(env!("CARGO_BIN_EXE_vibe")), &dest);
    dest
}

#[test]
fn flow_state_get_matches_vibe_flow_binary() {
    let home = Home::new("flow-state-get");
    let flow = vibe_flow_bin();
    let vibe = PathBuf::from(env!("CARGO_BIN_EXE_vibe"));
    for args in [
        &["state", "get"][..],
        &["--version"][..],
        &["--help"][..],
        &["state", "bogus"][..],
        &["hook", "--bogus"][..],
    ] {
        let want = run_bin(&flow, args, &home.dir);
        let mut via_vibe: Vec<&str> = vec!["flow"];
        via_vibe.extend_from_slice(args);
        let got = run_bin(&vibe, &via_vibe, &home.dir);
        assert_eq!(got.code, want.code, "{args:?}: {}", got.stderr);
        assert_eq!(got.stdout, want.stdout, "{args:?}");
        assert_eq!(got.stderr, want.stderr, "{args:?}");
    }
}

#[test]
fn argv0_vibe_spec_dispatches_to_spec() {
    let home = Home::new("argv0-spec");
    let bin = renamed_vibe(&home, "vibe-spec");
    let out = run_bin(&bin, &["--version"], &home.dir);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.text().starts_with("vibe-spec "), "{}", out.text());
}

#[test]
fn argv0_vibe_flow_dispatches_to_flow() {
    let home = Home::new("argv0-flow");
    let bin = renamed_vibe(&home, "vibe-flow");
    let out = run_bin(&bin, &["--version"], &home.dir);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.text().starts_with("vibe-flow "), "{}", out.text());
    let want = run_bin(&vibe_flow_bin(), &["state", "get"], &home.dir);
    let got = run_bin(&bin, &["state", "get"], &home.dir);
    assert_eq!(
        (got.code, got.stdout, got.stderr),
        (want.code, want.stdout, want.stderr)
    );
}

#[test]
fn multicall_names() {
    use std::ffi::OsStr;
    use vibe::{Tool, multicall};
    assert_eq!(multicall(OsStr::new("vibe-spec")), Some(Tool::Spec));
    assert_eq!(
        multicall(OsStr::new("/usr/local/bin/vibe-flow")),
        Some(Tool::Flow)
    );
    assert_eq!(multicall(OsStr::new("vibe")), None);
    assert_eq!(multicall(OsStr::new("")), None);
}

#[test]
fn hook_usage_errors_still_exit_1() {
    let home = Home::new("hook-usage");
    let out = home.vibe(&["hook", "--bogus"], &[]);
    assert_eq!(out.code, 1, "{}", out.stderr);
}

#[test]
fn run_flow_reads_env_through_the_adapter() {
    let home = Home::new("flow-adapter");
    let root = home.path("scratch");
    std::fs::create_dir_all(&root).unwrap();
    let env = vibe_core::dirs::Env::new(
        [("VIBE_ROOT".to_string(), root.to_string_lossy().into_owned())],
        false,
    );
    let (code, stdout, stderr) = vibe::flow::run_flow(&home.dir, &["state", "get"], &env);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&stderr));
    assert!(String::from_utf8_lossy(&stdout).contains("idle"));
}

#[test]
fn render_agents_md_check_passes_in_a_child_under_a_parent_block() {
    let home = Home::new("render-under-parent");
    let work = home.path("work");
    for name in ["a", "b"] {
        std::fs::create_dir_all(work.join(name)).unwrap();
        common::git::init_repo(&work.join(name));
    }
    std::fs::write(
        work.join("CLAUDE.md"),
        "# mine\n\n<!-- vibe:instructions:start -->\n@a/AGENTS.md\n@b/AGENTS.md\n<!-- vibe:instructions:end -->\n",
    )
    .unwrap();
    let vibe = Path::new(env!("CARGO_BIN_EXE_vibe"));
    let child = work.join("a");
    let args = ["flow", "render", "agents-md"];
    let write = run_bin(vibe, &[&args[..], &["--write"]].concat(), &child);
    assert_eq!(write.code, 0, "{}", write.stderr);
    let check = run_bin(vibe, &[&args[..], &["--check"]].concat(), &child);
    assert_eq!(check.code, 0, "{}{}", check.text(), check.stderr);
}
