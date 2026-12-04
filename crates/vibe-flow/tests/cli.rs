#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The CLI surface: exit codes and stdout/stderr bytes per subcommand.

mod support;

use std::ffi::OsString;
use std::fs;
use std::path::Path;

use support::{
    MapEnv, install_policy, run, run_argv, run_with, scratch, shipped_policy, write_cursor,
};

const IDLE_CURSOR: &str = "{\n  \"flow\": \"idle\",\n  \"phase\": \"idle\",\n  \"feature\": null,\n  \"updated\": null,\n  \"state\": \"idle\"\n}\n";

// --- spec-less mode ---------------------------------------------------------------------

const IDLE_FULL: &str = "state=idle · no active flow · pick a flow → vibe-flow state set {setup.detect | strategy.brainstorm | feature.design | quick.triage}\n";
const IDLE_SPEC_LESS: &str = "state=idle · no active flow · spec-less (no spec root) · pick a flow → vibe-flow state set {setup.detect | quick.triage} · strategy/feature need: vibe spec init\n";

fn record_spec_less(root: &Path) {
    fs::create_dir_all(root.join(".vibe")).expect("config dir");
    fs::write(
        root.join(".vibe/spec.json"),
        "{\"specMode\": \"spec-less\"}\n",
    )
    .expect("config");
}

