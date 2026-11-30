#![allow(clippy::unwrap_used, clippy::expect_used)]
//! vibe-review tests, one section per plan unit. Each guard is proven by a test
//! that plants the defect it exists to catch.
use serde_json::{Value, json};
use std::{fs, path::PathBuf};
use vibe_flow::review::finding::{
    Category, Finding, FindingVerdict, Rejection, Severity, StageId, assign_id, parse_finding,
};
use vibe_flow::review::gate::{
    Derived, Facts, Outcome, REASON_NO_REQUIREMENTS, REASON_ONE_WORKTREE, Stage, Verdict, derive,
    exit_status,
};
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
