#![allow(clippy::unwrap_used, clippy::expect_used)]
//! `spec_feature` ops over the typed API (spec-strategy-feature-tools/3+).
mod common;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use vibe_spec::{
    ContextSelector, FeatureOp, FeatureOpRequest, Runtime, SpecApi, SpecError, SpecRequest,
};

const PLAN: &str = "docs/superpowers/plans/2026-01-15-alpha.md";
const ALPHA_PLAN: &str = "# Alpha plan\n\n### Task 1: First\n- [x] one\n- [ ] two\n";
const BETA_PLAN: &str = "# Beta plan\n\n### beta/1 - Unit\n- [x] a\n- [x] b\n- [x] c\n";

fn runtime(cwd: &Path, store: &Path) -> Runtime {
    Runtime {
        cwd: cwd.to_owned(),
        env: BTreeMap::from([
            ("HOME".into(), cwd.as_os_str().to_owned()),
            ("PATH".into(), std::env::var_os("PATH").unwrap_or_default()),
            ("VIBE_STORE".into(), store.as_os_str().to_owned()),
            ("LC_ALL".into(), "C".into()),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        ]),
    }
}

fn api(cwd: &Path) -> SpecApi {
    SpecApi::new(runtime(cwd, &cwd.join("store"))).unwrap()
}

/// A repo-first project: one superpowers feature (`alpha`) and one fallback feature (`beta`).
fn project(name: &str) -> vibe_core::testscratch::Scratch {
    let p = common::project(name);
    common::write(&p, "docs/spec/product.md", "# Product\n");
    common::write(&p, PLAN, ALPHA_PLAN);
    common::write(&p, "docs/spec/features/beta/plan.md", BETA_PLAN);
    p
}

fn status(p: &Path, feature: Option<&str>) -> Result<Value, SpecError> {
    api(p)
        .execute(SpecRequest::FeatureOp(FeatureOpRequest {
            selector: ContextSelector::default(),
            op: FeatureOp::Status {
                feature: feature.map(str::to_owned),
            },
        }))
        .map(|r| r.data)
}

fn entry<'a>(data: &'a Value, name: &str) -> &'a Value {
    data["features"]
        .as_array()
        .unwrap()
        .iter()
        .find(|f| f["feature"] == name)
        .unwrap_or_else(|| panic!("no feature {name} in {data}"))
}

#[test]
fn status_lists_features_with_counts() {
    let p = project("ft-status-list");
    let data = status(&p, None).unwrap();
    assert_eq!(data["v"], 1);
    assert_eq!(data["store"], "repo");
    assert_eq!(data["anchor"], p.join("docs/spec").to_str().unwrap());
    assert!(data["branch"].is_null() || data["branch"].is_string());
    assert!(data.get("rows").is_none());
    assert_eq!(data["features"].as_array().unwrap().len(), 2);
    let alpha = entry(&data, "alpha");
    assert_eq!(alpha["backend"], "superpowers");
    assert_eq!(alpha["layer"], "superpowers");
    assert_eq!(
        (alpha["done"].as_u64(), alpha["total"].as_u64()),
        (Some(1), Some(2))
    );
    let source = alpha["source"].as_array().unwrap();
    assert_eq!(source.len(), 1);
    assert_eq!(source[0]["path"], "superpowers/plans/2026-01-15-alpha.md");
    assert_eq!(
        source[0]["revision"],
        vibe_core::markers::hash_bytes(ALPHA_PLAN.as_bytes())
    );
    assert!(alpha["digest"].is_string());
    let beta = entry(&data, "beta");
    assert_eq!(beta["backend"], "superpowers");
    assert_eq!(beta["layer"], "fallback");
    assert_eq!(
        (beta["done"].as_u64(), beta["total"].as_u64()),
        (Some(3), Some(3))
    );
    assert_eq!(beta["source"][0]["path"], "spec/features/beta/plan.md");
}

#[test]
fn status_of_a_name_adds_rows() {
    let p = project("ft-status-rows");
    let data = status(&p, Some("alpha")).unwrap();
    assert_eq!(data["features"].as_array().unwrap().len(), 1);
    assert_eq!(
        data["rows"],
        serde_json::json!([
            {"id":"Task 1","status":"in-progress","title":"First","done":1,"total":2}
        ])
    );
    let beta = status(&p, Some("beta")).unwrap();
    assert_eq!(beta["rows"][0]["id"], "beta/1");
    assert_eq!(beta["rows"][0]["status"], "done");
}

