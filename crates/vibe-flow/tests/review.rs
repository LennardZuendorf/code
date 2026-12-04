#![allow(clippy::unwrap_used, clippy::expect_used)]
//! vibe-review tests, one section per plan unit. Each guard is proven by a test
//! that plants the defect it exists to catch.
use serde_json::{Value, json};
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant, SystemTime},
};
use vibe_flow::paths::{Env as FlowEnv, FlowPaths};
use vibe_flow::review::finding::{
    Category, Finding, FindingVerdict, Rejection, Severity, StageId, assign_id, parse_finding,
};
use vibe_flow::review::gate::{
    Derived, Facts, Outcome, REASON_NO_FEATURE, REASON_NO_REQUIREMENTS, REASON_ONE_WORKTREE, Stage,
    Verdict, derive, exit_status,
};
use vibe_flow::review::settings::{Settings, branch_point, load, read_repo_review};
use vibe_flow::review::store::{MAX_WAIT, NewRun, PriorState, RunState, Store, clamp_wait};
use vibe_flow::review::{EXIT_BLOCKING, EXIT_CLEAN, EXIT_INCOMPLETE, EXIT_USAGE};

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn answer(extra: Value) -> Value {
    let mut base = json!({
        "severity": "must_fix",
        "category": "correctness",
        "summary": "The retry loop never exits on a permanent error.",
        "evidence": [{ "file": "src/retry.rs", "line": 42 }]
    });
    if let (Some(b), Some(e)) = (base.as_object_mut(), extra.as_object()) {
        for (k, v) in e {
            b.insert(k.clone(), v.clone());
        }
    }
    base
}

// ---- vibe-review/2: findings ------------------------------------------------

#[test]
fn finding_without_file_and_line_is_not_a_finding() {
    let planted = [
        json!({ "evidence": [] }),
        json!({ "evidence": [{ "file": "", "line": 3 }] }),
        json!({ "evidence": [{ "file": "src/a.rs", "line": 0 }] }),
        json!({ "evidence": [{ "file": "src/a.rs" }] }),
        json!({ "evidence": "src/a.rs:3" }),
    ];
    assert!(planted.len() >= 5, "the guard must examine its population");
    for extra in planted {
        let got = parse_finding(&answer(extra.clone()), StageId::S2);
        assert!(
            matches!(got, Err(Rejection::NoEvidence { .. })),
            "{extra} must be dropped as evidence-free, got {got:?}"
        );
    }
    let mut no_key = answer(json!({}));
    no_key.as_object_mut().unwrap().remove("evidence");
    assert!(matches!(
        parse_finding(&no_key, StageId::S2),
        Err(Rejection::NoEvidence { .. })
    ));
}

#[test]
fn finding_with_evidence_parses_and_starts_pending() {
    let f = parse_finding(&answer(json!({})), StageId::S2).unwrap();
    assert_eq!(f.severity, Severity::MustFix);
    assert_eq!(f.category, Category::Correctness);
    assert_eq!(f.stage, StageId::S2);
    assert_eq!(f.verdict, FindingVerdict::Pending);
    assert!(!f.pre_existing && !f.acknowledged);
    assert_eq!(f.evidence[0].file, "src/retry.rs");
    assert_eq!(f.evidence[0].line, 42);
}

#[test]
fn finding_a_reviewer_cannot_set_its_own_verdict_or_acknowledgement() {
    let f = parse_finding(
        &answer(json!({ "verdict": "confirmed", "acknowledged": true })),
        StageId::S2,
    )
    .unwrap();
    assert_eq!(f.verdict, FindingVerdict::Pending, "the verifier decides");
    assert!(
        !f.acknowledged,
        "acknowledgement is decided by the verifier"
    );
}

#[test]
fn finding_malformed_fields_are_invalid_not_dropped() {
    for extra in [
        json!({ "severity": "blocker" }),
        json!({ "category": "vibes" }),
        json!({ "summary": "" }),
        json!({ "id": "has spaces" }),
        json!({ "pre_existing": "yes" }),
    ] {
        let got = parse_finding(&answer(extra.clone()), StageId::S2);
        assert!(
            matches!(got, Err(Rejection::Invalid(_))),
            "{extra} must be a shape error (repair retry), got {got:?}"
        );
    }
}

#[test]
fn finding_id_is_stable_across_line_moves_and_spelling() {
    let a = assign_id(
        StageId::S2,
        Category::Correctness,
        "src/retry.rs",
        "The retry loop never exits.",
    );
    let moved = assign_id(
        StageId::S2,
        Category::Correctness,
        "src/retry.rs",
        "  the RETRY loop   never exits. ",
    );
    assert_eq!(a, moved);
    assert_ne!(
        a,
        assign_id(
            StageId::S2,
            Category::Correctness,
            "src/other.rs",
            "The retry loop never exits."
        )
    );
    assert_ne!(
        a,
        assign_id(
            StageId::S1,
            Category::Correctness,
            "src/retry.rs",
            "The retry loop never exits."
        )
    );
    assert_ne!(
        a,
        assign_id(
            StageId::S2,
            Category::Security,
            "src/retry.rs",
            "The retry loop never exits."
        )
    );
    assert!(a.starts_with("f-") && a.len() == 14, "got {a}");
    let kept = parse_finding(&answer(json!({ "id": "f-keepme000001" })), StageId::S2).unwrap();
    assert_eq!(
        kept.id, "f-keepme000001",
        "an id the reviewer repeats is kept"
    );
    let assigned = parse_finding(&answer(json!({})), StageId::S2).unwrap();
    assert_eq!(assigned.id, a_for(&assigned));
}

fn a_for(f: &Finding) -> String {
    assign_id(f.stage, f.category, &f.evidence[0].file, &f.summary)
}

#[test]
fn finding_result_goldens_round_trip() {
    let dir = repo().join("contracts/fixtures/review/review/valid");
    let mut parsed = 0;
    for name in ["blocking.json", "minimal.json", "incomplete.json"] {
        let doc: Value =
            serde_json::from_str(&fs::read_to_string(dir.join(name)).unwrap()).unwrap();
        for f in doc["findings"].as_array().unwrap() {
            let finding = Finding::from_result(f).unwrap();
            assert_eq!(&finding.to_value(), f, "{name}: {f}");
            parsed += 1;
        }
    }
    assert!(
        parsed >= 2,
        "the round trip must examine the blocking golden's findings, saw {parsed}"
    );
}

