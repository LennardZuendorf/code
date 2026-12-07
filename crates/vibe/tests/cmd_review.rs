#![allow(clippy::unwrap_used, clippy::expect_used)]
//! `vibe review` forwards its whole tail to `vibe-flow review` (vibe-review/13, R1).
mod common;
use common::{Home, copy_exec};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const FAKE: &str = "#!/bin/sh\n\
if [ \"$1\" = --vibe-multicall ]; then printf 'vibe-multicall 0.0.0\\n'; exit 0; fi\n\
for a in \"$@\"; do printf '<%s>\\n' \"$a\"; done\n\
if [ -n \"$FAKE_KILL\" ]; then kill -TERM $$; fi\n\
exit \"${FAKE_CODE:-0}\"\n";

/// `vibe` copied to `<home>/exe/vibe`, so its sibling directory is the fixture's own and the
/// repository's `target/debug/vibe-flow` is never a sibling.
fn vibe_copy(home: &Home) -> PathBuf {
    let dst = home.path("exe/vibe");
    copy_exec(Path::new(env!("CARGO_BIN_EXE_vibe")), &dst);
    dst
}

fn run(home: &Home, vibe: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let path = std::env::join_paths([home.path("bin"), "/usr/bin".into(), "/bin".into()]).unwrap();
    let mut cmd = Command::new(vibe);
    cmd.args(args)
        .current_dir(&home.dir)
        .env_clear()
        .env("PATH", path)
        .env("HOME", &home.dir);
    for (k, v) in env {
        cmd.env(k, v);
    }
    common::output(&mut cmd).unwrap()
}

fn lines(out: &Output) -> Vec<String> {
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect()
}

#[cfg(unix)]
#[test]
fn argv_is_relayed_exactly() {
    let home = Home::new("review-argv");
    home.write_exec("bin/vibe-flow", FAKE);
    let vibe = vibe_copy(&home);
    let tail = ["--help", "--", "has space", "--base=main", "fetch", ""];
    let mut args = vec!["review"];
    args.extend(tail);
    let out = run(&home, &vibe, &args, &[]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        lines(&out),
        [
            "<review>",
            "<--help>",
            "<-->",
            "<has space>",
            "<--base=main>",
            "<fetch>",
            "<>"
        ]
    );
}

#[cfg(unix)]
#[test]
fn bare_review_forwards_only_the_subcommand() {
    let home = Home::new("review-bare");
    home.write_exec("bin/vibe-flow", FAKE);
    let vibe = vibe_copy(&home);
    let out = run(&home, &vibe, &["review"], &[]);
    assert_eq!(lines(&out), ["<review>"]);
}

