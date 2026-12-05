#![allow(clippy::unwrap_used, clippy::expect_used)]
//! `state set` as the gate (D27): the negative matrix, one case per illegal
//! `(state, target)` pair derivable from the machine, plus the gated edges, the
//! `idle` escape hatch and the ledger's append side (D28).
//!
//! The matrix is generated, not hand-picked, and its size is asserted against
//! the machine's own numbers: a check that examines nothing must fail loudly.
//!
//! The Stop gate's review branch (vibe-review/11) lives here too: each class
//! is pinned by its exact block text and diffed against the live no-node
//! fallback (`flow/hooks-fallback/stop-gate.sh`) with and without `jq`.

mod support;

use std::fs;
use std::path::Path;

use support::{root, run, write_cursor};
use vibe_flow::machine::{IDLE, Machine, split_target};

fn shipped_machine() -> Machine {
    Machine::load(&support::manifest().join("../../flow")).expect("load the shipped machine")
}

fn cursor_for(state: &str) -> String {
    let (flow, phase) = split_target(state);
    format!("{{\"flow\":\"{flow}\",\"phase\":\"{phase}\",\"feature\":null}}\n")
}

fn ledger(root: &Path) -> Option<String> {
    fs::read_to_string(root.join(".vibe/run/flow/ledger.jsonl")).ok()
}

/// Every `(current, target)` pair the machine does **not** allow, plus the
/// counts the assertion below pins them to.
fn illegal_pairs(machine: &Machine) -> (Vec<(String, String)>, usize, usize) {
    let states = machine.state_keys();
    let edges: usize = states.iter().map(|state| machine.next(state).len()).sum();
    let mut illegal = Vec::new();
    for current in &states {
        for target in &states {
            let legal = target == IDLE || machine.next(current).iter().any(|key| key == target);
            if !legal {
                illegal.push((current.clone(), target.clone()));
            }
        }
    }
    (illegal, edges, states.len())
}

#[test]
fn every_illegal_pair_is_refused_and_writes_nothing() {
    let machine = shipped_machine();
    let (illegal, edges, states) = illegal_pairs(&machine);

    // The two data preconditions the closed form relies on: `idle` is not in
    // its own `next`, and every other state lists it. Without them the count
    // below would be measuring a shape the machine no longer has.
    assert!(!machine.next(IDLE).iter().any(|key| key == IDLE));
    for state in machine.state_keys().iter().filter(|key| *key != IDLE) {
        assert!(
            machine.next(state).iter().any(|key| key == IDLE),
            "{state} does not list idle"
        );
    }
    // legal pairs = the machine's 30 edges + idle -> idle; the rest must all be
    // here, so a shrinking matrix cannot pass silently.
    assert_eq!(illegal.len(), states * states - edges - 1);
    assert_eq!(
        illegal.len(),
        138,
        "the shipped machine has 138 illegal pairs"
    );
    println!(
        "illegal-edge cases: {} ({} states x {} states, {} legal edges + idle->idle)",
        illegal.len(),
        states,
        states,
        edges
    );

    let root = root("gate-illegal");
    let cursor = root.join(".vibe/run/flow/state.json");
    for (current, target) in &illegal {
        write_cursor(&root, &cursor_for(current));
        let before = fs::read(&cursor).expect("cursor");
        let ledger_before = ledger(&root);
        let (code, stdout, stderr) = run(&root, &["state", "set", target]);
        assert_eq!(code, 1, "{current} -> {target} must be refused");
        assert!(stdout.is_empty(), "{current} -> {target}: {stdout}");
        assert!(
            stderr.contains(&format!("'{target}' is not in next of '{current}'.")),
            "{current} -> {target}: {stderr}"
        );
        assert_eq!(
            fs::read(&cursor).expect("cursor"),
            before,
            "{current} -> {target} rewrote the cursor"
        );
        assert_eq!(
            ledger(&root),
            ledger_before,
            "{current} -> {target} appended a ledger line"
        );
    }
}