#[test]
fn finding_from_result_refuses_a_finding_without_evidence() {
    let doc: Value = serde_json::from_str(
        &fs::read_to_string(
            repo().join("contracts/fixtures/review/review/invalid/finding-without-evidence.json"),
        )
        .unwrap(),
    )
    .unwrap();
    assert!(Finding::from_result(&doc["findings"][0]).is_err());
}

// ---- vibe-review/2: gate ----------------------------------------------------

fn finding(severity: Severity, verdict: FindingVerdict) -> Finding {
    let mut f = parse_finding(&answer(json!({})), StageId::S2).unwrap();
    f.severity = severity;
    f.verdict = verdict;
    f
}

fn ran() -> Vec<Stage> {
    vec![
        Stage {
            id: StageId::S1,
            outcome: Outcome::Ran,
        },
        Stage {
            id: StageId::S2,
            outcome: Outcome::Ran,
        },
        Stage {
            id: StageId::S3,
            outcome: Outcome::Skipped(REASON_ONE_WORKTREE.into()),
        },
    ]
}

const DIGEST: &str = "git-object:0123456789abcdef0123456789abcdef01234567";
const OTHER: &str = "git-object:fedcba9876543210fedcba9876543210fedcba98";
const DEFAULT_BLOCKING: &[Severity] = &[Severity::MustFix];

fn facts<'a>(stages: &'a [Stage], findings: &'a [Finding]) -> Facts<'a> {
    Facts {
        reviewed: DIGEST,
        live: DIGEST,
        stages,
        findings,
        blocking: DEFAULT_BLOCKING,
        allow_skip_without_requirements: false,
        human_checks: false,
    }
}

fn reason(d: &Derived) -> String {
    d.reason.clone().unwrap_or_default()
}

#[test]
fn gate_passes_only_when_current_complete_and_clean() {
    let stages = ran();
    let d = derive(&facts(&stages, &[]));
    assert_eq!(d.verdict, Verdict::Passed);
    assert_eq!(d.reason, None);
}

#[test]
fn gate_a_changed_candidate_is_human_needed_stale() {
    let stages = ran();
    let mut f = facts(&stages, &[]);
    f.live = OTHER;
    let d = derive(&f);
    assert_eq!(d.verdict, Verdict::HumanNeeded);
    assert!(reason(&d).contains("stale"), "got {:?}", d.reason);
}

#[test]
fn gate_a_stage_that_could_not_run_is_never_passed() {
    let mut stages = ran();
    stages[1].outcome = Outcome::CouldNotRun("host cannot restrict tools".into());
    let d = derive(&facts(&stages, &[]));
    assert_eq!(d.verdict, Verdict::HumanNeeded);
    assert!(reason(&d).contains("S-2"), "got {:?}", d.reason);
}

#[test]
fn gate_a_skip_passes_only_for_an_allowed_reason() {
    let mut stages = ran();
    stages[2].outcome = Outcome::Skipped("not worth it".into());
    assert_eq!(derive(&facts(&stages, &[])).verdict, Verdict::HumanNeeded);

    let mut s2 = ran();
    s2[1].outcome = Outcome::Skipped(REASON_ONE_WORKTREE.into());
    assert_eq!(
        derive(&facts(&s2, &[])).verdict,
        Verdict::HumanNeeded,
        "S-2 is never skippable"
    );

    let mut s1 = ran();
    s1[0].outcome = Outcome::Skipped(REASON_NO_REQUIREMENTS.into());
    assert_eq!(
        derive(&facts(&s1, &[])).verdict,
        Verdict::HumanNeeded,
        "not allowed by settings"
    );
    let mut allowed = facts(&s1, &[]);
    allowed.allow_skip_without_requirements = true;
    assert_eq!(derive(&allowed).verdict, Verdict::Passed);
}

#[test]
fn gate_a_skip_for_no_feature_is_allowed_for_s1_only() {
    let mut s1 = ran();
    s1[0].outcome = Outcome::Skipped(REASON_NO_FEATURE.into());
    assert_eq!(
        derive(&facts(&s1, &[])).verdict,
        Verdict::Passed,
        "S-1 may skip without a feature, whatever the settings say"
    );
    for (i, name) in [(1, "S-2"), (2, "S-3")] {
        let mut s = ran();
        s[i].outcome = Outcome::Skipped(REASON_NO_FEATURE.into());
        let mut f = facts(&s, &[]);
        f.allow_skip_without_requirements = true;
        assert_eq!(
            derive(&f).verdict,
            Verdict::HumanNeeded,
            "{name} may not skip for no feature"
        );
    }
}

#[test]
fn gate_a_run_that_examined_nothing_is_incomplete() {
    assert_eq!(derive(&facts(&[], &[])).verdict, Verdict::HumanNeeded);
    let partial = vec![
        Stage {
            id: StageId::S1,
            outcome: Outcome::Ran,
        },
        Stage {
            id: StageId::S2,
            outcome: Outcome::Ran,
        },
    ];
    let d = derive(&facts(&partial, &[]));
    assert_eq!(
        d.verdict,
        Verdict::HumanNeeded,
        "S-3 absent from the report"
    );
    assert!(reason(&d).contains("S-3"), "got {:?}", d.reason);
}

#[test]
fn gate_confirmed_must_fix_gives_gaps_found() {
    let stages = ran();
    let findings = [finding(Severity::MustFix, FindingVerdict::Confirmed)];
    assert_eq!(
        derive(&facts(&stages, &findings)).verdict,
        Verdict::GapsFound
    );
}