#[cfg(unix)]
#[test]
fn exit_codes_0_to_3_are_relayed() {
    let home = Home::new("review-codes");
    home.write_exec("bin/vibe-flow", FAKE);
    let vibe = vibe_copy(&home);
    for code in ["0", "1", "2", "3"] {
        let out = run(&home, &vibe, &["review"], &[("FAKE_CODE", code)]);
        assert_eq!(
            out.status.code(),
            Some(code.parse().unwrap()),
            "code {code}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_signal_killed_engine_is_still_a_signal_death() {
    use std::os::unix::process::ExitStatusExt;
    let home = Home::new("review-signal");
    home.write_exec("bin/vibe-flow", FAKE);
    let vibe = vibe_copy(&home);
    let out = run(&home, &vibe, &["review"], &[("FAKE_KILL", "1")]);
    assert_eq!(out.status.signal(), Some(15), "{:?}", out.status);
}

#[cfg(unix)]
#[test]
fn missing_engine_refuses_with_exit_1() {
    let home = Home::new("review-missing");
    let vibe = vibe_copy(&home);
    let out = run(&home, &vibe, &["review", "--help"], &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    assert_eq!(
        String::from_utf8_lossy(&out.stderr),
        "vibe: vibe-flow is not installed; vibe review needs it on PATH\n"
    );
}

#[cfg(unix)]
#[test]
fn a_sibling_of_the_executable_beats_path() {
    let home = Home::new("review-sibling");
    home.write_exec("bin/vibe-flow", "#!/bin/sh\nexit 9\n");
    home.write_exec("exe/vibe-flow", FAKE);
    let vibe = vibe_copy(&home);
    let out = run(&home, &vibe, &["review"], &[("FAKE_CODE", "4")]);
    assert_eq!(out.status.code(), Some(4), "the PATH decoy won");
}

#[cfg(unix)]
#[test]
fn a_non_executable_sibling_is_skipped() {
    let home = Home::new("review-sibling-plain");
    home.write("exe/vibe-flow", FAKE);
    home.write_exec("bin/vibe-flow", FAKE);
    let vibe = vibe_copy(&home);
    let out = run(&home, &vibe, &["review"], &[("FAKE_CODE", "5")]);
    assert_eq!(out.status.code(), Some(5));
}

#[cfg(unix)]
#[test]
fn a_foreign_engine_on_path_is_refused() {
    let home = Home::new("review-foreign");
    let foreign = home.write_exec(
        "bin/vibe-flow",
        "#!/bin/sh\nprintf 'vibe-flow 1.0.5 (ZebraRoy/vibe-flow)\n'\nexit 0\n",
    );
    let vibe = vibe_copy(&home);
    let out = run(&home, &vibe, &["review", "--base", "main"], &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty(), "the decoy ran: {:?}", lines(&out));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains(&format!(
            "vibe: refusing {}: it does not answer the vibe multicall probe; \
             install vibe-flow from a vibe release, not from npm",
            foreign.display()
        )),
        "{stderr}"
    );
    assert!(
        !stderr.contains("1.0.5"),
        "the foreign version leaked: {stderr}"
    );
}

#[cfg(unix)]
#[test]
fn an_engine_that_answers_the_probe_runs_review_with_the_tail() {
    let home = Home::new("review-probe-ok");
    home.write_exec("bin/vibe-flow", FAKE);
    let vibe = vibe_copy(&home);
    let out = run(&home, &vibe, &["review", "--base", "main", "fetch"], &[]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        lines(&out),
        ["<review>", "<--base>", "<main>", "<fetch>"],
        "the genuine engine must receive `review` plus the whole tail"
    );
}

#[cfg(unix)]
#[test]
fn no_engine_at_all_is_missing_not_refused() {
    let home = Home::new("review-missing-only");
    let vibe = vibe_copy(&home);
    let out = run(&home, &vibe, &["review"], &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("vibe-flow is not installed"),
        "expected the missing message: {stderr}"
    );
    assert!(
        !stderr.contains("refusing"),
        "nothing was found, so nothing may be refused: {stderr}"
    );
}

#[cfg(unix)]
#[test]
fn a_sibling_that_answers_the_probe_beats_an_answering_path_engine() {
    let home = Home::new("review-sibling-probe");
    home.write_exec(
        "bin/vibe-flow",
        "#!/bin/sh\nif [ \"$1\" = --vibe-multicall ]; then printf 'vibe-multicall 9.9.9\\n'; exit 0; fi\nprintf 'path:%s\\n' \"$1\"\n",
    );
    home.write_exec(
        "exe/vibe-flow",
        "#!/bin/sh\nif [ \"$1\" = --vibe-multicall ]; then printf 'vibe-multicall 9.9.9\\n'; exit 0; fi\nprintf 'sibling:%s\\n' \"$1\"\n",
    );
    let vibe = vibe_copy(&home);
    let out = run(&home, &vibe, &["review"], &[]);
    assert_eq!(lines(&out), ["sibling:review"], "the PATH engine won");
}

#[cfg(unix)]
#[test]
fn a_sibling_that_fails_the_probe_falls_through_to_path() {
    let home = Home::new("review-sibling-foreign");
    home.write_exec(
        "exe/vibe-flow",
        "#!/bin/sh\nprintf 'vibe-flow 1.0.5 (ZebraRoy/vibe-flow)\n'\nexit 0\n",
    );
    home.write_exec("bin/vibe-flow", FAKE);
    let vibe = vibe_copy(&home);
    let out = run(&home, &vibe, &["review", "--json"], &[]);
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(lines(&out), ["<review>", "<--json>"]);
}

#[cfg(unix)]
#[test]
fn resolve_names_the_first_foreign_candidate_as_refused() {
    let home = Home::new("review-resolve-refused");
    home.write_exec("bin/vibe-flow", "#!/bin/sh\nexit 0\n");
    let path = std::env::join_paths([home.path("bin")]).unwrap();
    assert_eq!(
        vibe::cmd::review::resolve(None, Some(path.as_os_str())),
        vibe::cmd::review::Engine::Refused(home.path("bin/vibe-flow"))
    );
}

#[test]
fn help_lists_review() {
    let home = Home::new("review-help");
    let out = home.vibe(&["--help"], &[]);
    assert_eq!(out.code, 0);
    assert!(out.text().contains("review"), "{}", out.text());
}

#[test]
fn review_adds_no_tool_crate_edge() {
    let manifest =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml")).unwrap();
    let mut in_table = false;
    let mut deps = Vec::new();
    for line in manifest.lines() {
        let t = line.trim();
        if t.starts_with('[') {
            in_table = t.contains("dependencies");
            continue;
        }
        if in_table && !t.is_empty() && !t.starts_with('#') {
            if let Some((name, _)) = t.split_once('=') {
                deps.push(name.trim().to_string());
            }
        }
    }
    assert!(
        deps.iter().any(|d| d == "vibe-spec"),
        "population: {deps:?}"
    );
    // main already links vibe-flow for the embedded `vibe flow`; the review
    // forwarder must not add a third tool-crate edge.
    assert!(
        deps.iter().any(|d| d == "vibe-flow"),
        "population: {deps:?}"
    );
    assert!(!deps.iter().any(|d| d == "vibe-instruct"), "{deps:?}");
}