#[test]
fn idle_is_legal_from_every_state_and_records_the_hop() {
    let machine = shipped_machine();
    let root = root("gate-idle");
    let ledger_path = root.join(".vibe/run/flow/ledger.jsonl");
    let mut lines = 0;
    for state in machine.state_keys() {
        write_cursor(&root, &cursor_for(&state));
        let (code, stdout, stderr) = run(&root, &["state", "set", IDLE]);
        assert_eq!(code, 0, "{state} -> idle: {stderr}");
        assert_eq!(
            stdout,
            "-> idle\n   next: setup.detect, strategy.brainstorm, feature.design, quick.triage\n"
        );
        lines += 1;
        let text = fs::read_to_string(&ledger_path).expect("ledger");
        assert_eq!(text.lines().count(), lines, "{state}");
        let last = text.lines().last().expect("a line");
        assert!(
            last.contains(&format!("\"from\":\"{state}\",\"to\":\"{IDLE}\"")),
            "{state}: {last}"
        );
        assert!(!last.contains("confirm"), "{state}: {last}");
    }
}

#[test]
fn every_gated_edge_needs_confirm_and_names_its_requirement() {
    let machine = shipped_machine();
    let gates = machine.gates();
    assert_eq!(
        gates.len(),
        3,
        "the shipped machine has three gates: {gates:?}"
    );

    let root = root("gate-gated");
    for key in &gates {
        let (current, target) = key.split_once('>').expect("gate key shape");
        // A gate on a non-edge would be dead teeth: pin that none is.
        assert!(
            machine.next(current).iter().any(|next| next == target),
            "{key} is not a legal edge"
        );
        let requirement = machine.gate_text(current, target).expect("gate text");

        write_cursor(&root, &cursor_for(current));
        let before = fs::read(root.join(".vibe/run/flow/state.json")).expect("cursor");
        let ledger_before = ledger(&root);

        let (code, stdout, stderr) = run(&root, &["state", "set", target]);
        assert_eq!(code, 1, "{key} without --confirm");
        assert!(stdout.is_empty());
        assert!(
            stderr.starts_with(&format!(
                "vibe state: ERROR: '{current}' -> '{target}' is a human gate: {requirement}.\n"
            )),
            "{key}: {stderr}"
        );
        assert_eq!(
            fs::read(root.join(".vibe/run/flow/state.json")).expect("cursor"),
            before,
            "{key} rewrote the cursor"
        );
        assert_eq!(ledger(&root), ledger_before, "{key} appended a ledger line");

        let (code, stdout, stderr) = run(&root, &["state", "set", target, "--confirm"]);
        assert_eq!(code, 0, "{key} with --confirm: {stderr}");
        assert!(stdout.starts_with(&format!("-> {target}\n")), "{stdout}");
        let text = fs::read_to_string(root.join(".vibe/run/flow/ledger.jsonl")).expect("ledger");
        let last = text.lines().last().expect("a line");
        assert!(
            last.contains(&format!(
                "\"from\":\"{current}\",\"to\":\"{target}\",\"feature\":null,\"confirm\":true"
            )),
            "{key}: {last}"
        );
    }
}

#[test]
fn a_corrupt_cursor_still_degrades_to_idle_and_still_accepts_it() {
    let root = root("gate-corrupt");
    let dir = root.join(".vibe/run/flow");
    fs::create_dir_all(&dir).expect("cursor dir");
    for body in ["not json at all", "[1,2]", "{\"flow\":7}"] {
        fs::write(dir.join("state.json"), body).expect("write");
        let (code, stdout, stderr) = run(&root, &["state", "set", IDLE]);
        assert_eq!(code, 0, "{body}: {stderr}");
        assert_eq!(
            stdout,
            "-> idle\n   next: setup.detect, strategy.brainstorm, feature.design, quick.triage\n"
        );
        assert!(stderr.is_empty(), "{body}: {stderr}");
    }
    // And a cursor that names a state the machine does not know is not a
    // legal starting point for anything but the abort.
    fs::write(
        dir.join("state.json"),
        "{\"flow\":\"bogus\",\"phase\":\"state\",\"feature\":null}",
    )
    .expect("write");
    let (code, _, stderr) = run(&root, &["state", "set", "feature.design"]);
    assert_eq!(code, 1, "{stderr}");
    assert!(
        stderr.contains("is not in next of 'bogus.state'"),
        "{stderr}"
    );
    assert!(
        stderr.contains("run `vibe state set idle` to recover"),
        "{stderr}"
    );
    assert_eq!(run(&root, &["state", "set", IDLE]).0, 0);
}