#[test]
fn gate_disputed_pre_existing_and_acknowledged_findings_never_block() {
    let stages = ran();
    let disputed = finding(Severity::MustFix, FindingVerdict::Disputed);
    let mut pre = finding(Severity::MustFix, FindingVerdict::Confirmed);
    pre.pre_existing = true;
    let mut ack = finding(Severity::MustFix, FindingVerdict::Confirmed);
    ack.acknowledged = true;
    for f in [disputed, pre, ack] {
        let d = derive(&facts(&stages, std::slice::from_ref(&f)));
        assert_eq!(d.verdict, Verdict::Passed, "{f:?}");
    }
    let rejected = finding(Severity::MustFix, FindingVerdict::Rejected);
    assert_eq!(
        derive(&facts(&stages, &[rejected])).verdict,
        Verdict::Passed
    );
}

#[test]
fn gate_a_tier_blocks_only_when_the_settings_say_so() {
    let stages = ran();
    let findings = [finding(Severity::ShouldFix, FindingVerdict::Confirmed)];
    assert_eq!(derive(&facts(&stages, &findings)).verdict, Verdict::Passed);
    let mut tightened = facts(&stages, &findings);
    tightened.blocking = &[Severity::MustFix, Severity::ShouldFix];
    assert_eq!(derive(&tightened).verdict, Verdict::GapsFound);
}

#[test]
fn gate_a_finding_still_pending_is_not_final() {
    let stages = ran();
    let findings = [finding(Severity::MustFix, FindingVerdict::Pending)];
    let d = derive(&facts(&stages, &findings));
    assert_eq!(d.verdict, Verdict::HumanNeeded);
    assert!(reason(&d).contains("unverified"), "got {:?}", d.reason);
}

#[test]
fn gate_precedence_stale_beats_blocking_and_blocking_beats_incomplete() {
    let mut stages = ran();
    stages[1].outcome = Outcome::CouldNotRun("exited early".into());
    let findings = [finding(Severity::MustFix, FindingVerdict::Confirmed)];
    assert_eq!(
        derive(&facts(&stages, &findings)).verdict,
        Verdict::GapsFound,
        "real findings stay actionable when a later stage could not run"
    );
    let mut stale = facts(&stages, &findings);
    stale.live = OTHER;
    assert_eq!(
        derive(&stale).verdict,
        Verdict::HumanNeeded,
        "findings on old code are not actionable"
    );
}

#[test]
fn gate_a_requirement_only_a_human_can_settle_is_human_needed() {
    let stages = ran();
    let mut f = facts(&stages, &[]);
    f.human_checks = true;
    let d = derive(&f);
    assert_eq!(d.verdict, Verdict::HumanNeeded);
    assert!(reason(&d).contains("human"), "got {:?}", d.reason);
}

#[test]
fn gate_exit_status_distinguishes_clean_blocking_and_incomplete() {
    assert_eq!(
        [EXIT_CLEAN, EXIT_BLOCKING, EXIT_USAGE, EXIT_INCOMPLETE],
        [0, 1, 2, 3]
    );
    assert_eq!(exit_status(Verdict::Passed), EXIT_CLEAN);
    assert_eq!(exit_status(Verdict::GapsFound), EXIT_BLOCKING);
    assert_eq!(exit_status(Verdict::HumanNeeded), EXIT_INCOMPLETE);
}

#[test]
fn gate_exit_codes_match_the_contract() {
    let text = fs::read_to_string(repo().join("contracts/exit-codes.json")).unwrap();
    let contract: Value = serde_json::from_str(&text).unwrap();
    let review = contract["contexts"]["review"].as_object().unwrap();
    let mut codes: Vec<u8> = review.keys().map(|k| k.parse().unwrap()).collect();
    codes.sort_unstable();
    assert_eq!(
        codes,
        [EXIT_CLEAN, EXIT_BLOCKING, EXIT_USAGE, EXIT_INCOMPLETE]
    );
}

#[test]
fn gate_is_a_pure_function_of_its_facts() {
    let stages = ran();
    let findings = [finding(Severity::MustFix, FindingVerdict::Confirmed)];
    let f = facts(&stages, &findings);
    assert_eq!(derive(&f), derive(&f));
}

// ---- vibe-review/3: settings ------------------------------------------------

mod sandbox {
    use std::{
        fs,
        path::{Path, PathBuf},
        process::Command,
        sync::atomic::{AtomicU64, Ordering},
    };

    static NEXT: AtomicU64 = AtomicU64::new(0);

    pub fn dir(label: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!(
            "review-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&p).unwrap();
        p
    }

    pub fn git(root: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .current_dir(root)
            .args(args)
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    /// A repository with signing off and `main` as its first branch.
    pub fn repo(label: &str) -> PathBuf {
        let root = dir(label);
        git(&root, &["init", "-q", "-b", "main"]);
        for (k, v) in [
            ("user.name", "t"),
            ("user.email", "t@example.com"),
            ("commit.gpgsign", "false"),
            ("tag.gpgsign", "false"),
        ] {
            git(&root, &["config", k, v]);
        }
        root
    }

    pub fn commit(root: &Path, file: &str, text: &str) {
        fs::write(root.join(file), text).unwrap();
        git(root, &["add", file]);
        git(root, &["commit", "-q", "-m", "c"]);
    }
}

fn store_env(dir: &std::path::Path) -> vibe_core::dirs::Env {
    vibe_core::dirs::Env::new(
        [("VIBE_STORE".to_string(), dir.display().to_string())],
        false,
    )
}

fn settings_with(global: Value) -> Settings {
    Settings::from_store_value(&json!({ "v": 1, "review": global })).unwrap()
}

fn tiers(s: &Settings) -> Vec<&'static str> {
    s.blocking_tiers.iter().map(|t| t.as_str()).collect()
}

#[test]
fn settings_defaults_block_only_must_fix() {
    let s = Settings::defaults();
    assert_eq!(tiers(&s), ["must_fix"]);
    assert_eq!(s.limits.verifiers_parallel, 4);
    assert_eq!(s.limits.runs_per_feature, 5);
    assert_eq!(s.findings_cap, None);
    assert!(!s.skip_without_requirements);
}

#[test]
fn settings_a_missing_store_is_the_defaults_and_a_present_one_applies() {
    let empty = sandbox::dir("store-missing");
    assert_eq!(
        Settings::from_store(&store_env(&empty)).unwrap(),
        Settings::defaults()
    );

    let dir = sandbox::dir("store-set");
    fs::write(
        dir.join("store.json"),
        r#"{ "v": 1, "unknown": 1, "review": { "blocking_tiers": ["must_fix", "should_fix"],
             "limits": { "turns": 12 }, "findings_cap": 30, "skip_without_requirements": true,
             "future_key": true } }"#,
    )
    .unwrap();
    let s = Settings::from_store(&store_env(&dir)).unwrap();
    assert_eq!(tiers(&s), ["must_fix", "should_fix"]);
    assert_eq!(s.limits.turns, 12);
    assert_eq!(
        s.limits.wall_seconds,
        Settings::defaults().limits.wall_seconds
    );
    assert_eq!(s.findings_cap, Some(30));
    assert!(s.skip_without_requirements);
}