#[test]
fn status_digest_changes_on_any_source_edit_and_is_stable_otherwise() {
    let p = project("ft-status-digest");
    let first = status(&p, Some("alpha")).unwrap();
    let again = status(&p, Some("alpha")).unwrap();
    assert_eq!(
        first["features"][0]["digest"],
        again["features"][0]["digest"]
    );
    let listed = status(&p, None).unwrap();
    assert_eq!(
        entry(&listed, "alpha")["digest"],
        first["features"][0]["digest"]
    );
    common::write(&p, PLAN, &ALPHA_PLAN.replace("- [ ] two", "- [x] two"));
    let edited = status(&p, Some("alpha")).unwrap();
    assert_ne!(
        first["features"][0]["digest"],
        edited["features"][0]["digest"]
    );
    assert_ne!(
        first["features"][0]["source"][0]["revision"],
        edited["features"][0]["source"][0]["revision"]
    );
    // A bound design doc is part of the source, so editing it moves the digest too.
    common::write(
        &p,
        "docs/superpowers/specs/2026-01-15-alpha-design.md",
        "# Alpha design\n",
    );
    let with_design = status(&p, Some("alpha")).unwrap();
    assert_eq!(
        with_design["features"][0]["source"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    assert_ne!(
        edited["features"][0]["digest"],
        with_design["features"][0]["digest"]
    );
}

#[test]
fn status_of_an_ambiguous_name_is_feature_ambiguous() {
    let p = project("ft-status-ambiguous");
    std::fs::create_dir_all(p.join("openspec/changes/alpha")).unwrap();
    assert_eq!(
        status(&p, Some("alpha")).unwrap_err().code,
        "feature_ambiguous"
    );
}

#[test]
fn status_of_an_openspec_only_name_is_openspec_unreadable() {
    let p = project("ft-status-openspec");
    std::fs::create_dir_all(p.join("openspec/changes/gamma")).unwrap();
    assert_eq!(
        status(&p, Some("gamma")).unwrap_err().code,
        "openspec_unreadable"
    );
}

#[test]
fn status_of_a_missing_name_names_both_roots() {
    let p = project("ft-status-missing");
    let err = status(&p, Some("nope")).unwrap_err();
    assert_eq!(err.code, "feature_not_found");
    assert!(
        err.message.contains("superpowers/plans/"),
        "{}",
        err.message
    );
    assert!(
        err.message.contains("spec/features/nope/"),
        "{}",
        err.message
    );
}

#[test]
fn status_of_an_invalid_name_is_invalid_feature() {
    let p = project("ft-status-invalid");
    for name in ["Alpha", "a/b", "-a", ""] {
        assert_eq!(
            status(&p, Some(name)).unwrap_err().code,
            "invalid_feature",
            "{name:?}"
        );
    }
}

#[test]
fn status_of_an_empty_plan_has_no_rows_and_is_ok() {
    let p = project("ft-status-empty");
    common::write(&p, PLAN, "# Alpha plan\n\nNothing yet.\n");
    let data = status(&p, Some("alpha")).unwrap();
    assert_eq!(data["rows"], serde_json::json!([]));
    let alpha = &data["features"][0];
    assert_eq!(
        (alpha["done"].as_u64(), alpha["total"].as_u64()),
        (Some(0), Some(0))
    );
    assert!(alpha["digest"].is_string());
}

#[test]
fn status_names_a_feature_called_status_or_task() {
    let p = project("ft-status-op-named");
    common::write(
        &p,
        "docs/superpowers/plans/2026-01-15-status.md",
        "### Task 1\n- [ ] a\n",
    );
    let data = status(&p, Some("status")).unwrap();
    assert_eq!(data["features"][0]["feature"], "status");
    assert_eq!(data["rows"][0]["status"], "todo");
}

#[test]
fn the_other_ops_are_unsupported_until_their_task() {
    let p = project("ft-unsupported");
    let ops = [
        FeatureOp::Check {
            feature: "alpha".into(),
        },
        FeatureOp::Close {
            feature: "alpha".into(),
            confirm: true,
            expected_revision: "0".into(),
        },
    ];
    for op in ops {
        let err = api(&p)
            .execute(SpecRequest::FeatureOp(FeatureOpRequest {
                selector: ContextSelector::default(),
                op,
            }))
            .unwrap_err();
        assert_eq!(err.code, "unsupported_op");
    }
}

/// Per-file revision of the bound plan, as `status` reports it.
fn plan_revision(p: &Path, feature: &str) -> String {
    let data = status(p, Some(feature)).unwrap();
    data["features"][0]["source"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| {
            let path = s["path"].as_str().unwrap();
            path.starts_with("superpowers/plans/") || path.ends_with("/plan.md")
        })
        .map(|s| s["revision"].as_str().unwrap().to_owned())
        .unwrap()
}

fn task_at(
    p: &Path,
    feature: &str,
    id: &str,
    step: Option<usize>,
    done: bool,
    revision: &str,
) -> Result<Value, SpecError> {
    api(p)
        .execute(SpecRequest::FeatureOp(FeatureOpRequest {
            selector: ContextSelector::default(),
            op: FeatureOp::Task {
                feature: feature.into(),
                id: id.into(),
                step,
                done,
                expected_revision: revision.into(),
            },
        }))
        .map(|r| r.data)
}

fn task(
    p: &Path,
    feature: &str,
    id: &str,
    step: Option<usize>,
    done: bool,
) -> Result<Value, SpecError> {
    task_at(p, feature, id, step, done, &plan_revision(p, feature))
}

#[test]
fn task_ticks_one_step_and_returns_new_status() {
    let p = project("ft-task-tick");
    let open = "# Alpha plan\n\n### Task 1: First\n- [ ] one\n- [ ] two\n";
    common::write(&p, PLAN, open);
    let before = plan_revision(&p, "alpha");
    let data = task_at(&p, "alpha", "Task 1", Some(1), true, &before).unwrap();
    assert_eq!(
        std::fs::read(p.join(PLAN)).unwrap(),
        open.replace("- [ ] one", "- [x] one").into_bytes()
    );
    assert_eq!(data["v"], 1);
    assert_eq!(data["feature"], "alpha");
    assert_eq!(data["id"], "Task 1");
    assert_eq!(data["step"], 1);
    assert_eq!(data["status"], "in-progress");
    assert_eq!(data["store"], "repo");
    let after = plan_revision(&p, "alpha");
    assert_ne!(before, after);
    assert_eq!(data["revision"], after);
    let listed = status(&p, Some("alpha")).unwrap();
    assert_eq!(data["digest"], listed["features"][0]["digest"]);
    assert_eq!(listed["rows"][0]["status"], "in-progress");
    // The new revision chains into the next tick; unticking reverses it.
    let data = task_at(&p, "alpha", "Task 1", Some(2), true, &after).unwrap();
    assert_eq!(data["status"], "done");
    let data = task(&p, "alpha", "Task 1", Some(2), false).unwrap();
    assert_eq!(data["status"], "in-progress");
}

#[test]
fn task_with_a_stale_revision_is_refused_and_the_file_is_untouched() {
    let p = project("ft-task-stale");
    let err = task_at(&p, "alpha", "Task 1", Some(2), true, "0").unwrap_err();
    assert_eq!(err.code, "revision_changed");
    assert_eq!(std::fs::read(p.join(PLAN)).unwrap(), ALPHA_PLAN.as_bytes());
}

#[test]
fn task_refuses_unknown_task_unknown_step_missing_step_already_set() {
    let p = project("ft-task-refusals");
    let code = |id: &str, step: Option<usize>, done: bool| {
        task(&p, "alpha", id, step, done).unwrap_err().code
    };
    assert_eq!(code("Task 9", Some(1), true), "task_not_found");
    assert_eq!(code("Task 1", Some(3), true), "step_not_found");
    assert_eq!(code("Task 1", Some(0), true), "step_not_found");
    assert_eq!(code("Task 1", None, true), "step_required");
    assert_eq!(code("Task 1", Some(1), true), "already_set");
    assert_eq!(code("Task 1", Some(2), false), "already_set");
    common::write(
        &p,
        PLAN,
        "### Task 1: A\n- [ ] a\n\n### Task 1: B\n- [ ] b\n\n### Task 2: Bare\n\nprose\n",
    );
    assert_eq!(code("Task 1", Some(1), true), "task_ambiguous");
    assert_eq!(code("Task 2", Some(1), true), "step_not_found");
    assert_eq!(code("Task 2", None, true), "step_not_found");
    assert_eq!(
        std::fs::read_to_string(p.join(PLAN)).unwrap(),
        "### Task 1: A\n- [ ] a\n\n### Task 1: B\n- [ ] b\n\n### Task 2: Bare\n\nprose\n"
    );
}

#[test]
fn task_does_not_tick_a_box_in_fenced_code() {
    let p = project("ft-task-fenced");
    let text = "### Task 1: A\n```\n- [ ] fake\n```\n- [ ] real\n";
    common::write(&p, PLAN, text);
    assert_eq!(
        task(&p, "alpha", "Task 1", Some(2), true).unwrap_err().code,
        "step_not_found"
    );
    task(&p, "alpha", "Task 1", Some(1), true).unwrap();
    assert_eq!(
        std::fs::read_to_string(p.join(PLAN)).unwrap(),
        text.replace("- [ ] real", "- [x] real")
    );
}

#[test]
fn task_on_a_table_plan_is_task_form_unsupported() {
    let p = project("ft-task-table");
    let table = "# Gamma plan\n\n| Unit | Status |\n|---|---|\n| gamma/1 | todo |\n";
    common::write(&p, "docs/spec/features/gamma/plan.md", table);
    let err = task(&p, "gamma", "gamma/1", Some(1), true).unwrap_err();
    assert_eq!(err.code, "task_form_unsupported");
    assert_eq!(
        std::fs::read_to_string(p.join("docs/spec/features/gamma/plan.md")).unwrap(),
        table
    );
}

#[test]
fn a_hand_edit_after_status_makes_task_refuse() {
    let p = project("ft-task-hand-edit");
    let seen = plan_revision(&p, "alpha");
    let edited = format!("{ALPHA_PLAN}\nHand edit.\n");
    common::write(&p, PLAN, &edited);
    let err = task_at(&p, "alpha", "Task 1", Some(2), true, &seen).unwrap_err();
    assert_eq!(err.code, "revision_changed");
    assert_eq!(std::fs::read(p.join(PLAN)).unwrap(), edited.as_bytes());
}

#[test]
fn a_feature_named_status_can_be_ticked() {
    let p = project("ft-task-named-status");
    let plan = "docs/superpowers/plans/2026-01-15-status.md";
    common::write(&p, plan, "### Task 1\n- [ ] a\n");
    let data = task(&p, "status", "Task 1", Some(1), true).unwrap();
    assert_eq!(data["feature"], "status");
    assert_eq!(data["status"], "done");
    assert_eq!(
        std::fs::read_to_string(p.join(plan)).unwrap(),
        "### Task 1\n- [x] a\n"
    );
}

#[test]
fn task_ticks_a_fallback_unit_plan() {
    let p = project("ft-task-unit");
    let data = task(&p, "beta", "beta/1", Some(2), false).unwrap();
    assert_eq!(data["status"], "in-progress");
    assert_eq!(
        std::fs::read_to_string(p.join("docs/spec/features/beta/plan.md")).unwrap(),
        BETA_PLAN.replace("- [x] b", "- [ ] b")
    );
    assert_eq!(
        task(&p, "beta", "Task 1", Some(1), true).unwrap_err().code,
        "task_not_found"
    );
}

#[test]
fn task_keeps_crlf_line_endings_and_sees_an_untitled_crlf_heading() {
    let p = project("ft-task-crlf");
    let text = "# Alpha plan\r\n\r\n### Task 1\r\n- [ ] one\r\n- [ ] two\r\n";
    common::write(&p, PLAN, text);
    let rows = status(&p, Some("alpha")).unwrap()["rows"].clone();
    assert_eq!(rows[0]["id"], "Task 1");
    assert_eq!(rows[0]["total"], 2);
    let plan = api(&p)
        .execute(SpecRequest::Plan(vibe_spec::PlanRequest {
            selector: ContextSelector::default(),
            feature: "alpha".into(),
        }))
        .unwrap()
        .data;
    assert!(plan.to_string().contains("Task 1"), "{plan}");
    task(&p, "alpha", "Task 1", Some(2), true).unwrap();
    let got = std::fs::read(p.join(PLAN)).unwrap();
    assert_eq!(got.len(), text.len());
    assert_eq!(got, text.replace("- [ ] two", "- [x] two").into_bytes());
}

#[test]
fn task_on_an_openspec_name_is_openspec_unreadable() {
    let p = project("ft-task-openspec");
    std::fs::create_dir_all(p.join("openspec/changes/gamma")).unwrap();
    let err = task_at(&p, "gamma", "1.1", Some(1), true, "0").unwrap_err();
    assert_eq!(err.code, "openspec_unreadable");
}

#[test]
fn task_on_a_missing_or_invalid_feature_is_refused_like_status() {
    let p = project("ft-task-miss");
    assert_eq!(
        task_at(&p, "nope", "Task 1", Some(1), true, "0")
            .unwrap_err()
            .code,
        "feature_not_found"
    );
    assert_eq!(
        task_at(&p, "No", "Task 1", Some(1), true, "0")
            .unwrap_err()
            .code,
        "invalid_feature"
    );
}

#[test]
fn task_in_a_global_store_commits_the_tick_and_says_so() {
    let owner = common::project("ft-task-global");
    let code = owner.join("code");
    std::fs::create_dir(&code).unwrap();
    let date = "2026-01-01T00:00:00Z";
    common::git(&code, date, &["init", "-b", "main"]);
    common::git(&code, date, &["commit", "--allow-empty", "-m", "initial"]);
    let rt = runtime(&code, &owner.join("store"));
    let argv: Vec<std::ffi::OsString> = ["vibe-spec", "project", "init", "--mode", "global-first"]
        .into_iter()
        .map(Into::into)
        .collect();
    let init = vibe_spec::run_cli(&argv, &rt, &mut std::io::Cursor::new(Vec::new()));
    assert_eq!(init.exit, 0, "{}", String::from_utf8_lossy(&init.stderr));
    let api = SpecApi::new(rt).unwrap();
    let op = |op: FeatureOp| {
        api.execute(SpecRequest::FeatureOp(FeatureOpRequest {
            selector: ContextSelector::default(),
            op,
        }))
        .map(|r| r.data)
    };
    let status = || {
        op(FeatureOp::Status {
            feature: Some("alpha".into()),
        })
        .unwrap()
    };
    let token = api
        .resolve_context(&ContextSelector::default())
        .unwrap()
        .revision_token;
    api.execute(SpecRequest::WriteDocument(
        vibe_spec::WriteDocumentRequest {
            selector: ContextSelector::default(),
            path: "superpowers/plans/2026-01-15-alpha.md".into(),
            content: "### Task 1: First\n- [ ] one\n- [ ] two\n".into(),
            expected_revision: token,
        },
    ))
    .unwrap();
    let seen = status();
    assert_eq!(seen["rows"][0]["status"], "todo");
    let revision = seen["features"][0]["source"][0]["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    let tick = |step, revision: &str| {
        op(FeatureOp::Task {
            feature: "alpha".into(),
            id: "Task 1".into(),
            step: Some(step),
            done: true,
            expected_revision: revision.into(),
        })
    };
    let data = tick(1, &revision).unwrap();
    assert_eq!(data["store"], "global");
    assert_eq!(data["status"], "in-progress");
    let after = status();
    assert_eq!(after["rows"][0]["status"], "in-progress");
    assert_eq!(
        after["features"][0]["source"][0]["revision"],
        data["revision"]
    );
    // The stale revision is now refused in the global store too.
    assert_eq!(tick(2, &revision).unwrap_err().code, "revision_changed");
}

const BETA_PLAN_PATH: &str = "docs/spec/features/beta/plan.md";

fn feature_op(p: &Path, op: FeatureOp) -> Result<Value, SpecError> {
    api(p)
        .execute(SpecRequest::FeatureOp(FeatureOpRequest {
            selector: ContextSelector::default(),
            op,
        }))
        .map(|r| r.data)
}

fn read(p: &Path, feature: &str, path: &str) -> Result<Value, SpecError> {
    feature_op(
        p,
        FeatureOp::Read {
            feature: feature.into(),
            path: path.into(),
        },
    )
}

fn write_at(
    p: &Path,
    feature: &str,
    path: &str,
    content: &str,
    revision: &str,
) -> Result<Value, SpecError> {
    feature_op(
        p,
        FeatureOp::Write {
            feature: feature.into(),
            path: path.into(),
            content: content.into(),
            expected_revision: revision.into(),
        },
    )
}

const ALPHA_LOGICAL: &str = "superpowers/plans/2026-01-15-alpha.md";

#[test]
fn read_returns_content_and_revision() {
    let p = project("ft-read");
    let data = read(&p, "alpha", ALPHA_LOGICAL).unwrap();
    assert_eq!(data["v"], 1);
    assert_eq!(data["feature"], "alpha");
    assert_eq!(data["path"], ALPHA_LOGICAL);
    assert_eq!(data["content"], ALPHA_PLAN);
    assert_eq!(data["revision"], plan_revision(&p, "alpha"));
    assert_eq!(data["store"], "repo");
    assert_eq!(data["anchor"], p.join("docs/spec").to_str().unwrap());
    assert!(data["branch"].is_null() || data["branch"].is_string());
    // A fallback artifact reads the same way.
    let beta = read(&p, "beta", "spec/features/beta/plan.md").unwrap();
    assert_eq!(beta["content"], BETA_PLAN);
    assert_eq!(beta["revision"], plan_revision(&p, "beta"));
    // A bound design doc is readable too, not only the plan.
    common::write(
        &p,
        "docs/superpowers/specs/2026-01-15-alpha-design.md",
        "# Alpha design\n",
    );
    let design = read(&p, "alpha", "superpowers/specs/2026-01-15-alpha-design.md").unwrap();
    assert_eq!(design["content"], "# Alpha design\n");
}

#[test]
fn read_refuses_a_path_outside_the_feature() {
    let p = project("ft-read-unbound");
    for path in [
        "spec/features/beta/plan.md",
        "spec/product.md",
        "superpowers/plans/2026-02-02-alpha.md",
        "superpowers/plans/../../spec/product.md",
        "",
    ] {
        assert_eq!(
            read(&p, "alpha", path).unwrap_err().code,
            "path_not_bound",
            "{path:?}"
        );
    }
    assert_eq!(
        read(&p, "nope", ALPHA_LOGICAL).unwrap_err().code,
        "feature_not_found"
    );
}

#[test]
fn write_updates_a_bound_artifact_with_the_expected_revision() {
    let p = project("ft-write");
    let before = plan_revision(&p, "alpha");
    let next = "# Alpha plan\r\n\r\n### Task 1: First\r\n- [x] one\r\n- [x] two\r\n";
    let data = write_at(&p, "alpha", ALPHA_LOGICAL, next, &before).unwrap();
    assert_eq!(std::fs::read(p.join(PLAN)).unwrap(), next.as_bytes());
    assert_eq!(data["v"], 1);
    assert_eq!(data["feature"], "alpha");
    assert_eq!(data["path"], ALPHA_LOGICAL);
    assert_eq!(data["store"], "repo");
    assert!(data.get("content").is_none());
    let after = plan_revision(&p, "alpha");
    assert_ne!(before, after);
    assert_eq!(data["revision"], after);
    assert_eq!(
        data["revision"],
        vibe_core::markers::hash_bytes(next.as_bytes())
    );
    // The new revision chains into the next write.
    write_at(&p, "alpha", ALPHA_LOGICAL, ALPHA_PLAN, &after).unwrap();
    assert_eq!(std::fs::read(p.join(PLAN)).unwrap(), ALPHA_PLAN.as_bytes());
    // A fallback artifact is writable under its own revision.
    let beta = plan_revision(&p, "beta");
    write_at(&p, "beta", "spec/features/beta/plan.md", "# Beta\n", &beta).unwrap();
    assert_eq!(
        std::fs::read(p.join(BETA_PLAN_PATH)).unwrap(),
        b"# Beta\n".to_vec()
    );
}

#[test]
fn write_with_a_stale_revision_is_refused() {
    let p = project("ft-write-stale");
    let seen = plan_revision(&p, "alpha");
    let hand = "# Alpha plan\n\nhand edit\n";
    common::write(&p, PLAN, hand);
    let err = write_at(&p, "alpha", ALPHA_LOGICAL, "# lost\n", &seen).unwrap_err();
    assert_eq!(err.code, "revision_changed");
    assert_eq!(std::fs::read(p.join(PLAN)).unwrap(), hand.as_bytes());
    // An edit to another bound file never gates this write (the revision is per file).
    common::write(
        &p,
        "docs/superpowers/specs/2026-01-15-alpha-design.md",
        "# Alpha design\n",
    );
    let fresh = plan_revision(&p, "alpha");
    write_at(&p, "alpha", ALPHA_LOGICAL, "# ok\n", &fresh).unwrap();
}

#[test]
fn write_refuses_creating_an_unbound_name() {
    let p = project("ft-write-create");
    let new = "docs/superpowers/plans/2026-02-01-gamma.md";
    let err = write_at(
        &p,
        "gamma",
        "superpowers/plans/2026-02-01-gamma.md",
        "# G\n",
        "0",
    )
    .unwrap_err();
    assert_eq!(err.code, "feature_not_found");
    assert!(!p.join(new).exists());
    // A known name does not create a new file either: only existing bound files write.
    let err = write_at(
        &p,
        "alpha",
        "superpowers/plans/2026-03-03-alpha.md",
        "# A\n",
        "0",
    )
    .unwrap_err();
    assert_eq!(err.code, "path_not_bound");
    assert!(
        !p.join("docs/superpowers/plans/2026-03-03-alpha.md")
            .exists()
    );
    let before = std::fs::read(p.join(PLAN)).unwrap();
    let err = write_at(&p, "alpha", "spec/product.md", "# P\n", "0").unwrap_err();
    assert_eq!(err.code, "path_not_bound");
    assert_eq!(std::fs::read(p.join(PLAN)).unwrap(), before);
}

#[test]
fn write_refuses_a_name_bound_under_another_name() {
    let p = project("ft-write-elsewhere");
    let beta = std::fs::read(p.join(BETA_PLAN_PATH)).unwrap();
    let err = write_at(
        &p,
        "alpha",
        "spec/features/beta/plan.md",
        "# renamed\n",
        &plan_revision(&p, "beta"),
    )
    .unwrap_err();
    assert_eq!(err.code, "feature_bound_elsewhere");
    assert!(
        err.message.contains("spec/features/beta/plan.md") && err.message.contains(ALPHA_LOGICAL),
        "{}",
        err.message
    );
    assert_eq!(std::fs::read(p.join(BETA_PLAN_PATH)).unwrap(), beta);
}

#[test]
fn write_that_leaves_two_backends_holding_one_name_is_refused_before_any_byte_is_written() {
    let p = project("ft-write-two-backends");
    std::fs::create_dir_all(p.join("openspec/changes/alpha")).unwrap();
    let revision = plan_revision_raw(&p);
    let err = write_at(&p, "alpha", ALPHA_LOGICAL, "# changed\n", &revision).unwrap_err();
    assert_eq!(err.code, "feature_ambiguous");
    assert_eq!(std::fs::read(p.join(PLAN)).unwrap(), ALPHA_PLAN.as_bytes());
    // An openspec-only name creates nothing either.
    std::fs::create_dir_all(p.join("openspec/changes/gamma")).unwrap();
    let err = write_at(
        &p,
        "gamma",
        "superpowers/plans/2026-02-01-gamma.md",
        "# G\n",
        "0",
    )
    .unwrap_err();
    assert_eq!(err.code, "openspec_unreadable");
    assert!(
        !p.join("docs/superpowers/plans/2026-02-01-gamma.md")
            .exists()
    );
}

/// The plan's hash without going through `status` (which refuses an ambiguous name).
fn plan_revision_raw(p: &Path) -> String {
    vibe_core::markers::hash_bytes(&std::fs::read(p.join(PLAN)).unwrap())
}