// ---------------------------------------------------------------------------
// vibe-review/11 — the Stop gate reads review-bound evidence. Unix only: the
// cases diff against the bash fallback and plant a symlink.
// ---------------------------------------------------------------------------

#[cfg(unix)]
mod review_binding {
    use super::{Path, fs, split_target, support};
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use support::{paths_for, scratch};
    use vibe_core::testscratch::Scratch;

    const RUN_ID: &str = "rev-0123456789ab-1";
    const ABORT: &str = "  not verifying? abort with: vibe flow state set idle\n";
    /// The frozen fallback still prints the retired `set-state.sh` abort hint; the
    /// port re-pointed it to `vibe flow state set` (design 7) and the divergence is
    /// pinned in `tests/parity/flow.json`. Normalise only that line so review
    /// binding stays a byte-for-byte comparison.
    const LEGACY_ABORT: &str =
        "  not verifying? abort with: bash .agents/skills/vibe/scripts/set-state.sh idle\n";
    const RERUN: &str = "  re-run the review with: vibe-flow review --record\n";

    fn cand(lead: char) -> String {
        format!(
            "git-object:{lead}{}",
            "0123456789abcdef0123456789abcdef0123456"
        )
    }

    fn front(verdict: &str, run: &str, candidate: &str) -> String {
        format!(
            "---\nverdict: {verdict}\nrun: {run}\ncandidate: {candidate}\n---\n\ncommands + output\n"
        )
    }

    fn record(verdict: &str, candidate: &str) -> String {
        format!("{{\"verdict\":\"{verdict}\",\"candidate\":\"{candidate}\"}}\n")
    }

    /// What sits at `reviews/<run>/verdict.json`.
    enum Store {
        None,
        File(String),
        /// A directory in place of the file: a real read error, also as root.
        Dir,
        /// `reviews/<run>` is a regular file, so the parent is not a directory.
        RunIsFile,
        Dangling,
    }

    struct Bound {
        root: Scratch,
        receipt: PathBuf,
        verdict_file: PathBuf,
    }

    /// A legacy install (cursor, machine and the real `detect-context.sh`, which
    /// the bash fallback's jq leg runs) with the receipt at the runtime path the
    /// review engine writes. No git: the receipt rule is existence-only, so the
    /// binding alone decides.
    fn bound(name: &str, state: &str, receipt_body: &str, store: Store) -> Bound {
        let root = scratch(name);
        let repo = support::manifest().join("../..");
        let vibe = root.join(".agents/skills/vibe");
        fs::create_dir_all(vibe.join("scripts")).expect("scripts");
        fs::copy(
            repo.join("flow/state-machine.json"),
            vibe.join("state-machine.json"),
        )
        .expect("machine");
        fs::copy(
            repo.join("flow/scripts/detect-context.sh"),
            vibe.join("scripts/detect-context.sh"),
        )
        .expect("detect");
        let (flow, phase) = split_target(state);
        let feature = if flow == "feature" {
            "\"demo\""
        } else {
            "null"
        };
        fs::write(
            vibe.join("state.json"),
            format!("{{\"flow\":\"{flow}\",\"phase\":\"{phase}\",\"feature\":{feature}}}\n"),
        )
        .expect("cursor");
        let evidence = root.join(".vibe/run/flow/evidence");
        fs::create_dir_all(&evidence).expect("evidence");
        let receipt = evidence.join(if flow == "feature" {
            "feature-demo.md"
        } else {
            "quick.md"
        });
        fs::write(&receipt, receipt_body).expect("receipt");
        let run_dir = root.join(".vibe/run/flow/reviews").join(RUN_ID);
        let verdict_file = run_dir.join("verdict.json");
        fs::create_dir_all(run_dir.parent().expect("reviews")).expect("reviews");
        match store {
            Store::None => {}
            Store::File(body) => {
                fs::create_dir_all(&run_dir).expect("run dir");
                fs::write(&verdict_file, body).expect("verdict.json");
            }
            Store::Dir => fs::create_dir_all(&verdict_file).expect("dir in place"),
            Store::RunIsFile => fs::write(&run_dir, "not a dir\n").expect("run file"),
            Store::Dangling => {
                fs::create_dir_all(&run_dir).expect("run dir");
                std::os::unix::fs::symlink(run_dir.join("nowhere"), &verdict_file)
                    .expect("symlink");
            }
        }
        Bound {
            root,
            receipt,
            verdict_file,
        }
    }

