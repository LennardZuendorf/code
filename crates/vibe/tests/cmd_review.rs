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
    home.write_exec("exe/vibe-flow", FAKE);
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
    home.write_exec("exe/vibe-flow", FAKE);
    let vibe = vibe_copy(&home);
    let out = run(&home, &vibe, &["review"], &[]);
    assert_eq!(lines(&out), ["<review>"]);
}

#[cfg(unix)]
#[test]
fn exit_codes_0_to_3_are_relayed() {
    let home = Home::new("review-codes");
    home.write_exec("exe/vibe-flow", FAKE);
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
    home.write_exec("exe/vibe-flow", FAKE);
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
        "vibe: vibe-flow is not installed; install it from a vibe release (or run `vibe install`), never from npm\n"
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
    // A sibling that is not executable is not even a candidate, so nothing is refused either:
    // the message stays the "not installed" one rather than accusing a file nothing tried.
    home.write("exe/vibe-flow", FAKE);
    let vibe = vibe_copy(&home);
    let out = run(&home, &vibe, &["review"], &[]);
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("is not installed"), "{stderr}");
    assert!(!stderr.contains("refusing"), "{stderr}");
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
            "vibe: refusing {}: it is not the engine this vibe ships; \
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
fn a_decoy_on_path_is_refused_without_being_executed() {
    // The defect #206 names: the identity probe ran every candidate, so a hostile `vibe-flow`
    // on PATH got a process even when it lost the verdict. This decoy answers the probe and
    // records that it ran; after the fix the marker never exists.
    let home = Home::new("review-decoy-marker");
    let marker = home.path("ran");
    home.write_exec(
        "bin/vibe-flow",
        &format!(
            "#!/bin/sh\nprintf ran >> '{}'\nprintf 'vibe-multicall 0.0.0\\n'\nexit 0\n",
            marker.display()
        ),
    );
    let vibe = vibe_copy(&home);
    let out = run(&home, &vibe, &["review"], &[]);
    assert!(!marker.exists(), "the decoy was executed");
    assert_eq!(out.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("refusing"), "{stderr}");
}

#[cfg(unix)]
#[test]
fn a_symlinked_alias_is_accepted_without_being_probed() {
    let home = Home::new("review-symlink-alias");
    let vibe = vibe_copy(&home);
    std::os::unix::fs::symlink(&vibe, home.path("exe/vibe-flow")).unwrap();
    let out = run(&home, &vibe, &["review", "--help"], &[]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("vibe-flow review"),
        "the alias did not reach the flow review command: {:?}",
        lines(&out)
    );
}

#[cfg(unix)]
#[test]
fn a_copied_alias_is_accepted_without_being_probed() {
    let home = Home::new("review-copy-alias");
    let vibe = vibe_copy(&home);
    // `install.sh` falls back to a copy when it cannot link: same bytes, different inode.
    common::own_exec(
        Path::new(env!("CARGO_BIN_EXE_vibe")),
        &home.path("exe/vibe-flow"),
    );
    let out = run(&home, &vibe, &["review", "--help"], &[]);
    assert_eq!(
        out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("vibe-flow review"));
}

#[cfg(unix)]
#[test]
fn a_descendant_holding_the_probe_open_does_not_block() {
    // A candidate can answer, leave a child holding its stdout and exit. The wait returns at
    // once, but a pipe read would block until that child goes — the answer is collected through
    // a file so nothing a descendant holds can stall the gate.
    let home = Home::new("review-probe-descendant");
    home.write_exec(
        "exe/vibe-flow",
        "#!/bin/sh\nif [ \"$1\" = --vibe-multicall ]; then printf 'vibe-multicall 9.9.9\\n'; sleep 30 & exit 0; fi\nexit 0\n",
    );
    let vibe = vibe_copy(&home);
    let start = std::time::Instant::now();
    let out = run(&home, &vibe, &["review"], &[]);
    let elapsed = start.elapsed();
    assert_eq!(out.status.code(), Some(0));
    assert!(
        elapsed < std::time::Duration::from_secs(10),
        "the gate waited on a descendant holding the probe open: {elapsed:?}"
    );
}

#[cfg(unix)]
#[test]
fn a_sibling_that_hangs_is_refused_within_the_timeout() {
    let home = Home::new("review-hang");
    home.write_exec("exe/vibe-flow", "#!/bin/sh\nexec sleep 30\n");
    let vibe = vibe_copy(&home);
    let start = std::time::Instant::now();
    let out = run(&home, &vibe, &["review"], &[]);
    let elapsed = start.elapsed();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        elapsed < std::time::Duration::from_secs(10),
        "vibe review waited for a hung candidate: {elapsed:?}"
    );
    assert!(String::from_utf8_lossy(&out.stderr).contains("refusing"));
}

#[cfg(unix)]
#[test]
fn an_engine_that_answers_the_probe_runs_review_with_the_tail() {
    let home = Home::new("review-probe-ok");
    home.write_exec("exe/vibe-flow", FAKE);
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
fn a_refused_sibling_does_not_release_path_engines() {
    // Resolution continues past a refused sibling only to the next *trusted* directory. A PATH
    // entry is a stranger: it is not run to identify itself, so a decoy that answers the probe
    // there stays unrun and the sibling is what gets named.
    let home = Home::new("review-sibling-foreign");
    let foreign = home.write_exec(
        "exe/vibe-flow",
        "#!/bin/sh\nprintf 'vibe-flow 1.0.5 (ZebraRoy/vibe-flow)\\n'\nexit 0\n",
    );
    home.write_exec("bin/vibe-flow", FAKE);
    let vibe = vibe_copy(&home);
    let out = run(&home, &vibe, &["review", "--json"], &[]);
    assert_eq!(out.status.code(), Some(1));
    assert!(
        out.stdout.is_empty(),
        "the PATH engine ran: {:?}",
        lines(&out)
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("refusing"), "{stderr}");
    assert!(stderr.contains(&foreign.display().to_string()), "{stderr}");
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