#[test]
fn settings_an_unreadable_store_fails_closed_never_to_looser_values() {
    let planted = [
        "{ nope",
        r#"{ "v": 1, "review": { "blocking_tiers": ["blocker"] } }"#,
        r#"{ "v": 1, "review": { "blocking_tiers": [] } }"#,
        r#"{ "v": 1, "review": { "limits": { "turns": 0 } } }"#,
        r#"{ "v": 1, "review": { "findings_cap": "ten" } }"#,
        r#"{ "v": 1, "review": [] }"#,
    ];
    assert!(planted.len() >= 6, "the guard must examine its population");
    for text in planted {
        let dir = sandbox::dir("store-bad");
        fs::write(dir.join("store.json"), text).unwrap();
        assert!(
            Settings::from_store(&store_env(&dir)).is_err(),
            "{text} must be refused"
        );
    }
}

fn tightened(global: &Settings, repo_review: Value) -> (Settings, Vec<String>) {
    global.tightened(&repo_review)
}

#[test]
fn settings_repo_blocking_tiers_may_add_but_never_remove() {
    let global = settings_with(json!({ "blocking_tiers": ["must_fix"] }));
    let (s, ignored) = tightened(
        &global,
        json!({ "blocking_tiers": ["must_fix", "should_fix"] }),
    );
    assert_eq!(tiers(&s), ["must_fix", "should_fix"]);
    assert!(ignored.is_empty(), "{ignored:?}");

    let (s, ignored) = tightened(&global, json!({ "blocking_tiers": ["should_fix"] }));
    assert_eq!(tiers(&s), ["must_fix", "should_fix"], "must_fix survives");
    assert!(
        ignored
            .iter()
            .any(|m| m.contains("blocking_tiers") && m.contains("must_fix")),
        "{ignored:?}"
    );
}

#[test]
fn settings_repo_lists_only_add() {
    let global = settings_with(json!({
        "sensitive_paths": ["infra/**"], "instruction_files": ["REVIEW.md"], "rubric_checks": ["a"]
    }));
    let (s, ignored) = tightened(
        &global,
        json!({ "sensitive_paths": ["db/**", "infra/**"], "instruction_files": ["docs/REVIEW.md"],
                "rubric_checks": ["b"] }),
    );
    assert_eq!(s.sensitive_paths, ["infra/**", "db/**"]);
    assert_eq!(s.instruction_files, ["REVIEW.md", "docs/REVIEW.md"]);
    assert_eq!(s.rubric_checks, ["a", "b"]);
    assert!(ignored.is_empty(), "{ignored:?}");
    let (s, _) = tightened(&global, json!({ "sensitive_paths": [] }));
    assert_eq!(
        s.sensitive_paths,
        ["infra/**"],
        "an empty list removes nothing"
    );
}

#[test]
fn settings_repo_limits_only_lower() {
    let global = settings_with(json!({ "limits": { "turns": 40, "wall_seconds": 900,
        "verifiers_parallel": 4, "runs_per_feature": 5 } }));
    let (s, ignored) = tightened(
        &global,
        json!({ "limits": { "turns": 10, "wall_seconds": 5000, "verifiers_parallel": 2, "runs_per_feature": 9 } }),
    );
    assert_eq!(s.limits.turns, 10, "lowered");
    assert_eq!(s.limits.verifiers_parallel, 2, "lowered");
    assert_eq!(s.limits.wall_seconds, 900, "raising is ignored");
    assert_eq!(s.limits.runs_per_feature, 5, "raising is ignored");
    assert_eq!(ignored.len(), 2, "{ignored:?}");
    assert!(ignored.iter().any(|m| m.contains("limits.wall_seconds")));
    assert!(
        ignored
            .iter()
            .any(|m| m.contains("limits.runs_per_feature"))
    );
}

#[test]
fn settings_repo_findings_cap_cannot_introduce_or_lower_but_may_raise() {
    let no_cap = Settings::defaults();
    let (s, ignored) = tightened(&no_cap, json!({ "findings_cap": 5 }));
    assert_eq!(s.findings_cap, None, "a cap would verify less");
    assert_eq!(ignored.len(), 1, "{ignored:?}");

    let capped = settings_with(json!({ "findings_cap": 30 }));
    let (s, ignored) = tightened(&capped, json!({ "findings_cap": 10 }));
    assert_eq!(s.findings_cap, Some(30));
    assert_eq!(ignored.len(), 1, "{ignored:?}");
    let (s, ignored) = tightened(&capped, json!({ "findings_cap": 60 }));
    assert_eq!(s.findings_cap, Some(60), "raising verifies more");
    assert!(ignored.is_empty());
}

#[test]
fn settings_repo_skip_flag_only_tightens() {
    let off = Settings::defaults();
    let (s, ignored) = tightened(&off, json!({ "skip_without_requirements": true }));
    assert!(!s.skip_without_requirements);
    assert_eq!(ignored.len(), 1, "{ignored:?}");
    let on = settings_with(json!({ "skip_without_requirements": true }));
    let (s, ignored) = tightened(&on, json!({ "skip_without_requirements": false }));
    assert!(!s.skip_without_requirements);
    assert!(ignored.is_empty());
}

#[test]
fn settings_a_malformed_repo_review_object_is_ignored_and_reported() {
    let global = Settings::defaults();
    for bad in [
        json!({ "blocking_tiers": ["blocker"] }),
        json!({ "limits": { "turns": "many" } }),
        json!("review"),
    ] {
        let (s, ignored) = tightened(&global, bad.clone());
        assert_eq!(s, global, "{bad}");
        assert_eq!(ignored.len(), 1, "{bad}: {ignored:?}");
    }
    let (s, ignored) = tightened(&global, json!({ "future_key": 1 }));
    assert_eq!(s, global);
    assert!(ignored.is_empty(), "unknown keys are ignored silently");
}

