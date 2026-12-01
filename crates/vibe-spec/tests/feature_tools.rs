#![allow(clippy::unwrap_used, clippy::expect_used)]
//! `spec_feature` ops over the typed API (spec-strategy-feature-tools/3+).
mod common;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};
use vibe_spec::{
    ChangeEvent, ChangeSink, ContextSelector, FeatureOp, FeatureOpRequest, FeatureRequest, Runtime,
    SpecApi, SpecError, SpecRequest, StrategyOp, StrategyOpRequest, WriteDocumentRequest,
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
fn status_of_a_name_keeps_the_legacy_fields() {
    let p = project("ft-status-legacy");
    for name in ["alpha", "beta"] {
        let old = api(&p)
            .execute(SpecRequest::Feature(FeatureRequest {
                selector: ContextSelector::default(),
                feature: name.to_owned(),
            }))
            .unwrap()
            .data;
        let new = status(&p, Some(name)).unwrap();
        for key in ["feature", "layer", "docs"] {
            assert_eq!(new[key], old[key], "{name} {key}");
        }
        assert!(new["docs"].as_array().is_some_and(|d| !d.is_empty()));
        assert_eq!(new["features"][0]["feature"], name);
    }
    // The listing form carries no single feature, so it carries none of the legacy fields.
    let listed = status(&p, None).unwrap();
    for key in ["feature", "layer", "docs"] {
        assert!(listed.get(key).is_none(), "{key}");
    }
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
fn task_on_a_duplicate_heading_is_task_ambiguous_and_leaves_the_file_alone() {
    let p = project("ft-task-duplicate-heading");
    let dup = "# Alpha plan\n\n### Task 1: First\n- [ ] one\n\n### Task 1: Again\n- [ ] two\n";
    common::write(&p, PLAN, dup);
    let err = task(&p, "alpha", "Task 1", Some(1), true).unwrap_err();
    assert_eq!(err.code, "task_ambiguous");
    assert_eq!(std::fs::read(p.join(PLAN)).unwrap(), dup.as_bytes());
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

/// Hash of a file as `read`/`write` compare it, without going through `status`.
fn hash_of(p: &Path, rel: &str) -> String {
    vibe_core::markers::hash_bytes(&std::fs::read(p.join(rel)).unwrap())
}

const AUTH_SP: &str = "docs/superpowers/plans/2026-02-01-auth.md";
const AUTH_SP_LOGICAL: &str = "superpowers/plans/2026-02-01-auth.md";
const AUTH_FB: &str = "docs/spec/features/auth/plan.md";
const AUTH_FB_LOGICAL: &str = "spec/features/auth/plan.md";

/// `auth` held by both layers (allowed: superpowers wins unless a layer is forced).
fn two_layer_project(name: &str) -> vibe_core::testscratch::Scratch {
    let p = project(name);
    common::write(&p, AUTH_SP, "# Auth sp\n\n### Task 1: A\n- [ ] a\n");
    common::write(&p, AUTH_FB, "# Auth fb\n\n### auth/1 - A\n- [ ] a\n");
    p
}

/// Read and write of `path` are refused with `code` and every file keeps its bytes.
fn assert_read_write_refused(p: &Path, feature: &str, path: &str, rel: &str, code: &str) {
    let before = std::fs::read(p.join(rel)).unwrap();
    assert_eq!(
        read(p, feature, path).unwrap_err().code,
        code,
        "read {path}"
    );
    let err = write_at(p, feature, path, "# lost\n", &hash_of(p, rel)).unwrap_err();
    assert_eq!(err.code, code, "write {path}");
    assert_eq!(std::fs::read(p.join(rel)).unwrap(), before, "{path}");
}

#[test]
fn read_and_write_act_only_on_the_forced_layers_files() {
    let p = two_layer_project("ft-forced-layer-files");
    common::write(&p, ".vibe/spec.json", "{\"featureLayer\": \"vibe\"}\n");
    // The fallback layer is selected: it is readable and writable, the other layer is not.
    let data = status(&p, Some("auth")).unwrap();
    assert_eq!(data["features"][0]["layer"], "fallback");
    assert_read_write_refused(&p, "auth", AUTH_SP_LOGICAL, AUTH_SP, "path_not_bound");
    read(&p, "auth", AUTH_FB_LOGICAL).unwrap();
    // And the reverse: with the superpowers layer selected, the fallback file is refused.
    common::write(
        &p,
        ".vibe/spec.json",
        "{\"featureLayer\": \"superpowers\"}\n",
    );
    assert_read_write_refused(&p, "auth", AUTH_FB_LOGICAL, AUTH_FB, "path_not_bound");
    read(&p, "auth", AUTH_SP_LOGICAL).unwrap();
}

#[test]
fn an_older_dated_plan_is_not_a_source_file_and_is_refused() {
    let p = project("ft-older-plan");
    let old = "docs/superpowers/plans/2026-01-01-alpha.md";
    common::write(&p, old, "# Alpha old\n");
    common::write(
        &p,
        "docs/superpowers/plans/2026-03-03-alpha.md",
        "# Alpha newest\n\n### Task 1: A\n- [ ] a\n",
    );
    let data = status(&p, Some("alpha")).unwrap();
    let source = data["features"][0]["source"].as_array().unwrap();
    assert!(
        source
            .iter()
            .all(|s| s["path"] != "superpowers/plans/2026-01-01-alpha.md"),
        "{source:?}"
    );
    assert_read_write_refused(
        &p,
        "alpha",
        "superpowers/plans/2026-01-01-alpha.md",
        old,
        "path_not_bound",
    );
    // The newest plan, the one `status` reports, still writes.
    let newest = "superpowers/plans/2026-03-03-alpha.md";
    let revision = hash_of(&p, "docs/superpowers/plans/2026-03-03-alpha.md");
    write_at(&p, "alpha", newest, "# Alpha newest 2\n", &revision).unwrap();
}

#[test]
fn a_name_held_by_both_layers_refuses_the_fallback_file() {
    let p = two_layer_project("ft-superpowers-wins");
    let data = status(&p, Some("auth")).unwrap();
    assert_eq!(data["features"][0]["layer"], "superpowers");
    assert_read_write_refused(&p, "auth", AUTH_FB_LOGICAL, AUTH_FB, "path_not_bound");
    // The winning layer's plan writes normally.
    let revision = hash_of(&p, AUTH_SP);
    write_at(&p, "auth", AUTH_SP_LOGICAL, "# Auth sp 2\n", &revision).unwrap();
}

#[test]
fn a_write_to_a_source_file_changes_the_digest_and_its_event_says_so() {
    let p = project("ft-event-from-to");
    let (api, sink) = recording_api(&p);
    let digest = || {
        status(&p, Some("alpha")).unwrap()["features"][0]["digest"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let write = |content: &str| {
        run_with(
            &api,
            FeatureOp::Write {
                feature: "alpha".into(),
                path: ALPHA_LOGICAL.into(),
                content: content.into(),
                expected_revision: plan_revision(&p, "alpha"),
            },
        )
        .unwrap()
    };
    let before = digest();
    // Identical bytes: a no-op write, from == to, digest unchanged.
    write(ALPHA_PLAN);
    assert_eq!(digest(), before);
    let first = events(&sink);
    assert_eq!(first.len(), 1);
    assert_eq!(first[0].from, first[0].to);
    // A real write moves the digest and the event reports the move.
    write("# Alpha plan\n\n### Task 1: First\n- [x] one\n- [x] two\n");
    let after = digest();
    assert_ne!(before, after);
    let all = events(&sink);
    assert_eq!(all.len(), 2);
    assert_eq!(all[1].from, before);
    assert_eq!(all[1].to, after);
    assert_ne!(all[1].from, all[1].to);
}

/// The plan's hash without going through `status` (which refuses an ambiguous name).
fn plan_revision_raw(p: &Path) -> String {
    vibe_core::markers::hash_bytes(&std::fs::read(p.join(PLAN)).unwrap())
}

// ── strategy ops and store auto-resolution (spec-strategy-feature-tools/6) ───

fn strategy_op(api: &SpecApi, op: StrategyOp) -> Result<Value, SpecError> {
    api.execute(SpecRequest::StrategyOp(StrategyOpRequest {
        selector: ContextSelector::default(),
        op,
    }))
    .map(|r| r.data)
}

fn strategy_read(api: &SpecApi, path: &str) -> Result<Value, SpecError> {
    strategy_op(api, StrategyOp::Read { path: path.into() })
}

fn strategy_write(
    api: &SpecApi,
    path: &str,
    content: &str,
    revision: &str,
) -> Result<Value, SpecError> {
    strategy_op(
        api,
        StrategyOp::Write {
            path: path.into(),
            content: content.into(),
            expected_revision: revision.into(),
        },
    )
}

/// The revision of a file that does not exist yet.
fn absent() -> String {
    vibe_core::markers::hash_bytes(b"")
}

/// A code repo (no `docs/spec`) registered as a global-first project.
fn global_fixture(name: &str) -> (vibe_core::testscratch::Scratch, std::path::PathBuf, SpecApi) {
    let owner = common::project(name);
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
    (owner, code, SpecApi::new(rt).unwrap())
}

/// Every file under `dir` with its bytes, for byte-identity checks.
fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, out);
            } else {
                let rel = path
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                out.insert(rel, std::fs::read(&path).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

#[test]
fn strategy_read_and_write_roundtrip_in_a_repo() {
    let p = project("ft-strategy-roundtrip");
    let api = api(&p);
    let read = strategy_read(&api, "spec/product.md").unwrap();
    assert_eq!(read["v"], 1);
    assert_eq!(read["store"], "repo");
    assert_eq!(read["anchor"], p.join("docs/spec").to_str().unwrap());
    assert!(read["branch"].is_null() || read["branch"].is_string());
    assert_eq!(read["path"], "spec/product.md");
    assert_eq!(read["content"], "# Product\n");
    let revision = read["revision"].as_str().unwrap().to_owned();
    assert_eq!(revision, vibe_core::markers::hash_bytes(b"# Product\n"));
    let written = strategy_write(
        &api,
        "spec/product.md",
        "# Product\n\nDirection.\n",
        &revision,
    )
    .unwrap();
    assert_eq!(written["store"], "repo");
    assert_eq!(written["path"], "spec/product.md");
    assert_eq!(
        written["revision"],
        vibe_core::markers::hash_bytes(b"# Product\n\nDirection.\n")
    );
    assert_eq!(
        std::fs::read(p.join("docs/spec/product.md")).unwrap(),
        b"# Product\n\nDirection.\n"
    );
    let again = strategy_read(&api, "spec/product.md").unwrap();
    assert_eq!(again["revision"], written["revision"]);
    // The stale revision is refused and the file keeps the new bytes.
    let err = strategy_write(&api, "spec/product.md", "# Lost\n", &revision).unwrap_err();
    assert_eq!(err.code, "revision_changed");
    assert_eq!(
        std::fs::read(p.join("docs/spec/product.md")).unwrap(),
        b"# Product\n\nDirection.\n"
    );
    // A missing file reads as `document_not_found` and creates with the empty revision.
    assert_eq!(
        strategy_read(&api, "spec/design.md").unwrap_err().code,
        "document_not_found"
    );
    let created = strategy_write(&api, "spec/design.md", "# Design\n", &absent()).unwrap();
    assert_eq!(created["path"], "spec/design.md");
    assert_eq!(
        std::fs::read(p.join("docs/spec/design.md")).unwrap(),
        b"# Design\n"
    );
}

#[test]
fn strategy_refuses_a_feature_path() {
    let p = project("ft-strategy-feature-path");
    let api = api(&p);
    let revision = plan_revision_raw(&p);
    for path in [
        ALPHA_LOGICAL,
        "superpowers/specs/2026-01-15-alpha-design.md",
        PLAN,
        "docs/spec/product.md",
        "product.md",
        "specs/product.md",
    ] {
        assert_eq!(
            strategy_read(&api, path).unwrap_err().code,
            "path_not_strategy",
            "read {path}"
        );
        assert_eq!(
            strategy_write(&api, path, "# x\n", &revision)
                .unwrap_err()
                .code,
            "path_not_strategy",
            "write {path}"
        );
    }
    assert_eq!(std::fs::read(p.join(PLAN)).unwrap(), ALPHA_PLAN.as_bytes());
    // A shape the document layer refuses stays refused under `spec/`.
    assert_eq!(
        strategy_read(&api, "spec/../superpowers/x.md")
            .unwrap_err()
            .code,
        "invalid_document"
    );
}

#[test]
fn strategy_check_reports_validation_and_drift() {
    let p = project("ft-strategy-check");
    let api = api(&p);
    let data = strategy_op(&api, StrategyOp::Check { strict: false }).unwrap();
    assert_eq!(data["v"], 1);
    assert_eq!(data["store"], "repo");
    assert_eq!(data["anchor"], p.join("docs/spec").to_str().unwrap());
    assert!(data["validation"].is_object(), "{data}");
    assert!(data["validation"]["errors"].is_array() || data["validation"]["errors"].is_number());
    assert_eq!(data["drift"]["v"], 1);
    assert_eq!(data["drift"]["root"], "spec");
    assert!(data["drift"]["findings"].is_array());
    // SpecOnly: code checks are reported as skipped, never run.
    assert_eq!(
        data["drift"]["diagnostics"][0]["code"],
        "code_checks_skipped"
    );
    let strict = strategy_op(&api, StrategyOp::Check { strict: true }).unwrap();
    assert_eq!(strict["validation"]["strict"], true, "{strict}");
    assert_eq!(data["validation"]["strict"], false, "{data}");
    // `check` writes nothing.
    assert_eq!(std::fs::read(p.join(PLAN)).unwrap(), ALPHA_PLAN.as_bytes());
}

#[test]
fn without_a_repo_spec_a_matching_global_project_is_used_and_says_global() {
    let (owner, code, api) = global_fixture("ft-strategy-global");
    assert!(!code.join("docs/spec").exists());
    // `project init` seeded the hub; edit it through the strategy op.
    let seeded = strategy_read(&api, "spec/product.md").unwrap();
    assert_eq!(seeded["store"], "global");
    let created = strategy_write(
        &api,
        "spec/product.md",
        "# Global product\n",
        seeded["revision"].as_str().unwrap(),
    )
    .unwrap();
    assert_eq!(created["store"], "global");
    assert!(
        created["branch"].as_str().unwrap().ends_with("main"),
        "{created}"
    );
    let anchor = created["anchor"].as_str().unwrap().to_owned();
    assert!(
        Path::new(&anchor).starts_with(owner.join("store")),
        "anchor {anchor} is not in the global store"
    );
    let read = strategy_read(&api, "spec/product.md").unwrap();
    assert_eq!(read["store"], "global");
    assert_eq!(read["anchor"], anchor);
    assert_eq!(read["content"], "# Global product\n");
    assert_eq!(read["revision"], created["revision"]);
    // The repo never grew a spec of its own.
    assert!(!code.join("docs").exists(), "{:?}", tree(&code).keys());
    let check = strategy_op(&api, StrategyOp::Check { strict: false }).unwrap();
    assert_eq!(check["store"], "global");
    // The feature ops land in the same store.
    let listed = api
        .execute(SpecRequest::FeatureOp(FeatureOpRequest {
            selector: ContextSelector::default(),
            op: FeatureOp::Status { feature: None },
        }))
        .unwrap()
        .data;
    assert_eq!(listed["store"], "global");
    assert_eq!(listed["anchor"], anchor);
}

#[test]
fn without_either_store_it_is_no_spec_root() {
    let p = common::project("ft-strategy-no-root");
    let api = api(&p);
    assert_eq!(
        strategy_read(&api, "spec/product.md").unwrap_err().code,
        "no_spec_root"
    );
    assert_eq!(
        strategy_write(&api, "spec/product.md", "# x\n", &absent())
            .unwrap_err()
            .code,
        "no_spec_root"
    );
    assert_eq!(
        strategy_op(&api, StrategyOp::Check { strict: false })
            .unwrap_err()
            .code,
        "no_spec_root"
    );
    let status = api
        .execute(SpecRequest::FeatureOp(FeatureOpRequest {
            selector: ContextSelector::default(),
            op: FeatureOp::Status { feature: None },
        }))
        .unwrap_err();
    assert_eq!(status.code, "no_spec_root");
    // Never a guess: nothing was created.
    assert!(!p.join("docs").exists());
}

#[test]
fn a_refused_write_never_falls_through_to_the_other_store() {
    // Repo store: a repo with `docs/spec/` beside a registered global project
    // for another code repo. A stale write to the repo is refused and the
    // global store stays byte-identical.
    let (owner, _code, _global_api) = global_fixture("ft-strategy-fallthrough");
    let repo = owner.join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    common::write(&repo, "docs/spec/product.md", "# Repo product\n");
    let store = owner.join("store");
    let global_before = tree(&store);
    assert!(!global_before.is_empty());
    let repo_api = SpecApi::new(runtime(&repo, &store)).unwrap();
    let read = strategy_read(&repo_api, "spec/product.md").unwrap();
    assert_eq!(read["store"], "repo");
    let err = strategy_write(&repo_api, "spec/product.md", "# Lost\n", &absent()).unwrap_err();
    assert_eq!(err.code, "revision_changed");
    assert_eq!(tree(&store), global_before);
    assert_eq!(
        std::fs::read(repo.join("docs/spec/product.md")).unwrap(),
        b"# Repo product\n"
    );

    // Global store: the project mode outranks a `docs/spec/` the code repo also
    // holds, and a refused write there leaves that repo spec byte-identical.
    let (owner, code, api) = global_fixture("ft-strategy-fallthrough-global");
    common::write(&code, "docs/spec/product.md", "# Repo product\n");
    let repo_before = tree(&code.join("docs"));
    let seeded = strategy_read(&api, "spec/product.md").unwrap();
    assert_eq!(seeded["store"], "global");
    assert_ne!(
        seeded["content"], "# Repo product\n",
        "the repo spec is not consulted"
    );
    let seeded_revision = seeded["revision"].as_str().unwrap().to_owned();
    let created = strategy_write(&api, "spec/product.md", "# Global\n", &seeded_revision).unwrap();
    assert_eq!(created["store"], "global");
    let global_before = tree(&owner.join("store"));
    let err = strategy_write(&api, "spec/product.md", "# Lost\n", &seeded_revision).unwrap_err();
    assert_eq!(err.code, "revision_changed");
    assert_eq!(tree(&owner.join("store")), global_before);
    assert_eq!(tree(&code.join("docs")), repo_before);
}

#[test]
fn legacy_read_and_write_resolve_the_same_store() {
    let legacy_read = |api: &SpecApi, path: &str| {
        api.execute(SpecRequest::ReadDocument {
            selector: ContextSelector::default(),
            path: path.into(),
        })
    };
    let legacy_write = |api: &SpecApi, path: &str, content: &str, revision: String| {
        api.execute(SpecRequest::WriteDocument(WriteDocumentRequest {
            selector: ContextSelector::default(),
            path: path.into(),
            content: content.into(),
            expected_revision: revision,
        }))
    };

    // Repo-first.
    let p = project("ft-legacy-same-store-repo");
    let api_repo = api(&p);
    let seen = strategy_read(&api_repo, "spec/product.md").unwrap();
    let legacy = legacy_read(&api_repo, "spec/product.md").unwrap();
    assert_eq!(legacy.data["content"], seen["content"]);
    assert_eq!(legacy.data["revision"], seen["revision"]);
    assert_eq!(
        legacy.context.as_ref().unwrap().spec_root.to_str().unwrap(),
        seen["anchor"].as_str().unwrap()
    );
    let token = api_repo
        .resolve_context(&ContextSelector::default())
        .unwrap()
        .revision_token;
    legacy_write(&api_repo, "spec/tech.md", "# Tech\n", token).unwrap();
    assert_eq!(
        strategy_read(&api_repo, "spec/tech.md").unwrap()["content"],
        "# Tech\n"
    );
    assert_eq!(
        std::fs::read(p.join("docs/spec/tech.md")).unwrap(),
        b"# Tech\n"
    );

    // Global-first: the legacy ops and the strategy ops share one store.
    let (owner, code, api_global) = global_fixture("ft-legacy-same-store-global");
    let token = api_global
        .resolve_context(&ContextSelector::default())
        .unwrap()
        .revision_token;
    let wrote = legacy_write(&api_global, "spec/tech.md", "# Global tech\n", token).unwrap();
    let context = wrote.context.unwrap();
    assert_eq!(context.mode, vibe_spec::StorageMode::GlobalFirst);
    let seen = strategy_read(&api_global, "spec/tech.md").unwrap();
    assert_eq!(seen["store"], "global");
    assert_eq!(seen["content"], "# Global tech\n");
    assert_eq!(
        context.spec_root.to_str().unwrap(),
        seen["anchor"].as_str().unwrap()
    );
    assert!(context.spec_root.starts_with(owner.join("store")));
    let legacy = legacy_read(&api_global, "spec/tech.md").unwrap();
    assert_eq!(legacy.data["revision"], seen["revision"]);
    assert!(!code.join("docs").exists());

    // Neither store: the legacy ops fail the same way the new ops do.
    let bare = common::project("ft-legacy-same-store-none");
    let api_none = api(&bare);
    assert_eq!(
        legacy_read(&api_none, "spec/product.md").unwrap_err().code,
        "no_spec_root"
    );
    assert_eq!(
        legacy_write(&api_none, "spec/product.md", "# x\n", "0".into())
            .unwrap_err()
            .code,
        "no_spec_root"
    );
}

#[test]
fn status_in_a_global_store_says_global() {
    let (owner, _code, api) = global_fixture("ft-status-global");
    let token = api
        .resolve_context(&ContextSelector::default())
        .unwrap()
        .revision_token;
    api.execute(SpecRequest::WriteDocument(WriteDocumentRequest {
        selector: ContextSelector::default(),
        path: ALPHA_LOGICAL.into(),
        content: ALPHA_PLAN.into(),
        expected_revision: token,
    }))
    .unwrap();
    let data = api
        .execute(SpecRequest::FeatureOp(FeatureOpRequest {
            selector: ContextSelector::default(),
            op: FeatureOp::Status { feature: None },
        }))
        .unwrap()
        .data;
    assert_eq!(data["store"], "global");
    assert!(
        Path::new(data["anchor"].as_str().unwrap()).starts_with(owner.join("store")),
        "{data}"
    );
    assert!(data["branch"].as_str().unwrap().ends_with("main"), "{data}");
    let alpha = entry(&data, "alpha");
    assert_eq!(alpha["layer"], "superpowers");
    assert_eq!(
        (alpha["done"].as_u64(), alpha["total"].as_u64()),
        (Some(1), Some(2))
    );
}

#[test]
fn a_forced_layer_lists_a_name_of_the_other_layer_as_layer_empty() {
    let p = project("ft-status-forced-layer");
    common::write(&p, ".vibe/spec.json", "{\"featureLayer\": \"vibe\"}\n");
    let data = status(&p, None).unwrap();
    let alpha = entry(&data, "alpha");
    assert_eq!(alpha["error"], "layer_empty", "{alpha}");
    assert_eq!(alpha.as_object().unwrap().len(), 2, "{alpha}");
    let beta = entry(&data, "beta");
    assert_eq!(beta["layer"], "fallback");
    assert!(beta.get("error").is_none());
    // A named lookup of the other layer's feature is the same refusal.
    assert_eq!(status(&p, Some("alpha")).unwrap_err().code, "layer_empty");
}

#[test]
fn an_explicit_project_selection_outranks_the_repo_spec() {
    let (owner, _code, global_api) = global_fixture("ft-strategy-explicit");
    let project = global_api
        .resolve_context(&ContextSelector::default())
        .unwrap()
        .project_id
        .unwrap();
    // A different, unregistered repo with its own `docs/spec/`.
    let repo = owner.join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    common::write(&repo, "docs/spec/product.md", "# Repo product\n");
    let api = SpecApi::new(runtime(&repo, &owner.join("store"))).unwrap();
    let implicit = strategy_read(&api, "spec/product.md").unwrap();
    assert_eq!(implicit["store"], "repo");
    let explicit = api
        .execute(SpecRequest::StrategyOp(StrategyOpRequest {
            selector: ContextSelector {
                project: Some(project),
                ..ContextSelector::default()
            },
            op: StrategyOp::Read {
                path: "spec/product.md".into(),
            },
        }))
        .unwrap()
        .data;
    assert_eq!(explicit["store"], "global");
    assert_ne!(explicit["content"], "# Repo product\n");
}

#[test]
fn strategy_refuses_a_feature_fallback_path() {
    let p = project("ft-strategy-fallback-path");
    let api = api(&p);
    let beta = std::fs::read(p.join(BETA_PLAN_PATH)).unwrap();
    let revision = vibe_core::markers::hash_bytes(&beta);
    for path in [
        "spec/features/beta/plan.md",
        "spec/features/beta/product.md",
        "spec/features/new/tech.md",
        "spec/features/notes.md",
    ] {
        assert_eq!(
            strategy_read(&api, path).unwrap_err().code,
            "path_not_strategy",
            "read {path}"
        );
        assert_eq!(
            strategy_write(&api, path, "# x\n", &revision)
                .unwrap_err()
                .code,
            "path_not_strategy",
            "write {path}"
        );
    }
    assert_eq!(std::fs::read(p.join(BETA_PLAN_PATH)).unwrap(), beta);
    assert!(!p.join("docs/spec/features/new").exists());
    assert!(!p.join("docs/spec/features/notes.md").exists());
    // Every other `spec/...` path still works, the archive and lookalike names included.
    for path in [
        "spec/archive/old.md",
        "spec/features.md",
        "spec/featuresx/a.md",
        "spec/areas/features/a.md",
    ] {
        let created = strategy_write(&api, path, "# ok\n", &absent()).unwrap();
        assert_eq!(created["path"], path);
        assert_eq!(strategy_read(&api, path).unwrap()["content"], "# ok\n");
    }
}

#[test]
fn strategy_write_creates_a_missing_file_only_with_the_empty_revision() {
    let p = project("ft-strategy-create");
    let api = api(&p);
    let stale = vibe_core::markers::hash_bytes(b"something else");
    assert_eq!(
        strategy_write(&api, "spec/design.md", "# D\n", &stale)
            .unwrap_err()
            .code,
        "revision_changed"
    );
    assert!(!p.join("docs/spec/design.md").exists());
    let created = strategy_write(&api, "spec/design.md", "# D\n", &absent()).unwrap();
    assert_eq!(
        created["revision"],
        vibe_core::markers::hash_bytes(b"# D\n")
    );
    assert_eq!(
        std::fs::read(p.join("docs/spec/design.md")).unwrap(),
        b"# D\n"
    );
    // The empty revision no longer matches once the file exists.
    assert_eq!(
        strategy_write(&api, "spec/design.md", "# E\n", &absent())
            .unwrap_err()
            .code,
        "revision_changed"
    );
}

fn dir_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn strategy_refuses_a_case_variant_of_an_existing_path() {
    let p = project("ft-strategy-case-variant");
    let api = api(&p);
    let before = std::fs::read(p.join("docs/spec/product.md")).unwrap();
    let names = dir_names(&p.join("docs/spec"));
    // The empty-file revision would pass the stale check if the lookup missed the file.
    let err = strategy_write(&api, "spec/Product.md", "# Overwritten\n", &absent()).unwrap_err();
    assert_eq!(err.code, "path_case_collision", "{err}");
    assert_eq!(
        std::fs::read(p.join("docs/spec/product.md")).unwrap(),
        before
    );
    assert_eq!(
        dir_names(&p.join("docs/spec")),
        names,
        "no variant file was created"
    );
    // The exact spelling keeps working, and so does the same spelling under a new name.
    let revision = vibe_core::markers::hash_bytes(&before);
    strategy_write(&api, "spec/product.md", "# Product\n\nEdited.\n", &revision).unwrap();
    strategy_write(&api, "spec/Brand-new.md", "# New\n", &absent()).unwrap();
    // Feature writes keep their own refusal for a case variant.
    let beta = std::fs::read(p.join(BETA_PLAN_PATH)).unwrap();
    let err = write_at(&p, "beta", "spec/features/beta/Plan.md", "# x\n", &absent()).unwrap_err();
    assert_eq!(err.code, "path_not_bound");
    assert_eq!(std::fs::read(p.join(BETA_PLAN_PATH)).unwrap(), beta);
}

#[test]
fn strategy_refuses_a_case_variant_feature_path() {
    let p = project("ft-strategy-case-variant-feature");
    let api = api(&p);
    let beta = std::fs::read(p.join(BETA_PLAN_PATH)).unwrap();
    let revision = vibe_core::markers::hash_bytes(&beta);
    for path in [
        "spec/Features/beta/plan.md",
        "spec/FEATURES/beta/plan.md",
        "spec/features/Beta/plan.md",
    ] {
        assert_eq!(
            strategy_read(&api, path).unwrap_err().code,
            "path_not_strategy",
            "read {path}"
        );
        for rev in [&revision, &absent()] {
            assert_eq!(
                strategy_write(&api, path, "# x\n", rev).unwrap_err().code,
                "path_not_strategy",
                "write {path}"
            );
        }
    }
    assert_eq!(std::fs::read(p.join(BETA_PLAN_PATH)).unwrap(), beta);
    assert_eq!(dir_names(&p.join("docs/spec/features")), ["beta"]);
}

fn check(p: &Path, feature: &str) -> Result<Value, SpecError> {
    api(p)
        .execute(SpecRequest::FeatureOp(FeatureOpRequest {
            selector: ContextSelector::default(),
            op: FeatureOp::Check {
                feature: feature.to_owned(),
            },
        }))
        .map(|r| r.data)
}

#[test]
fn check_reports_drift_for_a_feature_missing_from_the_sequence() {
    let p = project("ft-check-drift");
    common::write(&p, "docs/spec/plan.md", "# Plan\n\nNo rows yet.\n");
    let data = check(&p, "beta").unwrap();
    assert_eq!(data["v"], 1);
    assert_eq!(data["feature"], "beta");
    assert_eq!(data["store"], "repo");
    let drift = &data["strategy"]["drift"];
    assert!(drift["errors"].as_u64().unwrap() >= 1, "{drift}");
    assert!(
        drift["features"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["name"] == "beta"),
        "{drift}"
    );
    // Control: a root plan row for the feature clears the error.
    common::write(
        &p,
        "docs/spec/plan.md",
        "# Plan\n\n| beta | scope | IN PROGRESS |\n",
    );
    let clean = check(&p, "beta").unwrap();
    assert_eq!(clean["strategy"]["drift"]["errors"], 0, "{clean}");
}

#[test]
fn check_without_code_has_null_trace() {
    // A global-first project whose code checkout is gone: spec only.
    let (owner, code, api) = global_fixture("ft-check-null-trace");
    let ctx = api
        .execute(SpecRequest::Context(ContextSelector::default()))
        .unwrap()
        .data;
    let id = ctx["project_id"].as_str().unwrap().to_owned();
    let artifacts = ctx["artifact_root"].as_str().unwrap().to_owned();
    common::write(
        Path::new(&artifacts),
        "plans/2026-01-15-alpha.md",
        ALPHA_PLAN,
    );
    std::fs::remove_dir_all(&code).unwrap();
    let outside = SpecApi::new(runtime(&owner, &owner.join("store"))).unwrap();
    let data = outside
        .execute(SpecRequest::FeatureOp(FeatureOpRequest {
            selector: ContextSelector {
                project: Some(id.parse().unwrap()),
                branch: Some("main".into()),
                ..Default::default()
            },
            op: FeatureOp::Check {
                feature: "alpha".into(),
            },
        }))
        .unwrap()
        .data;
    assert_eq!(data["store"], "global");
    assert_eq!(data["feature"], "alpha");
    assert!(data["strategy"]["drift"].is_object(), "{data}");
    assert!(data["strategy"]["trace"].is_null(), "{data}");
}

#[test]
fn check_with_code_runs_trace() {
    let p = project("ft-check-trace");
    let data = check(&p, "alpha").unwrap();
    let trace = &data["strategy"]["trace"];
    assert!(trace["units"].is_number(), "{data}");
    assert!(trace["uncited"].is_array(), "{data}");
}

#[test]
fn check_with_only_superpowers_plans_has_null_trace() {
    // A real git checkout whose spec holds one superpowers plan and no `<f>/<n>` units.
    let p = vibe_core::testscratch::scratch("vibe-spec-test", "ft-check-no-units");
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .current_dir(&p)
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    git(&["init", "-b", "main"]);
    common::write(&p, "docs/spec/product.md", "# Product\n");
    common::write(&p, PLAN, ALPHA_PLAN);
    let data = check(&p, "alpha").unwrap();
    assert_eq!(data["feature"], "alpha");
    assert!(data["strategy"]["trace"].is_null(), "{data}");
    assert_eq!(data["strategy"]["trace_note"], "no_units");
    assert!(data["strategy"]["drift"].is_object(), "{data}");
}

#[test]
fn check_of_an_ambiguous_name_is_refused() {
    let p = project("ft-check-ambiguous");
    std::fs::create_dir_all(p.join("openspec/changes/alpha")).unwrap();
    assert_eq!(check(&p, "alpha").unwrap_err().code, "feature_ambiguous");
    let q = project("ft-check-openspec");
    std::fs::create_dir_all(q.join("openspec/changes/gamma")).unwrap();
    assert_eq!(check(&q, "gamma").unwrap_err().code, "openspec_unreadable");
    assert_eq!(check(&q, "nope").unwrap_err().code, "feature_not_found");
}

/// Context revision token, as `spec_promote` takes it.
fn token(p: &Path) -> String {
    api(p)
        .resolve_context(&ContextSelector::default())
        .unwrap()
        .revision_token
}

fn close_at(p: &Path, feature: &str, confirm: bool, token: &str) -> Result<Value, SpecError> {
    feature_op(
        p,
        FeatureOp::Close {
            feature: feature.into(),
            confirm,
            expected_revision: token.into(),
        },
    )
}

fn close(p: &Path, feature: &str, confirm: bool) -> Result<Value, SpecError> {
    close_at(p, feature, confirm, &token(p))
}

/// A repo-first project on a feature branch whose durable spec changed since
/// the branch base and validates clean, so `promote --done` is allowed. Two
/// superpowers features: `alpha` (the one to close) and `gamma`.
fn closable(name: &str) -> vibe_core::testscratch::Scratch {
    let date = "2026-01-01T00:00:00Z";
    let hub =
        |body: &str| format!("---\ntype: hub\nupdated: 2026-01-15\n---\n\n# Product\n\n{body}\n");
    let p = vibe_core::testscratch::scratch("vibe-spec-test", name);
    common::write(&p, "docs/spec/product.md", &hub("Plain text."));
    common::write(&p, PLAN, ALPHA_PLAN);
    common::write(
        &p,
        "docs/superpowers/plans/2026-01-16-gamma.md",
        "# Gamma plan\n\n### Task 1\n- [ ] a\n",
    );
    common::git(&p, date, &["init", "-q", "-b", "main"]);
    common::git(&p, date, &["add", "-A"]);
    common::git(&p, date, &["commit", "-q", "-m", "base"]);
    common::git(&p, date, &["checkout", "-q", "-b", "feat"]);
    common::write(&p, "docs/spec/product.md", &hub("Promoted fact."));
    p
}

#[test]
fn close_without_confirm_is_refused_and_removes_nothing() {
    let p = closable("ft-close-noconfirm");
    let before = tree(&p.join("docs"));
    assert_eq!(
        close(&p, "alpha", false).unwrap_err().code,
        "confirm_required"
    );
    // The refusal precedes every lookup: an unknown name is also confirm_required.
    assert_eq!(
        close(&p, "nope", false).unwrap_err().code,
        "confirm_required"
    );
    assert_eq!(tree(&p.join("docs")), before);
}

#[test]
fn close_promotes_then_removes_the_feature_layer() {
    let p = closable("ft-close-ok");
    common::write(
        &p,
        "docs/superpowers/specs/2026-01-02-alpha-design.md",
        "# Alpha design\n",
    );
    let data = close(&p, "alpha", true).unwrap();
    assert_eq!(data["v"], 1);
    assert_eq!(data["feature"], "alpha");
    assert_eq!(data["store"], "repo");
    let mut removed: Vec<&str> = data["removed"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    removed.sort_unstable();
    assert_eq!(
        removed,
        [
            "superpowers/plans/2026-01-15-alpha.md",
            "superpowers/specs/2026-01-02-alpha-design.md",
        ]
    );
    assert!(!p.join(PLAN).exists());
    assert!(
        !p.join("docs/superpowers/specs/2026-01-02-alpha-design.md")
            .exists()
    );
    // Only the closed feature goes; the durable fact and the other feature stay.
    assert!(
        p.join("docs/superpowers/plans/2026-01-16-gamma.md")
            .is_file()
    );
    assert!(
        std::fs::read_to_string(p.join("docs/spec/product.md"))
            .unwrap()
            .contains("Promoted fact.")
    );
}

#[test]
fn closing_twice_is_refused_the_second_time() {
    let p = closable("ft-close-twice");
    close(&p, "alpha", true).unwrap();
    let after = tree(&p.join("docs"));
    let err = close(&p, "alpha", true).unwrap_err();
    assert_eq!(err.code, "feature_not_found");
    assert_eq!(tree(&p.join("docs")), after);
}

#[test]
fn close_refuses_when_both_backends_hold_the_name() {
    let p = closable("ft-close-ambiguous");
    std::fs::create_dir_all(p.join("openspec/changes/alpha")).unwrap();
    let before = tree(&p.join("docs"));
    assert_eq!(
        close(&p, "alpha", true).unwrap_err().code,
        "feature_ambiguous"
    );
    assert_eq!(tree(&p.join("docs")), before);
}

#[test]
fn close_of_an_openspec_name_is_openspec_unreadable() {
    let p = closable("ft-close-openspec");
    std::fs::create_dir_all(p.join("openspec/changes/omega")).unwrap();
    assert_eq!(
        close(&p, "omega", true).unwrap_err().code,
        "openspec_unreadable"
    );
    assert!(p.join("openspec/changes/omega").is_dir());
}

/// Records every event it is handed.
#[derive(Default)]
struct Recorder(Mutex<Vec<ChangeEvent>>);
impl ChangeSink for Recorder {
    fn emit(&self, event: &ChangeEvent) {
        self.0.lock().unwrap().push(event.clone());
    }
}

fn recording_api(p: &Path) -> (SpecApi, Arc<Recorder>) {
    let sink = Arc::new(Recorder::default());
    (api(p).with_change_sink(sink.clone()), sink)
}

fn run_with(api: &SpecApi, op: FeatureOp) -> Result<Value, SpecError> {
    api.execute(SpecRequest::FeatureOp(FeatureOpRequest {
        selector: ContextSelector::default(),
        op,
    }))
    .map(|r| r.data)
}

fn events(sink: &Recorder) -> Vec<ChangeEvent> {
    sink.0.lock().unwrap().clone()
}

#[test]
fn a_tick_emits_one_event() {
    let p = project("ft-sink-tick");
    let (api, sink) = recording_api(&p);
    let data = run_with(
        &api,
        FeatureOp::Task {
            feature: "alpha".into(),
            id: "Task 1".into(),
            step: Some(2),
            done: true,
            expected_revision: plan_revision(&p, "alpha"),
        },
    )
    .unwrap();
    assert_eq!(data["status"], "done");
    assert_eq!(
        events(&sink),
        vec![ChangeEvent {
            feature: "alpha".into(),
            id: Some("Task 1".into()),
            from: "in-progress".into(),
            to: "done".into(),
            digest: data["digest"].as_str().unwrap().into(),
        }]
    );
}

#[test]
fn a_refused_tick_emits_none() {
    let p = project("ft-sink-refused");
    let (api, sink) = recording_api(&p);
    let tick = |id: &str, step: usize, revision: String| {
        run_with(
            &api,
            FeatureOp::Task {
                feature: "alpha".into(),
                id: id.into(),
                step: Some(step),
                done: true,
                expected_revision: revision,
            },
        )
    };
    assert_eq!(
        tick("Task 1", 2, "0".into()).unwrap_err().code,
        "revision_changed"
    );
    assert_eq!(
        tick("Task 9", 1, plan_revision(&p, "alpha"))
            .unwrap_err()
            .code,
        "task_not_found"
    );
    assert_eq!(
        tick("Task 1", 1, plan_revision(&p, "alpha"))
            .unwrap_err()
            .code,
        "already_set"
    );
    assert!(events(&sink).is_empty());
}

#[test]
fn a_feature_write_emits_one_event_without_an_id() {
    let p = project("ft-sink-write");
    let (api, sink) = recording_api(&p);
    let before = status(&p, Some("alpha")).unwrap()["features"][0]["digest"]
        .as_str()
        .unwrap()
        .to_owned();
    let data = run_with(
        &api,
        FeatureOp::Write {
            feature: "alpha".into(),
            path: ALPHA_LOGICAL.into(),
            content: "# Alpha plan\n\n### Task 1: First\n- [x] one\n- [x] two\n".into(),
            expected_revision: plan_revision(&p, "alpha"),
        },
    )
    .unwrap();
    let after = status(&p, Some("alpha")).unwrap()["features"][0]["digest"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_ne!(before, after);
    assert_eq!(data["revision"], plan_revision(&p, "alpha"));
    assert_eq!(
        events(&sink),
        vec![ChangeEvent {
            feature: "alpha".into(),
            id: None,
            from: before,
            to: after.clone(),
            digest: after,
        }]
    );
    // A refused write and a strategy write emit nothing more.
    let err = run_with(
        &api,
        FeatureOp::Write {
            feature: "alpha".into(),
            path: ALPHA_LOGICAL.into(),
            content: "x".into(),
            expected_revision: "0".into(),
        },
    )
    .unwrap_err();
    assert_eq!(err.code, "revision_changed");
    let product = vibe_core::markers::hash_bytes(b"# Product\n");
    api.execute(SpecRequest::StrategyOp(StrategyOpRequest {
        selector: ContextSelector::default(),
        op: StrategyOp::Write {
            path: "spec/product.md".into(),
            content: "# Product 2\n".into(),
            expected_revision: product,
        },
    }))
    .unwrap();
    assert_eq!(events(&sink).len(), 1);
}

// ---- CLI surface: `vibe-spec strategy|feature <op>` (process level) ----

fn cli(cwd: &Path, args: &[&str]) -> common::Out {
    let store = cwd.join("store");
    common::spec(cwd, args, &[("VIBE_STORE", store.to_str().unwrap())])
}

fn cli_in(cwd: &Path, store: &Path, args: &[&str]) -> common::Out {
    common::spec(cwd, args, &[("VIBE_STORE", store.to_str().unwrap())])
}

fn json_of(out: &common::Out) -> Value {
    assert_eq!(out.code, 0, "stderr: {}", out.stderr);
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| panic!("{e}: {}", out.text()))
}

#[test]
fn feature_status_json_matches_the_typed_api() {
    let p = project("ft-cli-status-json");
    for name in [Some("alpha"), Some("beta"), None] {
        let mut args = vec!["feature", "status"];
        args.extend(name);
        args.push("--json");
        let out = cli(&p, &args);
        assert_eq!(json_of(&out), status(&p, name).unwrap(), "{name:?}");
    }
    // Human text is the default and is not JSON.
    let text = cli(&p, &["feature", "status", "alpha"]);
    assert_eq!(text.code, 0, "{}", text.stderr);
    let text = text.text();
    assert!(serde_json::from_str::<Value>(&text).is_err(), "{text}");
    assert!(text.contains("Task 1\tin-progress\tFirst"), "{text}");
    // The store the answer came from is stated, as in every other human text form.
    assert!(text.contains("\nstore\trepo\n"), "{text}");
}

#[test]
fn feature_task_ticks_and_prints_the_new_status() {
    let p = project("ft-cli-task");
    let revision = plan_revision(&p, "alpha");
    let out = cli(
        &p,
        &[
            "feature", "task", "alpha", "--id", "Task 1", "--step", "2", "--done", "--expect",
            &revision,
        ],
    );
    assert_eq!(out.code, 0, "{}", out.stderr);
    let text = out.text();
    assert!(text.contains("Task 1\tdone"), "{text}");
    assert_eq!(
        std::fs::read_to_string(p.join(PLAN)).unwrap(),
        ALPHA_PLAN.replace("- [ ] two", "- [x] two")
    );
    // The stale revision is refused with exit 1 and the file stays as it is.
    let stale = cli(
        &p,
        &[
            "feature", "task", "alpha", "--id", "Task 1", "--step", "2", "--undone", "--expect",
            &revision,
        ],
    );
    assert_eq!(stale.code, 1);
    assert!(
        stale.stderr.contains("revision_changed"),
        "{}",
        stale.stderr
    );
    // `--undone` with the fresh revision, as JSON.
    let fresh = plan_revision(&p, "alpha");
    let out = cli(
        &p,
        &[
            "feature", "task", "alpha", "--id", "Task 1", "--step", "2", "--undone", "--expect",
            &fresh, "--json",
        ],
    );
    let data = json_of(&out);
    assert_eq!(data["status"], "in-progress");
    assert_eq!(data["id"], "Task 1");
    assert_eq!(data["revision"], plan_revision(&p, "alpha"));
    assert_eq!(std::fs::read_to_string(p.join(PLAN)).unwrap(), ALPHA_PLAN);
}

#[test]
fn feature_write_and_read_roundtrip_with_content_file_and_stdin() {
    let p = project("ft-cli-write");
    let read = cli(&p, &["feature", "read", "alpha", ALPHA_LOGICAL, "--json"]);
    let data = json_of(&read);
    assert_eq!(data["content"], ALPHA_PLAN);
    let revision = data["revision"].as_str().unwrap().to_owned();
    common::write(
        &p,
        "next.md",
        "# Alpha plan\n\n### Task 1: First\n- [ ] one\n",
    );
    let out = cli(
        &p,
        &[
            "feature",
            "write",
            "alpha",
            ALPHA_LOGICAL,
            "--expect",
            &revision,
            "--content-file",
            "next.md",
            "--json",
        ],
    );
    let wrote = json_of(&out);
    assert_eq!(wrote["path"], ALPHA_LOGICAL);
    assert_eq!(
        std::fs::read_to_string(p.join(PLAN)).unwrap(),
        "# Alpha plan\n\n### Task 1: First\n- [ ] one\n"
    );
    // Human `read` prints the document and nothing else on stdout.
    let human = cli(&p, &["feature", "read", "alpha", ALPHA_LOGICAL]);
    assert_eq!(human.code, 0, "{}", human.stderr);
    assert_eq!(
        human.text(),
        "# Alpha plan\n\n### Task 1: First\n- [ ] one\n"
    );
    // Stdin when no --content-file.
    let store = p.join("store");
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_vibe-spec"))
        .args(["strategy", "write", "spec/product.md", "--expect"])
        .arg(vibe_core::markers::hash_bytes(b"# Product\n"))
        .arg("--json")
        .current_dir(&p)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", &*p)
        .env("VIBE_STORE", &store)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut child.stdin.take().unwrap(), b"# From stdin\n").unwrap();
    let done = child.wait_with_output().unwrap();
    assert_eq!(
        done.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&done.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(p.join("docs/spec/product.md")).unwrap(),
        "# From stdin\n"
    );
}

#[test]
fn strategy_read_and_check_over_the_cli() {
    let p = project("ft-cli-strategy");
    let read = cli(&p, &["strategy", "read", "spec/product.md", "--json"]);
    let data = json_of(&read);
    assert_eq!(data["content"], "# Product\n");
    assert_eq!(data["store"], "repo");
    // Exit 1 exactly when validation or drift reports an error.
    for strict in [false, true] {
        let mut args = vec!["strategy", "check", "--json"];
        if strict {
            args.push("--strict");
        }
        let check = cli(&p, &args);
        let data: Value = serde_json::from_slice(&check.stdout).unwrap();
        assert_eq!(data["validation"]["strict"], strict, "{data}");
        assert!(data["drift"].is_object());
        let errors = data["validation"]["errors"].as_u64().unwrap()
            + data["drift"]["errors"].as_u64().unwrap();
        assert_eq!(check.code, i32::from(errors > 0), "{data}");
    }
    let human = cli(&p, &["strategy", "check"]);
    assert!(
        human.text().contains("validation\terrors="),
        "{}",
        human.text()
    );
}

#[test]
fn feature_check_over_the_cli() {
    let p = project("ft-cli-check");
    let out = cli(&p, &["feature", "check", "alpha", "--json"]);
    assert!(out.code == 0 || out.code == 1, "{}", out.stderr);
    let parsed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(parsed["feature"], "alpha");
    assert!(parsed["strategy"]["drift"].is_object());
    // A missing name is a refusal, not a pass.
    assert_eq!(cli(&p, &["feature", "check", "nope"]).code, 1);
}

#[test]
fn feature_close_without_confirm_exits_1() {
    let p = project("ft-cli-close");
    let out = cli(&p, &["feature", "close", "alpha", "--expect", "x"]);
    assert_eq!(out.code, 1);
    assert!(out.stderr.contains("confirm_required"), "{}", out.stderr);
    assert!(out.stdout.is_empty());
    assert!(p.join(PLAN).exists());
}

#[test]
fn a_feature_named_task_is_reachable_with_status_name_argument() {
    let p = project("ft-cli-op-names");
    for word in ["status", "task", "check", "close", "read", "write"] {
        let path = format!("docs/superpowers/plans/2026-02-01-{word}.md");
        common::write(&p, &path, "# P\n\n### Task 1: One\n- [ ] a\n");
        let out = cli(&p, &["feature", "status", word, "--json"]);
        let data = json_of(&out);
        assert_eq!(data["feature"], word);
        assert_eq!(data["rows"][0]["id"], "Task 1", "{word}");
        let revision = plan_revision(&p, word);
        let tick = cli(
            &p,
            &[
                "feature", "task", word, "--id", "Task 1", "--step", "1", "--done", "--expect",
                &revision, "--json",
            ],
        );
        assert_eq!(json_of(&tick)["status"], "done", "{word}");
        let read = cli(
            &p,
            &[
                "feature",
                "read",
                word,
                &format!("superpowers/plans/2026-02-01-{word}.md"),
            ],
        );
        assert_eq!(read.code, 0, "{word}: {}", read.stderr);
    }
}

#[test]
fn plan_feature_is_still_an_alias_of_feature_status() {
    let p = project("ft-cli-plan-alias");
    for name in ["alpha", "beta"] {
        let plan = json_of(&cli(&p, &["plan", "--feature", name, "--json"]));
        let named = json_of(&cli(&p, &["feature", "status", name, "--json"]));
        let strip = |rows: &Value| -> Vec<(String, String)> {
            rows.as_array()
                .unwrap()
                .iter()
                .map(|r| {
                    (
                        r["id"].as_str().unwrap().to_owned(),
                        r["status"].as_str().unwrap().to_owned(),
                    )
                })
                .collect()
        };
        assert_eq!(strip(&plan["rows"]), strip(&named["rows"]), "{name}");
    }
    // `plan` keeps its own output.
    let text = cli(&p, &["plan", "--feature", "alpha"]);
    assert_eq!(text.code, 0, "{}", text.stderr);
    assert!(text.text().contains("Task 1"), "{}", text.text());
}

/// What the three dispatch paths must agree on for one feature.
fn comparable(v: &Value) -> Value {
    serde_json::json!({
        "feature": v["feature"], "layer": v["layer"], "features": v["features"],
        "rows": v["rows"],
    })
}

fn git_project(name: &str, mode: &str) -> (vibe_core::testscratch::Scratch, std::path::PathBuf) {
    let owner = common::project(name);
    let code = owner.join("code");
    std::fs::create_dir(&code).unwrap();
    let date = "2026-01-01T00:00:00Z";
    common::git(&code, date, &["init", "-b", "main"]);
    common::git(&code, date, &["commit", "--allow-empty", "-m", "initial"]);
    let init = cli_in(
        &code,
        &owner.join("store"),
        &["project", "init", "--mode", mode],
    );
    assert_eq!(init.code, 0, "{}", init.stderr);
    (owner, code)
}

#[test]
fn each_dispatch_path_answers_feature_status_json_identically() {
    // 1. Plain repo: no registry at all.
    let plain = project("ft-cli-paths-plain");
    let plain_out = json_of(&cli(&plain, &["feature", "status", "alpha", "--json"]));
    assert_eq!(plain_out["store"], "repo");
    assert_eq!(plain_out["rows"][0]["id"], "Task 1");
    // 2. Repo with a registered repo-first project.
    let (owner, code) = git_project("ft-cli-paths-repo", "repo-first");
    common::write(&code, PLAN, ALPHA_PLAN);
    common::write(&code, "docs/spec/features/beta/plan.md", BETA_PLAN);
    let repo_out = json_of(&cli_in(
        &code,
        &owner.join("store"),
        &["feature", "status", "alpha", "--json"],
    ));
    assert_eq!(repo_out["store"], "repo");
    // 3. Managed global project.
    let (gowner, gcode) = git_project("ft-cli-paths-global", "global-first");
    let api = SpecApi::new(runtime(&gcode, &gowner.join("store"))).unwrap();
    let token = api
        .resolve_context(&ContextSelector::default())
        .unwrap()
        .revision_token;
    api.execute(SpecRequest::WriteDocument(WriteDocumentRequest {
        selector: ContextSelector::default(),
        path: ALPHA_LOGICAL.into(),
        content: ALPHA_PLAN.into(),
        expected_revision: token,
    }))
    .unwrap();
    let global_out = json_of(&cli_in(
        &gcode,
        &gowner.join("store"),
        &["feature", "status", "alpha", "--json"],
    ));
    assert_eq!(global_out["store"], "global");
    assert_eq!(comparable(&plain_out), comparable(&repo_out));
    assert_eq!(comparable(&plain_out), comparable(&global_out));
    // The strategy group reaches the same three paths.
    for (cwd, store, want) in [
        (&*plain, plain.join("store"), "repo"),
        (&*code, owner.join("store"), "repo"),
        (&*gcode, gowner.join("store"), "global"),
    ] {
        let out = json_of(&cli_in(
            cwd,
            &store,
            &["strategy", "read", "spec/product.md", "--json"],
        ));
        assert_eq!(out["store"], want);
    }
}

#[test]
fn no_spec_root_exits_3() {
    let bare = common::project("ft-cli-no-root");
    for args in [
        vec!["strategy", "read", "spec/product.md"],
        vec!["strategy", "check"],
        vec!["feature", "status"],
        vec!["feature", "status", "alpha", "--json"],
        vec!["feature", "check", "alpha"],
    ] {
        let out = cli(&bare, &args);
        assert_eq!(out.code, 3, "{args:?}: {}", out.stderr);
        assert!(
            out.stderr.contains("no_spec_root"),
            "{args:?}: {}",
            out.stderr
        );
        assert!(out.stdout.is_empty(), "{args:?}");
    }
}

#[test]
fn a_missing_global_spec_root_exits_3_too() {
    let (owner, code) = git_project("ft-cli-root-unavailable", "global-first");
    let store = owner.join("store");
    let ctx = json_of(&cli_in(&code, &store, &["context"]));
    let anchor = std::path::PathBuf::from(ctx["spec_root"].as_str().unwrap_or_else(|| {
        panic!("no spec_root in {ctx}");
    }));
    std::fs::remove_dir_all(&anchor).unwrap();
    for args in [
        vec!["strategy", "read", "spec/product.md"],
        vec!["feature", "status"],
    ] {
        let out = cli_in(&code, &store, &args);
        assert_eq!(out.code, 3, "{args:?}: {}", out.stderr);
        assert!(
            out.stderr.contains("spec_root_unavailable"),
            "{args:?}: {}",
            out.stderr
        );
    }
}