    fn relay(root: &Path) -> String {
        fs::read_to_string(root.join(".agents/skills/vibe/warnings.log")).unwrap_or_default()
    }

    fn stop_rust(root: &Path, stdin: &str) -> (u8, String, String) {
        let _ = fs::remove_file(root.join(".agents/skills/vibe/warnings.log"));
        let out = vibe_flow::hook::stop(&paths_for(root), stdin.as_bytes());
        assert_eq!(out.stdout, "", "the Stop gate never writes stdout");
        (out.code, out.stderr, relay(root))
    }

    /// A PATH farm of the tools the bash suites' `mkshim` links, minus `jq`.
    fn no_jq_path() -> Scratch {
        let dir = scratch("no-jq-farm");
        let path = std::env::var_os("PATH").unwrap_or_default();
        for tool in [
            "bash", "sh", "mkdir", "dirname", "basename", "date", "mktemp", "mv", "cp", "rm",
            "rmdir", "sed", "grep", "head", "tail", "cat", "env", "awk", "find", "readlink", "ln",
            "chmod", "cmp", "diff", "sort", "cksum", "git",
        ] {
            if let Some(found) = std::env::split_paths(&path)
                .map(|d| d.join(tool))
                .find(|p| p.is_file())
            {
                std::os::unix::fs::symlink(found, dir.join(tool)).expect("shim");
            }
        }
        assert!(dir.join("bash").exists(), "no bash to shim");
        assert!(!dir.join("jq").exists());
        dir
    }

    /// The no-jq farm with `sed` replaced by GNU sed in `--posix` mode, which
    /// rejects GNU-only BRE (`\|`) the way BSD sed on macOS does. `None` when the
    /// host sed is not GNU (then the plain farm already runs a non-GNU sed).
    fn posix_sed_farm() -> Option<Scratch> {
        let farm = no_jq_path();
        let real = fs::read_link(farm.join("sed")).ok()?;
        let gnu = Command::new(&real)
            .args(["--posix", "-n", "p"])
            .stdin(Stdio::null())
            .output()
            .is_ok_and(|o| o.status.success());
        if !gnu {
            return None;
        }
        fs::remove_file(farm.join("sed")).expect("unshim sed");
        let wrapper = format!("#!/bin/sh\nexec '{}' --posix \"$@\"\n", real.display());
        fs::write(farm.join("sed"), wrapper).expect("posix sed");
        let mut mode = fs::metadata(farm.join("sed")).expect("mode").permissions();
        std::os::unix::fs::PermissionsExt::set_mode(&mut mode, 0o755);
        fs::set_permissions(farm.join("sed"), mode).expect("chmod");
        Some(farm)
    }

    /// Strips the frozen predicate-3 nudge the live fallback still emits with jq;
    /// the Rust port deleted it with the engine (R6).
    fn without_pred3(text: &str, prefix: &str) -> String {
        text.lines()
            .filter(|l| {
                !(l.starts_with(&format!("{prefix}still in ")) && l.ends_with("(warn-only)"))
            })
            .map(|l| format!("{l}\n"))
            .collect()
    }

