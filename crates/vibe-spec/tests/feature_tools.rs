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

fn api(cwd: &Path) -> SpecApi {
    SpecApi::new(Runtime {
        cwd: cwd.to_owned(),
        env: BTreeMap::from([
            ("HOME".into(), cwd.as_os_str().to_owned()),
            ("PATH".into(), std::env::var_os("PATH").unwrap_or_default()),
            ("VIBE_STORE".into(), cwd.join("store").into_os_string()),
            ("LC_ALL".into(), "C".into()),
            ("GIT_CONFIG_NOSYSTEM".into(), "1".into()),
        ]),
    })
    .unwrap()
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
    let revision = String::from("0");
    let ops = [
        FeatureOp::Read {
            feature: "alpha".into(),
            path: "superpowers/plans/x.md".into(),
        },
        FeatureOp::Write {
            feature: "alpha".into(),
            path: "superpowers/plans/x.md".into(),
            content: String::new(),
            expected_revision: revision.clone(),
        },
        FeatureOp::Task {
            feature: "alpha".into(),
            id: "Task 1".into(),
            step: Some(1),
            done: true,
            expected_revision: revision.clone(),
        },
        FeatureOp::Check {
            feature: "alpha".into(),
        },
        FeatureOp::Close {
            feature: "alpha".into(),
            confirm: true,
            expected_revision: revision,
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
