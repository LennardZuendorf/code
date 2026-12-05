#![allow(clippy::unwrap_used, clippy::expect_used)]
//! vibe-review/8: the report, the result file and the derived evidence.
//! Each guard is proven by a test that plants the defect it exists to catch.
mod support;

use serde_json::{Value, json};
use std::{
    fs,
    io::Write,
    path::Path,
    process::{Command, Stdio},
    time::SystemTime,
};
use vibe_flow::paths::FlowPaths;
use vibe_flow::review::finding::{Category, Evidence, Finding, FindingVerdict, Severity, StageId};
use vibe_flow::review::gate::{self, Derived, Facts, Stage, Verdict};
use vibe_flow::review::report::{self, EvidenceTarget, Outcome};
use vibe_flow::review::store::{NewRun, RunHandle, Store};

const CANDIDATE: &str = "git-object:0123456789abcdef0123456789abcdef01234567";

fn finding(
    id: &str,
    stage: StageId,
    severity: Severity,
    file: &str,
    line: u64,
    verdict: FindingVerdict,
) -> Finding {
    Finding {
        id: id.into(),
        stage,
        severity,
        category: Category::Correctness,
        summary: format!("summary of {id}"),
        evidence: vec![Evidence {
            file: file.into(),
            line,
        }],
        verdict,
        pre_existing: false,
        acknowledged: false,
        check: None,
        fix_prompt: None,
    }
}

fn ran(id: StageId) -> Stage {
    Stage {
        id,
        outcome: gate::Outcome::Ran,
    }
}

struct Fx {
    run_id: String,
    stages: Vec<Stage>,
    findings: Vec<Finding>,
    rejected: Vec<Finding>,
    ignored: Vec<String>,
    not_copied: Vec<String>,
    nested: Vec<String>,
    derived: Derived,
}

impl Fx {
    fn new(run_id: &str, findings: Vec<Finding>, rejected: Vec<Finding>) -> Self {
        let stages = vec![
            ran(StageId::S1),
            ran(StageId::S2),
            Stage {
                id: StageId::S3,
                outcome: gate::Outcome::Skipped(gate::REASON_ONE_WORKTREE.into()),
            },
        ];
        let derived = gate::derive(&Facts {
            reviewed: CANDIDATE,
            live: CANDIDATE,
            stages: &stages,
            findings: &findings,
            blocking: &[Severity::MustFix],
            allow_skip_without_requirements: false,
            human_checks: false,
        });
        Self {
            run_id: run_id.into(),
            stages,
            findings,
            rejected,
            ignored: Vec::new(),
            not_copied: Vec::new(),
            nested: Vec::new(),
            derived,
        }
    }

    fn outcome(&self) -> Outcome<'_> {
        Outcome {
            run_id: &self.run_id,
            host: "codex",
            candidate: CANDIDATE,
            base: "a1b2c3d",
            stages: &self.stages,
            findings: &self.findings,
            rejected: &self.rejected,
            settings_ignored: &self.ignored,
            ignored_files_not_copied: &self.not_copied,
            nested_repositories: &self.nested,
            derived: &self.derived,
        }
    }
}

fn blocking_fx(run_id: &str) -> Fx {
    let mut disputed = finding(
        "f-dispute",
        StageId::S2,
        Severity::ShouldFix,
        "src/retry.rs",
        57,
        FindingVerdict::Disputed,
    );
    disputed.check = Some("Whether tests/retry.rs already covers the branch.".into());
    Fx::new(
        run_id,
        vec![
            finding(
                "f-block",
                StageId::S2,
                Severity::MustFix,
                "src/retry.rs",
                42,
                FindingVerdict::Confirmed,
            ),
            disputed,
        ],
        vec![finding(
            "f-rejected",
            StageId::S2,
            Severity::CouldFix,
            "src/util.rs",
            9,
            FindingVerdict::Rejected,
        )],
    )
}

fn open_run(label: &str) -> (vibe_core::testscratch::Scratch, FlowPaths, RunHandle) {
    let root = support::scratch(label);
    let paths = support::paths_for(&root);
    let run = Store::new(&paths)
        .create_run(&NewRun {
            candidate: CANDIDATE,
            base: "a1b2c3d",
            host: "codex",
            feature: Some("x"),
            explicit: true,
        })
        .unwrap();
    (root, paths, run)
}