/// main holds `vibe.json` v1; the feature branch commits v2 and the working
/// tree holds a v3. Only the merge-base content may reach the settings.
#[test]
fn settings_the_repo_file_is_read_at_the_branch_point_not_the_tree() {
    let root = sandbox::repo("branch-point");
    let at = |paths: &str| format!(r#"{{ "review": {{ "sensitive_paths": ["{paths}"] }} }}"#);
    sandbox::commit(&root, "vibe.json", &at("base/**"));
    sandbox::git(&root, &["checkout", "-q", "-b", "feature"]);
    sandbox::commit(&root, "vibe.json", &at("committed/**"));
    fs::write(root.join("vibe.json"), at("worktree/**")).unwrap();

    let base = branch_point(&root, "main").unwrap();
    assert_eq!(base, sandbox::git(&root, &["rev-parse", "main"]));
    let review = read_repo_review(&root, &base).unwrap().unwrap();
    assert_eq!(review["sensitive_paths"], json!(["base/**"]));

    let empty = sandbox::dir("store-for-branch-point");
    let loaded = load(&store_env(&empty), &root, "main").unwrap();
    assert_eq!(loaded.settings.sensitive_paths, ["base/**"]);
    assert_eq!(loaded.branch_point, base);
}

#[test]
fn settings_a_file_that_is_absent_at_the_branch_point_contributes_nothing() {
    let root = sandbox::repo("absent-at-base");
    sandbox::commit(&root, "other.txt", "x");
    sandbox::git(&root, &["checkout", "-q", "-b", "feature"]);
    sandbox::commit(
        &root,
        "vibe.json",
        r#"{ "review": { "sensitive_paths": ["new/**"] } }"#,
    );
    let base = branch_point(&root, "main").unwrap();
    assert_eq!(read_repo_review(&root, &base).unwrap(), None);
    let empty = sandbox::dir("store-for-absent");
    let loaded = load(&store_env(&empty), &root, "main").unwrap();
    assert!(loaded.settings.sensitive_paths.is_empty());
}

#[test]
fn settings_an_unknown_base_or_a_broken_repo_file_is_reported_not_trusted() {
    let root = sandbox::repo("broken");
    sandbox::commit(&root, "vibe.json", "{ nope");
    assert!(branch_point(&root, "no-such-ref").is_err());
    let base = branch_point(&root, "main").unwrap();
    assert!(
        read_repo_review(&root, &base).is_err(),
        "unparseable vibe.json"
    );
    let empty = sandbox::dir("store-for-broken");
    let loaded = load(&store_env(&empty), &root, "main").unwrap();
    assert_eq!(loaded.settings, Settings::defaults());
    assert_eq!(loaded.ignored.len(), 1, "{:?}", loaded.ignored);
}

// ---- vibe-review/4: run store ----------------------------------------------

struct NoEnv;

impl FlowEnv for NoEnv {
    fn get(&self, _key: &str) -> Option<String> {
        None
    }
}

fn flow_paths(label: &str) -> (PathBuf, FlowPaths) {
    let root = sandbox::dir(label);
    let paths = FlowPaths::resolve(Some(&root), None, &root, &NoEnv);
    (root, paths)
}

fn digest(n: u64) -> String {
    format!("git-object:{n:012x}{}", "0".repeat(28))
}

fn new_run<'a>(candidate: &'a str, feature: Option<&'a str>, explicit: bool) -> NewRun<'a> {
    NewRun {
        candidate,
        base: "a1b2c3d",
        host: "claude",
        feature,
        explicit,
    }
}

fn pending_finding() -> Finding {
    parse_finding(&answer(json!({})), StageId::S2).unwrap()
}

fn status_state(store: &Store, id: &str) -> String {
    store.status(id).unwrap()["state"]
        .as_str()
        .unwrap()
        .to_string()
}

#[test]
fn store_a_new_run_is_open_with_a_stable_id_and_a_lock() {
    let (root, paths) = flow_paths("store-new");
    let store = Store::new(&paths);
    let d1 = digest(1);
    let run = store.create_run(&new_run(&d1, Some("f"), false)).unwrap();
    assert_eq!(run.id(), "rev-000000000001-1");
    let dir = root.join(".vibe/run/flow/reviews").join(run.id());
    assert!(dir.join("run.lock").is_file(), "the run holds its own lock");
    assert_eq!(status_state(&store, run.id()), "running");
    let st = store.status(run.id()).unwrap();
    assert_eq!(st["candidate"]["digest"], json!(d1));
    assert_eq!(st["host"], json!("claude"));
    run.finish(RunState::Done, None, None, None).unwrap();

    let again = store.create_run(&new_run(&d1, Some("f"), false)).unwrap();
    assert_eq!(
        again.id(),
        "rev-000000000001-2",
        "the sequence number grows per candidate"
    );
    let other = store
        .create_run(&new_run(&digest(2), Some("f"), false))
        .unwrap();
    assert_eq!(other.id(), "rev-000000000002-1");
}

#[test]
fn store_fetch_on_an_open_run_shows_stages_so_far_and_pending_findings() {
    let (_root, paths) = flow_paths("store-fetch");
    let store = Store::new(&paths);
    let run = store
        .create_run(&new_run(&digest(3), Some("f"), false))
        .unwrap();
    let stages = [Stage {
        id: StageId::S1,
        outcome: Outcome::Ran,
    }];
    let findings = [pending_finding()];
    run.progress(&stages, &findings).unwrap();
    let got = store.fetch(run.id(), Duration::ZERO).unwrap();
    assert_eq!(got["state"], json!("running"));
    assert_eq!(got["stages"].as_array().unwrap().len(), 1);
    assert_eq!(got["counts"]["pending"], json!(1));
    assert_eq!(got["counts"]["confirmed"], json!(0));
    assert_eq!(got["findings"][0]["verdict"], json!("pending"));
    assert_eq!(
        got["verdict"],
        Value::Null,
        "no verdict before the run closes"
    );
}

#[test]
fn store_fetch_waits_a_bounded_time_and_returns_done_when_the_run_closes() {
    let (_root, paths) = flow_paths("store-wait");
    let store = Store::new(&paths);
    let run = store
        .create_run(&new_run(&digest(4), Some("f"), false))
        .unwrap();
    let id = run.id().to_string();

    let begun = Instant::now();
    let got = store
        .fetch_polling(&id, Duration::from_millis(200), Duration::from_millis(10))
        .unwrap();
    assert_eq!(got["state"], json!("running"));
    assert!(begun.elapsed() >= Duration::from_millis(200), "it waited");
    assert!(
        begun.elapsed() < Duration::from_secs(5),
        "and no longer than asked"
    );

    let closer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(150));
        run.finish(
            RunState::Done,
            Some(Verdict::Passed),
            None,
            Some("report.md"),
        )
        .unwrap();
    });
    let begun = Instant::now();
    let got = store
        .fetch_polling(&id, Duration::from_secs(20), Duration::from_millis(10))
        .unwrap();
    closer.join().unwrap();
    assert_eq!(got["state"], json!("done"));
    assert_eq!(got["verdict"], json!("passed"));
    assert_eq!(got["report"], json!("report.md"));
    assert!(
        begun.elapsed() < Duration::from_secs(10),
        "it returned on close, not at the deadline"
    );
}