#[test]
fn idle_orders_offer_only_reachable_flows_when_spec_less() {
    let root = support::root("idle-spec-less");
    record_spec_less(&root);
    let (code, stdout, stderr) = run(&root, &["orders"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, IDLE_SPEC_LESS);
    assert!(!stdout.contains("strategy."), "{stdout}");
    assert!(!stdout.contains("feature."), "{stdout}");
    assert!(stderr.is_empty(), "{stderr}");
}

#[test]
fn a_spec_root_keeps_the_full_idle_routing() {
    let root = support::root("idle-spec-root");
    record_spec_less(&root);
    fs::create_dir_all(root.join("docs/spec")).expect("spec root");
    let (code, stdout, _) = run(&root, &["orders"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, IDLE_FULL);
}

#[test]
fn an_unrecorded_absence_is_also_spec_less() {
    let root = support::root("idle-unrecorded");
    let (code, stdout, _) = run(&root, &["orders"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, IDLE_SPEC_LESS);
}

/// A root nested under a parent, carrying the shipped machine, so discovery can
/// walk past it.
fn root_under(parent: &Path, name: &str) -> std::path::PathBuf {
    let root = parent.join(name);
    let data = root.join(".agents").join("flow");
    fs::create_dir_all(&data).expect("data home");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../flow/state-machine.json"),
        data.join("state-machine.json"),
    )
    .expect("copy machine");
    root
}

#[test]
fn an_env_backed_spec_root_wins_over_spec_less() {
    let root = support::root("idle-env-root");
    let store = support::scratch("env-spec-store");
    fs::create_dir_all(store.join("docs").join("spec")).expect("env root");
    let env = MapEnv::new(&[("VIBE_SPEC_ROOT", store.to_str().expect("utf8"))]);
    let (code, stdout, stderr) = run_with(&root, &["orders"], &env);
    assert_eq!(code, 0);
    assert_eq!(stdout, IDLE_FULL, "an env-backed root must route fully");
    assert!(stderr.is_empty(), "{stderr}");
    let (code, rendered, _) = run_with(&root, &["render", "agents-md"], &env);
    assert_eq!(code, 0);
    assert!(
        !rendered.contains("## Spec mode"),
        "the env-backed root must suppress the spec-less block: {rendered}"
    );
}

#[test]
fn an_ancestor_spec_root_is_not_spec_less() {
    let repo = support::scratch("ancestor-repo");
    fs::create_dir_all(repo.join(".git")).expect("git marker");
    fs::create_dir_all(repo.join("docs").join("spec")).expect("ancestor root");
    let root = root_under(&repo, "sub");
    let (code, stdout, _) = run(&root, &["orders"]);
    assert_eq!(code, 0);
    assert_eq!(
        stdout, IDLE_FULL,
        "an ancestor root must win over the absence"
    );
}

#[test]
fn a_config_named_root_is_not_spec_less() {
    let root = support::root("config-root");
    fs::create_dir_all(root.join("custom-spec")).expect("config root");
    fs::create_dir_all(root.join(".vibe")).expect("config dir");
    fs::write(
        root.join(".vibe/spec.json"),
        "{\"root\": \"custom-spec\"}\n",
    )
    .expect("config");
    let (code, stdout, _) = run(&root, &["orders"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, IDLE_FULL);
}

#[test]
fn a_broken_config_is_not_reported_as_healthy_spec_less() {
    let root = support::root("broken-config");
    fs::create_dir_all(root.join(".vibe")).expect("config dir");
    fs::write(root.join(".vibe/spec.json"), "{ nope\n").expect("config");
    let (code, stdout, _) = run(&root, &["orders"]);
    assert_eq!(code, 0);
    assert_eq!(
        stdout, IDLE_FULL,
        "a malformed config is an error, never a healthy spec-less repo"
    );
    let (_, rendered, _) = run(&root, &["render", "agents-md"]);
    assert!(!rendered.contains("## Spec mode"), "{rendered}");
}

#[test]
fn the_rendered_block_names_spec_less_when_no_root() {
    let root = support::root("render-spec-less");
    record_spec_less(&root);
    let (code, stdout, _) = run(&root, &["render", "agents-md"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("## Spec mode"), "{stdout}");
    assert!(stdout.contains("setup and quick"), "{stdout}");
    assert!(stdout.contains("vibe spec init"), "{stdout}");
    fs::create_dir_all(root.join("docs/spec")).expect("spec root");
    let (code, plain, _) = run(&root, &["render", "agents-md"]);
    assert_eq!(code, 0);
    assert!(!plain.contains("## Spec mode"), "{plain}");
}

#[test]
fn state_get_prints_the_idle_cursor() {
    let root = support::root("get-idle");
    let (code, stdout, stderr) = run(&root, &["state", "get"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, IDLE_CURSOR);
    assert!(stderr.is_empty());
}

#[test]
fn state_get_reports_a_corrupt_cursor_on_stderr() {
    let root = support::root("get-corrupt");
    write_cursor(&root, "{ nope");
    let (code, stdout, stderr) = run(&root, &["state", "get"]);
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert!(
        stderr.starts_with("vibe state: ERROR: cursor at "),
        "{stderr}"
    );
    assert!(stderr.contains("is malformed: "), "{stderr}");
    assert!(stderr.ends_with('\n'));
}

#[test]
fn state_set_without_a_target_is_a_usage_error() {
    let root = support::root("set-usage");
    let (code, stdout, stderr) = run(&root, &["state", "set"]);
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert_eq!(
        stderr,
        "vibe state: ERROR: no target state given. Usage: vibe state set <flow.phase> [feature]\n"
    );
}

#[test]
fn state_set_refuses_an_unknown_target_with_the_sorted_state_list() {
    let root = support::root("set-unknown");
    let (code, stdout, stderr) = run(&root, &["state", "set", "nope"]);
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    let lines: Vec<&str> = stderr.lines().collect();
    assert_eq!(lines.len(), 2, "{stderr}");
    assert_eq!(lines[0], "vibe state: ERROR: 'nope' is not a known state.");
    assert_eq!(
        lines[1],
        "vibe state: Known states: feature.compound, feature.design, feature.impl, feature.plan, feature.verify, idle, quick.fix, quick.triage, quick.verify, setup.apply, setup.detect, strategy.brainstorm, strategy.spec"
    );
}

#[test]
fn state_set_writes_and_echoes_the_next_states() {
    let root = support::root("set-ok");
    assert_eq!(run(&root, &["state", "set", "feature.design", "auth"]).0, 0);
    let (code, stdout, stderr) = run(&root, &["state", "set", "feature.plan", "auth"]);
    assert_eq!(code, 0);
    assert_eq!(
        stdout,
        "-> feature.plan\n   next: feature.impl, feature.design, idle\n"
    );
    assert!(stderr.is_empty());
    let cursor = fs::read_to_string(root.join(".vibe/run/flow/state.json")).expect("cursor");
    assert!(cursor.starts_with("{\n  \"flow\": \"feature\",\n  \"phase\": \"plan\",\n  \"feature\": \"auth\",\n  \"updated\": \""), "{cursor}");
}

// Rewritten for F7: `idle -> feature.impl` is neither a legal next nor an
// ungated edge, so the warning is reached by walking design -> plan instead.
#[test]
fn state_set_warns_about_a_feature_state_without_a_feature() {
    let root = support::root("set-warn");
    assert_eq!(run(&root, &["state", "set", "feature.design"]).0, 0);
    let (code, _, stderr) = run(&root, &["state", "set", "feature.plan"]);
    assert_eq!(code, 0);
    assert_eq!(
        stderr,
        "vibe state: WARN: entering 'feature.plan' with no feature set. Pass one: vibe state set feature.plan <feature>\n"
    );
}

// Rewritten for F7: `idle -> quick.fix` is not a legal next; the flow enters at
// quick.triage. `idle` stays legal from every state, which is what this pins.
#[test]
fn state_set_moving_to_idle_clears_the_feature() {
    let root = support::root("set-idle");
    assert_eq!(run(&root, &["state", "set", "quick.triage", "bug"]).0, 0);
    assert_eq!(run(&root, &["state", "set", "quick.fix"]).0, 0);
    assert_eq!(run(&root, &["state", "set", "idle"]).0, 0);
    let (_, stdout, _) = run(&root, &["state", "get"]);
    assert!(stdout.contains("\"feature\": null"), "{stdout}");
}

#[test]
fn state_set_refuses_an_illegal_edge_with_exit_one_and_the_legal_next_list() {
    let root = support::root("set-illegal");
    let (code, stdout, stderr) = run(&root, &["state", "set", "feature.impl", "auth"]);
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert_eq!(
        stderr,
        "vibe state: ERROR: 'feature.impl' is not in next of 'idle'.\n\
         vibe state: Legal next: setup.detect, strategy.brainstorm, feature.design, quick.triage\n"
    );
    assert!(!root.join(".vibe/run/flow/state.json").exists());
    assert!(!root.join(".vibe/run/flow/ledger.jsonl").exists());
}

#[test]
fn state_set_refuses_a_gated_edge_until_confirm_allows_it() {
    let root = support::root("set-gate");
    assert_eq!(run(&root, &["state", "set", "feature.design", "auth"]).0, 0);
    assert_eq!(run(&root, &["state", "set", "feature.plan"]).0, 0);

    let (code, stdout, stderr) = run(&root, &["state", "set", "feature.impl"]);
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert!(
        stderr.starts_with(
            "vibe state: ERROR: 'feature.plan' -> 'feature.impl' is a human gate: human approves plan units + picks impl mode.\n"
        ),
        "{stderr}"
    );
    assert!(stderr.contains("--confirm"), "{stderr}");

    let (code, stdout, stderr) = run(&root, &["state", "set", "feature.impl", "--confirm"]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(stdout, "-> feature.impl\n   next: feature.verify, idle\n");
    assert!(stderr.is_empty());

    // The flag parses as a flag, not a feature: before the target as well as
    // after it.
    assert_eq!(run(&root, &["state", "set", "feature.verify"]).0, 0);
    let (code, stdout, _) = run(&root, &["state", "set", "--confirm", "feature.compound"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, "-> feature.compound\n   next: idle\n");
}

#[test]
fn policy_decide_answers_a_verdict_with_exit_zero() {
    let root = support::root("decide");
    install_policy(&root, &shipped_policy());
    let (code, stdout, stderr) = run(&root, &["policy", "decide", "docs/spec/tech.md", "idle"]);
    assert_eq!(code, 0);
    assert!(
        stdout.starts_with("block:root docs/spec specs are writable only during"),
        "{stdout}"
    );
    assert!(stdout.ends_with("(current: idle)\n"), "{stdout}");
    assert!(stderr.is_empty());

    let (code, stdout, _) = run(&root, &["policy", "decide", ".planning/x", "idle"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, "allow\n");
}

#[test]
fn policy_decide_refuses_with_exit_two() {
    let root = support::root("decide-refused");
    let (code, stdout, stderr) = run(&root, &["policy", "decide", "x.txt"]);
    assert_eq!(code, 2);
    assert!(stdout.is_empty());
    assert_eq!(
        stderr,
        "vibe policy decide: refusing to answer — no usable rules loaded (the policy loaded to an empty rule set)\n"
    );
}

#[test]
fn policy_check_refuses_with_exit_one() {
    let root = support::root("check-refused");
    let (code, stdout, stderr) = run(&root, &["policy", "check", "x.txt"]);
    assert_eq!(code, 1);
    assert!(stdout.is_empty());
    assert!(
        stderr.ends_with(
            "refusing to answer — no usable rules loaded (the policy loaded to an empty rule set)\n"
        ),
        "{stderr}"
    );
}

#[test]
fn policy_check_answers_when_the_policy_loads() {
    let root = support::root("check-ok");
    install_policy(&root, &shipped_policy());
    let (code, stdout, _) = run(&root, &["policy", "check", "src/x.rs", "feature.verify"]);
    assert_eq!(code, 0);
    assert!(stdout.starts_with("warn:verify writes no src"), "{stdout}");
}

#[test]
fn policy_decide_requires_a_path() {
    let root = support::root("decide-usage");
    for sub in ["decide", "check"] {
        let (code, stdout, stderr) = run(&root, &["policy", sub]);
        assert_eq!(code, 1);
        assert!(stdout.is_empty());
        assert_eq!(
            stderr,
            "vibe policy decide: usage: vibe policy decide <path> [state]\n"
        );
    }
}

#[test]
fn policy_list_prints_one_line_per_rule() {
    let root = support::root("list");
    install_policy(&root, &shipped_policy());
    let (code, stdout, stderr) = run(&root, &["policy", "list"]);
    assert_eq!(code, 0);
    assert!(stderr.is_empty());
    assert_eq!(stdout.lines().count(), 12);
    assert_eq!(stdout.lines().next(), Some("policy: 11 rule(s)"));
    assert!(
        stdout.contains("cursor  match=.vibe/run/flow/state.json, .agents/skills/vibe/state.json, .agents/flow/state.json  arms=[*->block]"),
        "{stdout}"
    );
    assert!(
        stdout.contains("gsd-planning  match=.planning/*  arms=[idle->allow, *->block]"),
        "{stdout}"
    );
    assert!(stdout.contains("arms=[feature.impl->warn, feature.verify->warn, quick.verify->warn, feature.impl|quick.fix|setup.apply->allow, *->warn]"), "{stdout}");
}

#[test]
fn policy_render_prints_the_invariants() {
    let root = support::root("render");
    install_policy(&root, &shipped_policy());
    let (code, stdout, stderr) = run(&root, &["policy", "render"]);
    assert_eq!(code, 0);
    assert!(stderr.is_empty());
    assert_eq!(stdout.lines().count(), 11);
    assert!(stdout.ends_with('\n'));
}

#[test]
fn policy_render_prints_nothing_for_an_empty_policy() {
    let root = support::root("render-empty");
    let (code, stdout, _) = run(&root, &["policy", "render"]);
    assert_eq!(code, 0);
    assert!(stdout.is_empty());
}

#[test]
fn a_leading_vibe_dir_pins_the_policy_data() {
    let root = support::root("pinned");
    let pinned = scratch("pinned-data");
    fs::create_dir_all(pinned.join("content")).expect("content dir");
    fs::write(
        pinned.join("content/policy.json"),
        r#"{"rules":[{"id":"pin","match":"x.txt","arms":[{"states":"*","verdict":"warn","reason":"pinned"}]}]}"#,
    )
    .expect("write pinned policy");
    let pinned = pinned.display().to_string();
    let (code, stdout, stderr) = run(
        &root,
        &["policy", "--vibe-dir", &pinned, "decide", "x.txt", "idle"],
    );
    assert_eq!(code, 0);
    assert_eq!(stdout, "warn:pinned\n");
    assert!(stderr.is_empty());

    // The same flag in its `=` form, and a missing value dropped rather than
    // treated as an error.
    let (code, stdout, _) = run(
        &root,
        &[
            "policy",
            &format!("--vibe-dir={pinned}"),
            "decide",
            "x.txt",
            "idle",
        ],
    );
    assert_eq!(code, 0);
    assert_eq!(stdout, "warn:pinned\n");
    let (code, _, _) = run(&root, &["policy", "--vibe-dir"]);
    assert_ne!(code, 0);
}

#[test]
fn the_root_flag_beats_the_environment() {
    let root = support::root("root-flag");
    let other = support::root("root-other");
    let other_root = other.display().to_string();
    let env = MapEnv::new(&[("CLAUDE_PROJECT_DIR", other_root.as_str())]);
    let (code, stdout, _) = run_with(&root, &["state", "get"], &env);
    assert_eq!(code, 0);
    assert_eq!(stdout, IDLE_CURSOR);
}

#[test]
fn claude_project_dir_and_vibe_root_resolve_the_root() {
    let root = support::root("env-root");
    let value = root.display().to_string();
    let argv: Vec<OsString> = ["vibe-flow", "state", "get"]
        .iter()
        .map(OsString::from)
        .collect();
    for key in ["CLAUDE_PROJECT_DIR", "VIBE_ROOT"] {
        let env = MapEnv::new(&[(key, value.as_str())]);
        let (code, stdout, stderr) = run_argv(Path::new("/"), &argv, &env);
        assert_eq!(code, 0, "{key}: {stderr}");
        assert_eq!(stdout, IDLE_CURSOR, "{key}");
    }
}

#[test]
fn json_is_accepted_and_ignored() {
    let root = support::root("json");
    let (code, stdout, _) = run(&root, &["--json", "state", "get"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, IDLE_CURSOR);
    let (code, stdout, _) = run(&root, &["state", "get", "--json"]);
    assert_eq!(code, 0);
    assert_eq!(stdout, IDLE_CURSOR);
}

// clap's own default for a usage error is 2, and the platform reads 2 as BLOCK
// — so every one of these would deny a tool call the hook was asked to check.
// clap writes its own message straight to the process streams (`err.print()`),
// so only the exit code is observable here; that code is the whole defect.
#[test]
fn a_usage_error_exits_one_never_the_platforms_block_code() {
    let root = support::root("usage-exit");
    for argv in [
        vec!["bogus-subcommand"],
        vec!["hook", "--nope"],
        vec!["state", "set", "a", "b", "c"],
    ] {
        let (code, stdout, stderr) = run(&root, &argv);
        assert_eq!(code, 1, "{argv:?} must not read as a BLOCK: {stderr}");
        assert!(stdout.is_empty(), "{argv:?}: {stdout}");
    }
}

#[test]
fn a_bare_invocation_is_an_error_not_a_block() {
    let root = support::root("usage-bare");
    let argv: Vec<OsString> = ["vibe-flow"].iter().map(OsString::from).collect();
    let (code, _stdout, stderr) = run_argv(&root, &argv, &MapEnv::new(&[]));
    assert_eq!(code, 1, "{stderr}");
}

#[test]
fn help_and_version_keep_exit_zero() {
    let root = support::root("usage-help");
    let (code, _stdout, _stderr) = run(&root, &["--help"]);
    assert_eq!(code, 0);
    let argv: Vec<OsString> = ["vibe-flow", "--version"]
        .iter()
        .map(OsString::from)
        .collect();
    let (code, _stdout, stderr) = run_argv(&root, &argv, &MapEnv::new(&[]));
    assert_eq!(code, 0, "{stderr}");
}

// conductor-role Task 2.5: `status` and `dispatch` read the same golden files
// as the JS suites (`flow/engine/tests/{status,dispatch}.test.mjs`).
mod conductor {
    use super::*;

    const STATES: [&str; 13] = [
        "idle",
        "setup.detect",
        "setup.apply",
        "strategy.brainstorm",
        "strategy.spec",
        "feature.design",
        "feature.plan",
        "feature.impl",
        "feature.verify",
        "feature.compound",
        "quick.triage",
        "quick.fix",
        "quick.verify",
    ];

    fn fixture(name: &str) -> String {
        let path = support::manifest()
            .join("tests/fixtures/conductor")
            .join(name);
        fs::read_to_string(&path).unwrap_or_else(|err| panic!("{}: {err}", path.display()))
    }

    fn sandbox(name: &str) -> vibe_core::testscratch::Scratch {
        let root = support::root(name);
        let skill = root.join(".agents").join("skills").join("vibe");
        fs::create_dir_all(&skill).expect("skill dir");
        fs::copy(
            support::manifest().join("../../flow/SKILL.md"),
            skill.join("SKILL.md"),
        )
        .expect("copy SKILL.md");
        root
    }

    fn at(root: &Path, state: &str) {
        let (flow, phase) = state.split_once('.').unwrap_or(("idle", "idle"));
        let feature = if flow == "feature" {
            "\"widget\""
        } else {
            "null"
        };
        write_cursor(
            root,
            &format!(
                "{{\"flow\":\"{flow}\",\"phase\":\"{phase}\",\"feature\":{feature},\"updated\":\"2026-01-01T00:00:00Z\"}}\n"
            ),
        );
    }

    #[test]
    fn status_matches_the_golden_for_every_state() {
        for state in STATES {
            let root = sandbox("status-golden");
            at(&root, state);
            let (code, stdout, stderr) = run(&root, &["status"]);
            assert_eq!(code, 0, "{state}");
            assert!(stderr.is_empty(), "{state}: {stderr}");
            assert_eq!(stdout, fixture(&format!("status-{state}.txt")), "{state}");
        }
    }

    #[test]
    fn dispatch_matches_the_golden_for_every_state() {
        for state in STATES {
            let root = sandbox("dispatch-golden");
            at(&root, state);
            let (code, stdout, stderr) = run(&root, &["dispatch"]);
            assert_eq!(code, 0, "{state}");
            assert!(stderr.is_empty(), "{state}: {stderr}");
            assert_eq!(stdout, fixture(&format!("dispatch-{state}.txt")), "{state}");
        }
    }

    #[test]
    fn an_absent_cursor_reads_as_idle() {
        let root = sandbox("status-absent");
        let (code, stdout, _) = run(&root, &["status"]);
        assert_eq!(code, 0);
        assert_eq!(stdout, fixture("status-idle.txt"));
        let (code, stdout, _) = run(&root, &["dispatch"]);
        assert_eq!(code, 0);
        assert_eq!(stdout, fixture("dispatch-idle.txt"));
    }

    #[test]
    fn a_present_invalid_cursor_is_reported_not_read_as_idle() {
        let root = sandbox("status-invalid");
        write_cursor(&root, "{not json");
        let (code, stdout, stderr) = run(&root, &["status"]);
        assert_eq!(code, 0);
        assert!(stderr.is_empty());
        assert!(stdout.starts_with("state: invalid\nreason: "), "{stdout}");
        assert!(stdout.contains("is malformed: "), "{stdout}");
        assert!(!stdout.contains("state: idle"), "{stdout}");
        let (code, stdout, _) = run(&root, &["dispatch"]);
        assert_eq!(code, 0);
        assert!(
            stdout.starts_with("cannot dispatch: invalid cursor: "),
            "{stdout}"
        );
    }

    #[test]
    fn artifact_flips_to_present_once_the_design_doc_exists() {
        let root = sandbox("status-artifact");
        at(&root, "feature.design");
        assert!(run(&root, &["status"]).1.contains("artifact: absent\n"));
        let dir = root.join("docs/superpowers/specs");
        fs::create_dir_all(&dir).expect("specs dir");
        fs::write(dir.join("2026-01-01-widget-design.md"), "# d\n").expect("write design");
        assert!(run(&root, &["status"]).1.contains("artifact: present\n"));
    }

    #[test]
    fn evidence_reports_the_receipt_verdict_in_feature_verify() {
        let root = sandbox("status-evidence");
        at(&root, "feature.verify");
        let dir = root.join(".vibe/run/flow/evidence");
        fs::create_dir_all(&dir).expect("evidence dir");
        fs::write(
            dir.join("feature-widget.md"),
            "---\nverdict: gaps_found\n---\nbody\n",
        )
        .expect("write receipt");
        let (_, stdout, _) = run(&root, &["status"]);
        assert!(stdout.contains("artifact: present\n"), "{stdout}");
        assert!(stdout.contains("evidence: gaps_found\n"), "{stdout}");
    }
}