fn mtime(p: &Path) -> SystemTime {
    fs::metadata(p).unwrap().modified().unwrap()
}

fn node_errors(value: &Value) -> Vec<String> {
    let schema = support::manifest().join("../../contracts/review.schema.json");
    let lib = support::manifest().join("../../contracts/lib/schema.mjs");
    let script = format!(
        "import {{ validate }} from {lib:?};\n\
         import {{ readFileSync }} from 'node:fs';\n\
         const schema = JSON.parse(readFileSync({schema:?}, 'utf8'));\n\
         const value = JSON.parse(readFileSync(0, 'utf8'));\n\
         console.log(JSON.stringify(validate(schema, schema.$defs.review, value)));"
    );
    let mut child = Command::new("node")
        .args(["--input-type=module", "-e", &script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(value.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success(), "node validator failed to run");
    serde_json::from_slice(&out.stdout).unwrap()
}

// ---- result_json -----------------------------------------------------------

#[test]
fn report_result_json_blocking_case_validates_against_the_schema() {
    let fx = blocking_fx("rev-0123456789ab-2");
    let v = report::result_json(&fx.outcome());
    assert_eq!(node_errors(&v), Vec::<String>::new());
    // Discriminating: the validator rejects a corrupted copy of the same value.
    let mut bad = v.clone();
    bad["verdict"] = json!("bogus");
    assert!(!node_errors(&bad).is_empty());
    let mut bad = v.clone();
    bad["findings"][0]["evidence"] = json!([]);
    assert!(!node_errors(&bad).is_empty());
}

#[test]
fn report_result_json_matches_the_blocking_golden_shape() {
    let fx = blocking_fx("rev-0123456789ab-2");
    let v = report::result_json(&fx.outcome());
    let golden: Value = serde_json::from_str(
        &fs::read_to_string(
            support::manifest().join("../../contracts/fixtures/review/review/valid/blocking.json"),
        )
        .unwrap(),
    )
    .unwrap();
    let keys = |v: &Value| -> Vec<String> {
        let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
        k.sort();
        k
    };
    assert_eq!(keys(&v), keys(&golden));
    assert_eq!(v["v"], 1);
    assert_eq!(v["verdict"], "gaps_found");
    assert_eq!(v["candidate"]["digest"], CANDIDATE);
    assert_eq!(v["candidate"]["base"], "a1b2c3d");
    assert_eq!(v["stages"], golden["stages"]);
}

#[test]
fn report_result_json_keeps_rejected_findings_only_in_rejected() {
    let fx = blocking_fx("rev-0123456789ab-2");
    let v = report::result_json(&fx.outcome());
    let ids = |key: &str| -> Vec<String> {
        v[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["id"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(ids("findings"), ["f-block", "f-dispute"]);
    assert_eq!(ids("rejected"), ["f-rejected"]);
}

#[test]
fn report_result_json_omits_empty_optionals_and_carries_the_reason() {
    let mut fx = Fx::new("rev-0123456789ab-1", Vec::new(), Vec::new());
    let v = report::result_json(&fx.outcome());
    assert_eq!(v["verdict"], "passed");
    for key in [
        "reason",
        "rejected",
        "settings_ignored",
        "ignored_files_not_copied",
        "nested_repositories",
    ] {
        assert!(v.get(key).is_none(), "{key} should be absent");
    }
    assert_eq!(node_errors(&v), Vec::<String>::new());

    fx.derived = Derived {
        verdict: Verdict::HumanNeeded,
        reason: Some("stale: the candidate changed after the review".into()),
    };
    fx.ignored = vec!["review.blocking".into()];
    fx.not_copied = vec![".env".into()];
    fx.nested = vec![".claude/worktrees/agent-x".into()];
    let v = report::result_json(&fx.outcome());
    assert_eq!(v["verdict"], "human_needed");
    assert_eq!(v["reason"], "stale: the candidate changed after the review");
    assert_eq!(v["settings_ignored"], json!(["review.blocking"]));
    assert_eq!(v["ignored_files_not_copied"], json!([".env"]));
    assert_eq!(
        v["nested_repositories"],
        json!([".claude/worktrees/agent-x"])
    );
    assert_eq!(node_errors(&v), Vec::<String>::new());
}

// ---- report.md -------------------------------------------------------------

#[test]
fn report_md_opens_with_verdict_reason_and_the_reviewed_candidate() {
    let mut fx = Fx::new("rev-0123456789ab-1", Vec::new(), Vec::new());
    fx.derived = Derived {
        verdict: Verdict::HumanNeeded,
        reason: Some("S-2 could not run: no host".into()),
    };
    let md = report::report_md(&fx.outcome());
    let head: String = md.lines().take(8).collect::<Vec<_>>().join("\n");
    assert!(head.contains("human_needed"), "{head}");
    assert!(head.contains("S-2 could not run: no host"), "{head}");
    assert!(head.contains(CANDIDATE), "{head}");
    assert!(md.contains("S-1: ran"));
    assert!(md.contains("S-3: skipped (one worktree)"));
}

#[test]
fn report_md_groups_by_file_most_severe_first_and_pre_existing_after() {
    let mut pre = finding(
        "f-pre",
        StageId::S2,
        Severity::MustFix,
        "src/a.rs",
        3,
        FindingVerdict::Confirmed,
    );
    pre.pre_existing = true;
    let confirmed = |id: &str, severity, file: &str, line| {
        finding(
            id,
            StageId::S2,
            severity,
            file,
            line,
            FindingVerdict::Confirmed,
        )
    };
    let fx = Fx::new(
        "rev-0123456789ab-1",
        vec![
            confirmed("f-could", Severity::CouldFix, "src/z.rs", 1),
            confirmed("f-should", Severity::ShouldFix, "src/m.rs", 1),
            confirmed("f-must", Severity::MustFix, "src/q.rs", 1),
            confirmed("f-should2", Severity::ShouldFix, "src/q.rs", 9),
            confirmed("f-must2", Severity::MustFix, "src/q.rs", 20),
            pre,
        ],
        Vec::new(),
    );
    let md = report::report_md(&fx.outcome());
    let at = |needle: &str| {
        md.find(needle)
            .unwrap_or_else(|| panic!("{needle} missing\n{md}"))
    };
    // Files: q (must_fix) < m (should_fix) < z (could_fix) < a (pre-existing only).
    assert!(at("### src/q.rs") < at("### src/m.rs"));
    assert!(at("### src/m.rs") < at("### src/z.rs"));
    assert!(at("### src/z.rs") < at("### src/a.rs"));
    // Within a file: must_fix before should_fix.
    assert!(at("`f-must`") < at("`f-should2`"));
    assert!(at("`f-must2`") < at("`f-should2`"));
    // A pre-existing finding is labelled.
    let pre_line = md.lines().find(|l| l.contains("`f-pre`")).unwrap();
    assert!(pre_line.contains("pre-existing"), "{pre_line}");
}

#[test]
fn report_md_puts_a_files_pre_existing_findings_after_its_own() {
    let mut pre = finding(
        "f-old",
        StageId::S2,
        Severity::MustFix,
        "src/q.rs",
        1,
        FindingVerdict::Confirmed,
    );
    pre.pre_existing = true;
    let fx = Fx::new(
        "rev-0123456789ab-1",
        vec![
            pre,
            finding(
                "f-new",
                StageId::S2,
                Severity::CouldFix,
                "src/q.rs",
                50,
                FindingVerdict::Confirmed,
            ),
        ],
        Vec::new(),
    );
    let md = report::report_md(&fx.outcome());
    assert!(md.find("`f-new`").unwrap() < md.find("`f-old`").unwrap());
}

#[test]
fn report_md_omits_rejected_findings_and_shows_the_disputed_check() {
    let fx = blocking_fx("rev-0123456789ab-2");
    let md = report::report_md(&fx.outcome());
    assert!(!md.contains("f-rejected"), "{md}");
    assert!(!md.contains("summary of f-rejected"), "{md}");
    assert!(!md.contains("src/util.rs"), "{md}");
    assert!(md.contains("f-dispute"));
    assert!(md.contains("Whether tests/retry.rs already covers the branch."));
    assert!(md.contains("gaps_found"));
}

#[test]
fn report_md_renders_s1_findings_as_a_requirement_table() {
    let mut req = finding(
        "R4",
        StageId::S1,
        Severity::MustFix,
        "docs/spec/product.md",
        12,
        FindingVerdict::Confirmed,
    );
    req.category = Category::Requirement;
    req.summary = "Requirement with a | pipe\nand a newline".into();
    let fx = Fx::new(
        "rev-0123456789ab-1",
        vec![
            req,
            finding(
                "f-code",
                StageId::S2,
                Severity::ShouldFix,
                "src/a.rs",
                1,
                FindingVerdict::Confirmed,
            ),
        ],
        Vec::new(),
    );
    let md = report::report_md(&fx.outcome());
    assert!(md.contains("| Requirement |"), "{md}");
    let row = md.lines().find(|l| l.starts_with("| R4 |")).expect("row");
    // Five columns: six unescaped pipes.
    assert_eq!(
        row.matches('|').count() - row.matches("\\|").count(),
        6,
        "{row}"
    );
    assert!(md.contains("### src/a.rs"));
    assert!(!md.contains("### docs/spec/product.md"));
}

#[test]
fn report_md_review_details_lists_settings_ignored_and_files_not_copied() {
    let mut fx = Fx::new("rev-0123456789ab-1", Vec::new(), Vec::new());
    let plain = report::report_md(&fx.outcome());
    assert!(plain.contains("## Review details"));
    fx.ignored = vec!["review.blocking".into()];
    fx.not_copied = vec![".env.local".into()];
    let md = report::report_md(&fx.outcome());
    let details = &md[md.find("## Review details").unwrap()..];
    assert!(details.contains("review.blocking"));
    assert!(details.contains(".env.local"));
}

// ---- close -----------------------------------------------------------------

#[test]
fn report_verdict_json_is_exactly_one_line_with_fixed_key_order() {
    let (_root, paths, run) = open_run("report-verdict");
    let fx = blocking_fx(run.id());
    report::close(&run, &paths, &fx.outcome(), None).unwrap();
    let text = fs::read_to_string(run.dir().join("verdict.json")).unwrap();
    assert_eq!(
        text,
        format!("{{\"verdict\":\"gaps_found\",\"candidate\":\"{CANDIDATE}\"}}\n")
    );
    assert_eq!(text.matches('\n').count(), 1);
}

#[test]
fn report_close_writes_latest_json_and_report_md_into_the_run() {
    let (_root, paths, run) = open_run("report-files");
    let fx = blocking_fx(run.id());
    let closed = report::close(&run, &paths, &fx.outcome(), None).unwrap();
    let latest_text = fs::read_to_string(run.dir().join("latest.json")).unwrap();
    let latest: Value = serde_json::from_str(&latest_text).unwrap();
    assert_eq!(latest, report::result_json(&fx.outcome()));
    let report_md = fs::read_to_string(run.dir().join("report.md")).unwrap();
    assert_eq!(report_md, report::report_md(&fx.outcome()));
    assert_eq!(closed.verdict, Verdict::GapsFound);
    assert_eq!(
        closed.report,
        format!(".vibe/run/flow/reviews/{}/report.md", run.id())
    );
    assert!(closed.evidence.is_none());
    assert!(!report_md.contains("f-rejected"));
    assert!(latest_text.contains("f-rejected"));
}

#[test]
fn report_close_with_a_feature_writes_exact_evidence_last() {
    let (root, paths, run) = open_run("report-evidence");
    let fx = blocking_fx(run.id());
    let closed = report::close(
        &run,
        &paths,
        &fx.outcome(),
        Some(&EvidenceTarget::Feature("x".into())),
    )
    .unwrap();
    let evidence = root.join(".vibe/run/flow/evidence/feature-x.md");
    assert_eq!(closed.evidence.as_deref(), Some(evidence.as_path()));
    let want = format!(
        "---\nverdict: gaps_found\nrun: {}\ncandidate: {CANDIDATE}\n---\n# Review evidence\n\
         gaps_found. Report: .vibe/run/flow/reviews/{}/report.md\n",
        run.id(),
        run.id()
    );
    assert_eq!(fs::read_to_string(&evidence).unwrap(), want);
    // The evidence file is the newest thing the run wrote. status.json is the
    // run's own mutable record, rewritten by finish after the evidence.
    for name in ["latest.json", "report.md", "verdict.json"] {
        let written = run.dir().join(name);
        assert!(written.is_file(), "{name}");
        assert!(mtime(&evidence) >= mtime(&written), "{name}");
    }
}

#[test]
fn report_evidence_reason_goes_on_one_line() {
    let (root, paths, run) = open_run("report-evidence-reason");
    let mut fx = Fx::new(run.id(), Vec::new(), Vec::new());
    fx.derived = Derived {
        verdict: Verdict::HumanNeeded,
        reason: Some("stale:\nthe candidate changed".into()),
    };
    report::close(
        &run,
        &paths,
        &fx.outcome(),
        Some(&EvidenceTarget::Feature("x".into())),
    )
    .unwrap();
    let text = fs::read_to_string(root.join(".vibe/run/flow/evidence/feature-x.md")).unwrap();
    assert!(text.starts_with("---\nverdict: human_needed\n"));
    assert_eq!(text.lines().count(), 7, "{text}");
    assert!(text.contains("human_needed: stale: the candidate changed. Report: "));
}

#[test]
fn report_close_without_record_writes_no_evidence_file() {
    let (root, paths, run) = open_run("report-no-record");
    let fx = blocking_fx(run.id());
    report::close(&run, &paths, &fx.outcome(), None).unwrap();
    assert!(!root.join(".vibe/run/flow/evidence").exists());
}

#[test]
fn report_quick_target_writes_quick_md() {
    let (root, paths, run) = open_run("report-quick");
    let fx = Fx::new(run.id(), Vec::new(), Vec::new());
    let closed = report::close(&run, &paths, &fx.outcome(), Some(&EvidenceTarget::Quick)).unwrap();
    let path = root.join(".vibe/run/flow/evidence/quick.md");
    assert_eq!(closed.evidence.as_deref(), Some(path.as_path()));
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("---\nverdict: passed\n"));
    assert!(
        !root
            .join(".vibe/run/flow/evidence/feature-quick.md")
            .exists()
    );
}

#[test]
fn report_unsafe_feature_names_are_refused_before_anything_is_written() {
    for name in ["../x", "a/b", "", "a b", "x\ny", "a:b"] {
        let (root, paths, run) = open_run("report-unsafe");
        let fx = blocking_fx(run.id());
        let got = report::close(
            &run,
            &paths,
            &fx.outcome(),
            Some(&EvidenceTarget::Feature(name.into())),
        );
        assert!(got.is_err(), "{name:?} accepted");
        assert!(!run.dir().join("latest.json").exists(), "{name:?}");
        assert!(!root.join(".vibe/run/flow/evidence").exists(), "{name:?}");
    }
}

#[test]
fn report_close_leaves_the_run_done_with_the_verdict_and_report_path() {
    let (_root, paths, run) = open_run("report-status");
    let fx = blocking_fx(run.id());
    report::close(&run, &paths, &fx.outcome(), None).unwrap();
    let st = Store::new(&paths).status(run.id()).unwrap();
    assert_eq!(st["state"], "done");
    assert_eq!(st["verdict"], "gaps_found");
    assert_eq!(
        st["report"],
        format!(".vibe/run/flow/reviews/{}/report.md", run.id())
    );
}

#[test]
fn report_close_refuses_a_foreign_run_id_and_a_malformed_candidate() {
    let (_root, paths, run) = open_run("report-refuse");
    let fx = blocking_fx("rev-ffffffffffff-9");
    assert!(report::close(&run, &paths, &fx.outcome(), None).is_err());
    assert!(!run.dir().join("latest.json").exists());

    let fx = blocking_fx(run.id());
    let mut o = fx.outcome();
    o.candidate = "git-object:zz\n";
    assert!(report::close(&run, &paths, &o, None).is_err());
    assert!(!run.dir().join("latest.json").exists());
}