#[test]
fn store_the_wait_is_capped() {
    assert_eq!(clamp_wait(Duration::from_secs(1)), Duration::from_secs(1));
    assert_eq!(clamp_wait(Duration::from_secs(100_000)), MAX_WAIT);
}

fn done_run(
    store: &Store,
    d: &str,
    feature: Option<&str>,
    host: &str,
    v: Option<Verdict>,
) -> String {
    let run = store
        .create_run(&NewRun {
            candidate: d,
            base: "a1b2c3d",
            host,
            feature,
            explicit: false,
        })
        .unwrap();
    let id = run.id().to_string();
    run.finish(RunState::Done, v, None, None).unwrap();
    id
}

#[test]
fn store_an_unchanged_candidate_returns_the_existing_run_and_a_failed_run_does_not_count() {
    let (_root, paths) = flow_paths("store-existing");
    let store = Store::new(&paths);
    let d = digest(5);
    let f = Some("f");
    assert_eq!(
        store.existing_run(&d, "a1b2c3d", "claude", f).unwrap(),
        None
    );
    let run = store.create_run(&new_run(&d, f, false)).unwrap();
    let id = run.id().to_string();
    assert_eq!(
        store.existing_run(&d, "a1b2c3d", "claude", f).unwrap(),
        Some(id.clone()),
        "an open run is reused"
    );
    run.finish(RunState::Done, Some(Verdict::Passed), None, None)
        .unwrap();
    assert_eq!(
        store.existing_run(&d, "a1b2c3d", "claude", f).unwrap(),
        Some(id)
    );
    assert_eq!(
        store
            .existing_run(&digest(6), "a1b2c3d", "claude", f)
            .unwrap(),
        None,
        "another candidate has none"
    );

    let broken = store.create_run(&new_run(&digest(7), f, false)).unwrap();
    broken
        .finish(RunState::Failed, None, Some("host exited early"), None)
        .unwrap();
    assert_eq!(
        store
            .existing_run(&digest(7), "a1b2c3d", "claude", f)
            .unwrap(),
        None,
        "a failed run is retried"
    );
}

#[test]
fn store_a_done_human_needed_run_is_not_reused() {
    let (_root, paths) = flow_paths("store-human-needed");
    let store = Store::new(&paths);
    let d = digest(8);
    done_run(&store, &d, Some("f"), "claude", Some(Verdict::HumanNeeded));
    assert_eq!(
        store
            .existing_run(&d, "a1b2c3d", "claude", Some("f"))
            .unwrap(),
        None
    );
}

#[test]
fn store_a_done_gaps_found_run_is_reused_and_the_newest_complete_run_wins() {
    let (_root, paths) = flow_paths("store-gaps");
    let store = Store::new(&paths);
    let d = digest(9);
    let gaps = done_run(&store, &d, Some("f"), "claude", Some(Verdict::GapsFound));
    assert_eq!(
        store
            .existing_run(&d, "a1b2c3d", "claude", Some("f"))
            .unwrap(),
        Some(gaps)
    );
    done_run(&store, &d, Some("f"), "claude", Some(Verdict::HumanNeeded));
    let passed = done_run(&store, &d, Some("f"), "claude", Some(Verdict::Passed));
    assert_eq!(
        store
            .existing_run(&d, "a1b2c3d", "claude", Some("f"))
            .unwrap(),
        Some(passed),
        "an incomplete newer run is skipped for the complete one"
    );
}

#[test]
fn store_a_run_for_another_host_or_feature_is_not_reused() {
    let (_root, paths) = flow_paths("store-match");
    let store = Store::new(&paths);
    let d = digest(10);
    let id = done_run(&store, &d, Some("f"), "claude", Some(Verdict::Passed));
    assert_eq!(
        store
            .existing_run(&d, "a1b2c3d", "opencode", Some("f"))
            .unwrap(),
        None,
        "another host"
    );
    assert_eq!(
        store
            .existing_run(&d, "a1b2c3d", "claude", Some("g"))
            .unwrap(),
        None,
        "another feature"
    );
    assert_eq!(
        store.existing_run(&d, "a1b2c3d", "claude", None).unwrap(),
        None,
        "no feature is not feature f"
    );
    let bare = done_run(&store, &digest(11), None, "claude", Some(Verdict::Passed));
    assert_eq!(
        store
            .existing_run(&digest(11), "a1b2c3d", "claude", None)
            .unwrap(),
        Some(bare),
        "both absent match"
    );
    assert_eq!(
        store
            .existing_run(&digest(11), "a1b2c3d", "claude", Some("f"))
            .unwrap(),
        None
    );
    assert_eq!(
        store
            .existing_run(&d, "a1b2c3d", "claude", Some("f"))
            .unwrap(),
        Some(id)
    );
}