    fn stop_bash(root: &Path, stdin: &str, farm: Option<&Path>) -> (u8, String, String) {
        let _ = fs::remove_file(root.join(".agents/skills/vibe/warnings.log"));
        let script = support::manifest().join("../../flow/hooks-fallback/stop-gate.sh");
        let mut command = match farm {
            Some(farm) => {
                let mut c = Command::new(farm.join("bash"));
                c.env_clear().env("PATH", farm);
                c
            }
            None => Command::new("bash"),
        };
        let mut child = command
            .arg(&script)
            .current_dir(root)
            .env("CLAUDE_PROJECT_DIR", root)
            .env("GIT_CEILING_DIRECTORIES", root.parent().expect("parent"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn bash");
        std::io::Write::write_all(&mut child.stdin.take().expect("stdin"), stdin.as_bytes())
            .expect("feed stdin");
        let out = child.wait_with_output().expect("bash");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "");
        (
            u8::try_from(out.status.code().expect("exit code")).expect("u8 code"),
            without_pred3(
                &String::from_utf8_lossy(&out.stderr).replace(LEGACY_ABORT, ABORT),
                "vibe-gate: ",
            ),
            without_pred3(&relay(root), "gate: "),
        )
    }

    /// Runs the Rust gate, then the live bash fallback with and without jq, and
    /// asserts all three answered the same bytes. Returns the Rust answer.
    fn three_way(case: &Bound, stdin: &str) -> (u8, String, String) {
        let rust = stop_rust(&case.root, stdin);
        let farm = no_jq_path();
        let with_jq = stop_bash(&case.root, stdin, None);
        let without_jq = stop_bash(&case.root, stdin, Some(&farm));
        assert_eq!(with_jq, rust, "bash (ambient PATH) vs rust");
        assert_eq!(without_jq, rust, "bash (no jq) vs rust");
        rust
    }

    #[test]
    fn an_unbound_receipt_keeps_the_receipt_rule_byte_for_byte() {
        for (i, body) in [
            "commands + output\n".to_string(),
            "---\nverdict: gaps_found\ncandidate: x\n---\n".to_string(),
            format!("---\nrun: {RUN_ID}\n"),
            format!("---\n  run: {RUN_ID}\n---\n"),
            format!("---\r\nrun: {RUN_ID}\r\n---\r\n"),
        ]
        .iter()
        .enumerate()
        {
            let case = bound(&format!("unbound-{i}"), "feature.verify", body, Store::None);
            assert_eq!(
                three_way(&case, "{}"),
                (0, String::new(), String::new()),
                "{body:?}"
            );
        }
    }

    #[test]
    fn a_bound_passed_with_a_matching_run_passes() {
        let c = cand('0');
        let case = bound(
            "bound-passed",
            "feature.verify",
            &front("passed", RUN_ID, &c),
            Store::File(record("passed", &c)),
        );
        assert_eq!(three_way(&case, "{}"), (0, String::new(), String::new()));
    }

    /// macOS CI found it: without jq the fallback read `stop_hook_active` with a
    /// GNU-only `\|`, so BSD sed never matched and every re-entrant stop blocked.
    #[test]
    fn the_re_entrant_stop_passes_without_jq_on_a_posix_only_sed() {
        let c = cand('0');
        let case = bound(
            "posix-sed",
            "feature.verify",
            &front("gaps_found", RUN_ID, &c),
            Store::File(record("gaps_found", &c)),
        );
        let farm = posix_sed_farm().unwrap_or_else(no_jq_path);
        let first = stop_bash(&case.root, "{}", Some(&farm));
        assert_eq!(first.0, 2, "the first stop blocks: {first:?}");
        assert_eq!(
            stop_bash(&case.root, "{\"stop_hook_active\":true}", Some(&farm)),
            (0, String::new(), String::new())
        );
    }

    #[test]
    fn a_bound_gaps_found_blocks_once_and_the_re_entrant_stop_passes() {
        let c = cand('0');
        let case = bound(
            "bound-gaps",
            "feature.verify",
            &front("gaps_found", RUN_ID, &c),
            Store::File(record("gaps_found", &c)),
        );
        let expected = format!(
            "vibe-gate: BLOCKED — the review verdict is gaps_found, not passed.\n  receipt: {}\n  run: {RUN_ID}\n  route the findings back with set-state.sh feature.impl and fix them, or re-run the review with: vibe-flow review --record\n{ABORT}",
            case.receipt.display()
        );
        assert_eq!(three_way(&case, "{}"), (2, expected, String::new()));
        assert_eq!(
            three_way(&case, "{\"stop_hook_active\":true}"),
            (0, String::new(), String::new())
        );

        let quick = bound(
            "bound-human",
            "quick.verify",
            &front("human_needed", RUN_ID, &c),
            Store::File(record("human_needed", &c)),
        );
        let (code, stderr, _) = three_way(&quick, "{}");
        assert_eq!(code, 2);
        assert!(
            stderr.starts_with(
                "vibe-gate: BLOCKED — the review verdict is human_needed, not passed.\n"
            ),
            "{stderr}"
        );
        assert!(
            stderr.contains("set-state.sh quick.fix and fix them"),
            "{stderr}"
        );
    }

    #[test]
    fn a_forged_binding_naming_a_missing_run_blocks_and_names_it() {
        let case = bound(
            "forged",
            "feature.verify",
            &front("passed", RUN_ID, &cand('0')),
            Store::None,
        );
        let expected = format!(
            "vibe-gate: BLOCKED — the evidence receipt is bound to a review run that does not exist.\n  receipt: {}\n  run: {RUN_ID}\n  missing: {}\n{RERUN}{ABORT}",
            case.receipt.display(),
            case.verdict_file.display()
        );
        assert_eq!(three_way(&case, "{}"), (2, expected, String::new()));
        // No store at all is the same answer.
        fs::remove_dir_all(case.root.join(".vibe/run/flow/reviews")).expect("drop store");
        assert_eq!(three_way(&case, "{}").0, 2);
    }

    #[test]
    fn a_run_that_disagrees_blocks_and_names_only_the_differing_field() {
        let (c0, c1) = (cand('0'), cand('1'));
        let cases = [
            (
                front("passed", RUN_ID, &c0),
                record("passed", &c1),
                format!("  candidate: receipt '{c0}' | run '{c1}'\n"),
            ),
            (
                front("passed", RUN_ID, &c0),
                record("gaps_found", &c0),
                "  verdict: receipt 'passed' | run 'gaps_found'\n".to_string(),
            ),
            (
                front("gaps_found", RUN_ID, &c0),
                record("passed", &c1),
                format!(
                    "  verdict: receipt 'gaps_found' | run 'passed'\n  candidate: receipt '{c0}' | run '{c1}'\n"
                ),
            ),
            (
                format!("---\nverdict: passed\nrun: {RUN_ID}\n---\n"),
                record("passed", &c0),
                format!("  candidate: receipt (none) | run '{c0}'\n"),
            ),
            (
                format!("---\nverdict: pas\u{e9}\nrun: {RUN_ID}\ncandidate: {c0}\n---\n"),
                record("passed", &c0),
                "  verdict: receipt (unprintable) | run 'passed'\n".to_string(),
            ),
        ];
        for (i, (body, rec, mismatch)) in cases.into_iter().enumerate() {
            let case = bound(
                &format!("mismatch-{i}"),
                "feature.verify",
                &body,
                Store::File(rec),
            );
            let expected = format!(
                "vibe-gate: BLOCKED — the evidence receipt does not match its review run.\n  receipt: {}\n  run: {RUN_ID}\n{mismatch}{RERUN}{ABORT}",
                case.receipt.display()
            );
            assert_eq!(
                three_way(&case, "{}"),
                (2, expected, String::new()),
                "case {i}"
            );
        }
    }

    #[test]
    fn a_verdict_json_that_is_not_the_one_line_record_blocks() {
        let c = cand('0');
        let good = record("passed", &c);
        for (i, rec) in [
            good.trim_end().to_string(),
            format!("{good}\n"),
            format!("{good}\0"),
            good.replace("\":\"", "\": \""),
            String::new(),
        ]
        .into_iter()
        .enumerate()
        {
            let case = bound(
                &format!("malformed-{i}"),
                "feature.verify",
                &front("passed", RUN_ID, &c),
                Store::File(rec),
            );
            let expected = format!(
                "vibe-gate: BLOCKED — the review run's verdict.json is not the one-line record a review writes.\n  receipt: {}\n  run: {RUN_ID}\n  verdict file: {}\n{RERUN}{ABORT}",
                case.receipt.display(),
                case.verdict_file.display()
            );
            assert_eq!(
                three_way(&case, "{}"),
                (2, expected, String::new()),
                "case {i}"
            );
        }
    }

    #[test]
    fn an_invalid_run_id_blocks() {
        for (i, run_id) in ["rev-XYZ", "../../evidence", ""].into_iter().enumerate() {
            let case = bound(
                &format!("invalid-{i}"),
                "feature.verify",
                &front("passed", run_id, &cand('0')),
                Store::None,
            );
            let expected = format!(
                "vibe-gate: BLOCKED — the evidence receipt names an invalid review run id.\n  receipt: {}\n  run: must match rev-<12 hex>-<number>\n{RERUN}{ABORT}",
                case.receipt.display()
            );
            assert_eq!(
                three_way(&case, "{}"),
                (2, expected, String::new()),
                "{run_id:?}"
            );
        }
    }

    /// The container runs as root, so `chmod 000` cannot make a file unreadable;
    /// these are the real OS errors it can produce.
    #[test]
    fn a_store_that_exists_but_cannot_be_read_falls_back_to_the_receipt_rule() {
        let warn = format!(
            "review run {RUN_ID}: verdict.json could not be read — applying the receipt rule only. (warn-only)"
        );
        for (i, store) in [Store::Dir, Store::RunIsFile, Store::Dangling]
            .into_iter()
            .enumerate()
        {
            let case = bound(
                &format!("unreadable-{i}"),
                "feature.verify",
                &front("passed", RUN_ID, &cand('0')),
                store,
            );
            assert_eq!(
                three_way(&case, "{}"),
                (0, format!("vibe-gate: {warn}\n"), format!("gate: {warn}\n")),
                "case {i}"
            );
        }
    }

    #[test]
    fn the_receipt_rule_still_runs_first() {
        let c = cand('0');
        let case = bound(
            "receipt-first",
            "feature.verify",
            &front("gaps_found", RUN_ID, &c),
            Store::File(record("gaps_found", &c)),
        );
        // A real repository with one tracked file edited after the receipt: the
        // staleness block wins and the binding is never consulted.
        for args in [
            &["init", "-q"][..],
            &["config", "user.email", "t@t"],
            &["config", "user.name", "t"],
            &["config", "commit.gpgsign", "false"],
        ] {
            git(&case.root, args);
        }
        fs::write(case.root.join("src.txt"), "v1\n").expect("src");
        git(&case.root, &["add", "src.txt"]);
        git(&case.root, &["commit", "-qm", "init"]);
        fs::write(case.root.join("src.txt"), "v2\n").expect("edit");
        let past =
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_577_836_800);
        fs::File::options()
            .write(true)
            .open(&case.receipt)
            .expect("receipt")
            .set_modified(past)
            .expect("backdate receipt");
        let expected = format!(
            "vibe-gate: BLOCKED — the evidence receipt is stale.\n  receipt: {}\n  changed after it was written: src.txt\n  re-run verification and rewrite the receipt with fresh commands + output.\n{ABORT}",
            case.receipt.display()
        );
        assert_eq!(three_way(&case, "{}"), (2, expected, String::new()));
    }

    fn git(root: &Path, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .env("GIT_CEILING_DIRECTORIES", root.parent().expect("parent"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status()
            .expect("git");
        assert!(status.success(), "git {args:?}");
    }
}