#[test]
fn store_a_run_for_another_base_is_not_reused_and_the_same_base_is() {
    let (_root, paths) = flow_paths("store-base");
    let store = Store::new(&paths);
    let d = digest(12);
    let id = done_run(&store, &d, Some("f"), "claude", Some(Verdict::Passed));
    assert_eq!(
        store
            .existing_run(&d, "ffffffffffff", "claude", Some("f"))
            .unwrap(),
        None,
        "another base"
    );
    assert_eq!(
        store
            .existing_run(&d, "a1b2c3d", "claude", Some("f"))
            .unwrap(),
        Some(id),
        "the same base"
    );
}

fn blocking_golden() -> Value {
    let path = repo().join("contracts/fixtures/review/review/valid/blocking.json");
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn store_a_changed_candidate_carries_earlier_findings_and_marks_dismissed_ones() {
    let (_root, paths) = flow_paths("store-prior");
    let store = Store::new(&paths);
    let d1 = digest(8);
    let first = store.create_run(&new_run(&d1, Some("f"), false)).unwrap();
    first
        .write_immutable("latest.json", &blocking_golden())
        .unwrap();
    first
        .finish(RunState::Done, Some(Verdict::GapsFound), None, None)
        .unwrap();

    assert!(
        store.prior("f", &d1).unwrap().is_empty(),
        "the same candidate is the existing run, not a prior"
    );
    assert!(
        store.prior("other", &digest(9)).unwrap().is_empty(),
        "another feature has none"
    );

    let prior = store.prior("f", &digest(9)).unwrap();
    assert_eq!(prior.len(), 2, "the blocking golden holds two findings");
    assert!(prior.iter().all(|p| p.state == PriorState::Open));
    let ids: Vec<&str> = prior.iter().map(|p| p.finding.id.as_str()).collect();
    assert!(
        ids.contains(&"f-1a2b3c4d") && ids.contains(&"f-5e6f7a8b"),
        "{ids:?}"
    );

    store.dismiss("f", "f-5e6f7a8b").unwrap();
    store.dismiss("f", "f-5e6f7a8b").unwrap();
    let prior = store.prior("f", &digest(9)).unwrap();
    let state = |id: &str| prior.iter().find(|p| p.finding.id == id).unwrap().state;
    assert_eq!(state("f-5e6f7a8b"), PriorState::Dismissed);
    assert_eq!(state("f-1a2b3c4d"), PriorState::Open);
}

#[test]
fn store_the_run_cap_stops_the_sixth_automatic_run_and_an_explicit_continue_passes() {
    let (_root, paths) = flow_paths("store-cap");
    let store = Store::new(&paths);
    for n in 0..5 {
        store.check_cap("f", 5, false).unwrap();
        let run = store
            .create_run(&new_run(&digest(100 + n), Some("f"), false))
            .unwrap();
        run.finish(RunState::Done, Some(Verdict::GapsFound), None, None)
            .unwrap();
    }
    assert_eq!(store.automatic_runs("f").unwrap(), 5);
    let err = store.check_cap("f", 5, false).unwrap_err();
    assert!(err.contains("--continue") && err.contains('5'), "{err}");
    store.check_cap("f", 5, true).unwrap();
    store.check_cap("other", 5, false).unwrap();

    let explicit = store
        .create_run(&new_run(&digest(200), Some("f"), true))
        .unwrap();
    explicit.finish(RunState::Done, None, None, None).unwrap();
    assert_eq!(
        store.automatic_runs("f").unwrap(),
        5,
        "an explicit run is not automatic"
    );
    assert!(
        store.check_cap("f", 5, false).is_err(),
        "the next automatic run still needs the instruction"
    );
}

#[test]
fn store_a_running_review_does_not_take_the_runtime_lock() {
    use vibe_core::lock::{Acquired, Lock, STALE};
    let (root, paths) = flow_paths("store-lock");
    let store = Store::new(&paths);
    let run = store
        .create_run(&new_run(&digest(10), Some("f"), false))
        .unwrap();
    let runtime_lock = root.join(".vibe/run/flow/runtime.lock");
    assert!(!runtime_lock.exists(), "the review holds only its own lock");
    match Lock::acquire(&runtime_lock, STALE).unwrap() {
        Acquired::Got(_) => {}
        Acquired::Busy => panic!("a cursor write would be stalled by the review"),
    }
    drop(run);
}

#[test]
fn store_a_run_that_ended_without_finishing_reports_failed_and_a_silent_one_reports_stalled() {
    let (root, paths) = flow_paths("store-liveness");
    let store = Store::new(&paths);
    let gone = store
        .create_run(&new_run(&digest(11), Some("f"), false))
        .unwrap();
    let gone_id = gone.id().to_string();
    drop(gone);
    let got = store.status(&gone_id).unwrap();
    assert_eq!(got["state"], json!("failed"));
    assert!(got["reason"].as_str().unwrap().contains("without a result"));

    let quiet = store
        .create_run(&new_run(&digest(12), Some("f"), false))
        .unwrap();
    assert_eq!(status_state(&store, quiet.id()), "running");
    let lock = root
        .join(".vibe/run/flow/reviews")
        .join(quiet.id())
        .join("run.lock");
    let old = SystemTime::now() - Duration::from_secs(300);
    fs::OpenOptions::new()
        .write(true)
        .open(&lock)
        .unwrap()
        .set_modified(old)
        .unwrap();
    assert_eq!(status_state(&store, quiet.id()), "stalled");
}

#[test]
fn store_ids_and_paths_are_confined_to_the_run_directory() {
    let (root, paths) = flow_paths("store-confined");
    let store = Store::new(&paths);
    for bad in [
        "../x",
        "rev-12-1",
        "rev-000000000000-",
        "REV-000000000000-1",
        "rev-000000000000-1/../..",
        "",
    ] {
        assert!(store.status(bad).is_err(), "{bad:?} must be refused");
    }
    let run = store
        .create_run(&new_run(&digest(13), Some("f"), false))
        .unwrap();
    for rel in [
        "../escape.json",
        "/abs.json",
        "stages/../../escape.json",
        "",
    ] {
        assert!(
            run.write_immutable(rel, &json!({})).is_err(),
            "{rel:?} must be refused"
        );
    }
    assert!(!root.join(".vibe/run/flow/reviews/escape.json").exists());

    // A reviews directory that is a symlink out of the project is refused, and nothing lands outside.
    let (root2, paths2) = flow_paths("store-symlink");
    let outside = sandbox::dir("store-outside");
    fs::create_dir_all(root2.join(".vibe/run/flow")).unwrap();
    std::os::unix::fs::symlink(&outside, root2.join(".vibe/run/flow/reviews")).unwrap();
    assert!(
        Store::new(&paths2)
            .create_run(&new_run(&digest(14), Some("f"), false))
            .is_err()
    );
    assert_eq!(
        fs::read_dir(&outside).unwrap().count(),
        0,
        "nothing was written outside the project"
    );

    // Reading through that symlink is refused too: a foreign run directory is never listed.
    fs::create_dir_all(outside.join("rev-000000000099-1")).unwrap();
    assert!(
        Store::new(&paths2).list_runs().is_err(),
        "listing must not follow the symlink out"
    );
    assert!(
        Store::new(&paths2)
            .existing_run(&digest(99), "a1b2c3d", "claude", None)
            .is_err()
    );
}

#[test]
fn store_immutable_records_accept_a_rewrite_of_the_same_bytes_and_refuse_a_different_one() {
    let (_root, paths) = flow_paths("store-immutable");
    let store = Store::new(&paths);
    let run = store
        .create_run(&new_run(&digest(15), Some("f"), false))
        .unwrap();
    run.write_immutable("stages/S-1.json", &json!({ "a": 1 }))
        .unwrap();
    run.write_immutable("stages/S-1.json", &json!({ "a": 1 }))
        .unwrap();
    assert!(
        run.write_immutable("stages/S-1.json", &json!({ "a": 2 }))
            .is_err()
    );
}

fn plant_broken_runs(root: &std::path::Path, prefix: &str) {
    let reviews = root.join(".vibe/run/flow/reviews");
    let missing = reviews.join(format!("rev-{prefix}-1"));
    std::fs::create_dir_all(&missing).unwrap();
    let garbage = reviews.join(format!("rev-{prefix}-2"));
    std::fs::create_dir_all(&garbage).unwrap();
    std::fs::write(garbage.join("status.json"), "{not json").unwrap();
}

#[test]
fn store_broken_run_directories_are_skipped_by_every_reader() {
    let (root, paths) = flow_paths("store-broken");
    let store = Store::new(&paths);
    let good = store
        .create_run(&new_run(&digest(30), Some("f"), false))
        .unwrap();
    good.finish(RunState::Done, Some(Verdict::GapsFound), None, None)
        .unwrap();
    let d = digest(31);
    plant_broken_runs(&root, "00000000001f");
    plant_broken_runs(&root, "00000000001e");

    assert_eq!(
        store
            .existing_run(&d, "a1b2c3d", "claude", Some("f"))
            .unwrap(),
        None
    );
    assert_eq!(store.automatic_runs("f").unwrap(), 1);
    store.check_cap("f", 5, false).unwrap();
    store.prior("f", &d).unwrap();
    let run = store.create_run(&new_run(&d, Some("f"), false)).unwrap();
    assert_eq!(run.id(), "rev-00000000001f-3");
    assert_eq!(
        store
            .existing_run(&d, "a1b2c3d", "claude", Some("f"))
            .unwrap()
            .as_deref(),
        Some("rev-00000000001f-3"),
        "the live run is still found beside the broken ones"
    );
}

#[test]
fn store_status_of_a_broken_run_still_errors() {
    let (root, paths) = flow_paths("store-broken-status");
    let store = Store::new(&paths);
    plant_broken_runs(&root, "000000000028");
    assert!(store.status("rev-000000000028-1").is_err());
    assert!(store.status("rev-000000000028-2").is_err());
}

#[test]
fn store_a_create_run_that_cannot_take_the_lock_leaves_no_directory() {
    let (root, paths) = flow_paths("store-busy-lock");
    let store = Store::new(&paths);
    let d = digest(50);
    let err = store
        .create_run_with(&new_run(&d, Some("f"), false), &|dir| {
            std::fs::write(dir.join("run.lock"), "held").unwrap();
        })
        .err()
        .expect("a busy lock refuses the run");
    assert!(err.contains("already held"), "{err}");
    let reviews = root.join(".vibe/run/flow/reviews");
    assert!(
        !reviews.join("rev-000000000032-1").exists(),
        "no half-made run directory is left"
    );
    assert!(store.list_runs().unwrap().is_empty());
    let run = store.create_run(&new_run(&d, Some("f"), false)).unwrap();
    assert_eq!(run.id(), "rev-000000000032-1");
}

#[test]
fn store_a_dismissal_makes_a_finished_run_non_reusable_for_its_feature_only() {
    let (_root, paths) = flow_paths("store-dismiss-reuse");
    let store = Store::new(&paths);
    let d = digest(10);
    let base = "a1b2c3d";
    let f = Some("f");
    let done = store.create_run(&new_run(&d, f, false)).unwrap();
    let done_id = done.id().to_string();
    done.finish(RunState::Done, Some(Verdict::GapsFound), None, None)
        .unwrap();
    let other = store.create_run(&new_run(&d, Some("g"), false)).unwrap();
    let other_id = other.id().to_string();
    other
        .finish(RunState::Done, Some(Verdict::GapsFound), None, None)
        .unwrap();
    assert_eq!(
        store.existing_run(&d, base, "claude", f).unwrap(),
        Some(done_id)
    );

    store.dismiss("f", "f-5e6f7a8b").unwrap();
    assert_eq!(store.existing_run(&d, base, "claude", f).unwrap(), None);
    assert_eq!(
        store.existing_run(&d, base, "claude", Some("g")).unwrap(),
        Some(other_id),
        "another feature's dismissal does not matter"
    );

    let running = store.create_run(&new_run(&d, f, false)).unwrap();
    assert_eq!(
        store.existing_run(&d, base, "claude", f).unwrap(),
        Some(running.id().to_string()),
        "a run still open is reused"
    );
}
