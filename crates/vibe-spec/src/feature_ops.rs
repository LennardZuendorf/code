//! The `spec_feature` op set over the typed API: `status` today, the other
//! ops as their tasks land. Every op resolves one feature name through
//! `query::feature_data` (`Lookup` refusals and miss), so the CLI, MCP and
//! typed callers cannot disagree on routing.
use std::collections::BTreeSet;

use serde_json::{Value, json};

use crate::documents::Files;
use crate::query::{self, FALLBACK_DOCS};
use crate::root::FeatureLayer;
use crate::tasks::{Form, tasks};
use crate::text::is_date;
use crate::{ContextSelector, SpecApi, SpecContext, SpecError, SpecResponse, StorageMode};

/// One `spec_feature` operation.
#[derive(Clone, Debug)]
pub enum FeatureOp {
    /// No name: list features. A name: that feature with its task rows.
    Status {
        feature: Option<String>,
    },
    Read {
        feature: String,
        path: String,
    },
    Write {
        feature: String,
        path: String,
        content: String,
        expected_revision: String,
    },
    Task {
        feature: String,
        id: String,
        step: Option<usize>,
        done: bool,
        expected_revision: String,
    },
    Check {
        feature: String,
    },
    Close {
        feature: String,
        confirm: bool,
        expected_revision: String,
    },
}

#[derive(Clone, Debug)]
pub struct FeatureOpRequest {
    pub selector: ContextSelector,
    pub op: FeatureOp,
}

/// One resolved feature: its status entry and its task rows.
struct Resolved {
    entry: Value,
    rows: Vec<Value>,
}

impl SpecApi {
    pub(crate) fn feature_op(&self, request: FeatureOpRequest) -> Result<SpecResponse, SpecError> {
        match request.op {
            FeatureOp::Status { feature } => self.feature_status(&request.selector, feature),
            _ => Err(SpecError::new(
                "unsupported_op",
                "this feature op is not available yet",
            )),
        }
    }

    fn feature_status(
        &self,
        selector: &ContextSelector,
        feature: Option<String>,
    ) -> Result<SpecResponse, SpecError> {
        self.read_domain(selector, |context, files| {
            let layer = self.feature_layer(context, selector)?;
            let project = self.project_dir(context, selector)?;
            let mut data = header(context);
            match feature.as_deref() {
                Some(name) => {
                    let found = resolve(files, name, layer, project.as_deref())?;
                    data["features"] = json!([found.entry]);
                    data["rows"] = Value::Array(found.rows);
                }
                None => {
                    // One unreadable name must not hide the others: it is listed with its code.
                    let features: Vec<Value> = names(files)
                        .into_iter()
                        .map(
                            |name| match resolve(files, &name, layer, project.as_deref()) {
                                Ok(found) => found.entry,
                                Err(e) => json!({"feature": name, "error": e.code}),
                            },
                        )
                        .collect();
                    data["features"] = Value::Array(features);
                }
            }
            Ok(data)
        })
    }
}

/// `{v, store, anchor, branch}`: where the op landed, on every result.
fn header(context: &SpecContext) -> Value {
    json!({
        "v": 1,
        "store": match context.mode {
            StorageMode::RepoFirst => "repo",
            StorageMode::GlobalFirst => "global",
        },
        "anchor": context.spec_root.to_string_lossy(),
        "branch": context.code_ref,
    })
}

/// Feature names the listing shows: `YYYY-MM-DD-<f>.md` plans under the
/// superpowers tree and `features/<f>/` folders holding a fallback doc.
fn names(files: &Files) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for path in files.keys() {
        if let Some(rest) = path.strip_prefix("superpowers/plans/") {
            let Some(stem) = rest.strip_suffix(".md").filter(|s| !s.contains('/')) else {
                continue;
            };
            let b = stem.as_bytes();
            if b.len() > 11 && is_date(&b[..10]) && b[10] == b'-' && query::valid_name(&stem[11..])
            {
                out.insert(stem[11..].to_owned());
            }
        } else if let Some((name, doc)) = path
            .strip_prefix("spec/features/")
            .and_then(|rest| rest.split_once('/'))
            && query::valid_name(name)
            && FALLBACK_DOCS
                .iter()
                .any(|kind| doc.strip_suffix(".md") == Some(kind))
        {
            out.insert(name.to_owned());
        }
    }
    out
}

/// Resolve `name` through `feature_data` (invalid name, ambiguity, openspec,
/// layer and miss refusals) and read its plan.
fn resolve(
    files: &Files,
    name: &str,
    layer: Option<FeatureLayer>,
    project: Option<&std::path::Path>,
) -> Result<Resolved, SpecError> {
    let found = query::feature_data(files, name, layer, project)?;
    let docs = found["docs"].as_array().map_or(&[][..], Vec::as_slice);
    let mut source: Vec<(String, String)> = docs
        .iter()
        .filter_map(|d| d["path"].as_str())
        .map(|path| {
            let bytes = files.get(path).map_or(&[][..], Vec::as_slice);
            (path.to_owned(), vibe_core::markers::hash_bytes(bytes))
        })
        .collect();
    source.sort();
    let plan = docs
        .iter()
        .find(|d| d["kind"] == "plan")
        .and_then(|d| d["path"].as_str());
    let rows = match plan.and_then(|p| files.get(p).map(|t| (p, t))) {
        Some((path, text)) => plan_rows(path, text, name),
        None => Vec::new(),
    };
    let done: usize = rows.iter().map(|r| r.1).sum();
    let total: usize = rows.iter().map(|r| r.2).sum();
    let digest = vibe_core::markers::hash_bytes(
        source
            .iter()
            .map(|(p, r)| format!("{p}\0{r}"))
            .collect::<Vec<_>>()
            .join("\n")
            .as_bytes(),
    );
    Ok(Resolved {
        entry: json!({
            "feature": name,
            "backend": "superpowers",
            "layer": found["layer"],
            "source": source.iter().map(|(p, r)| json!({"path": p, "revision": r})).collect::<Vec<_>>(),
            "done": done,
            "total": total,
            "digest": digest,
        }),
        rows: rows.into_iter().map(|r| r.0).collect(),
    })
}

/// Task rows of a plan as `(json, done, total)`. A superpowers plan reads
/// `### Task <n>` headings; a fallback plan reads the `| Unit | Status |`
/// table (no boxes: a `done` cell counts 1/1, any other 0/1) or, without a
/// table, `### <f>/<n>` headings. Counts are `- [x]`/`- [ ]` boxes.
fn plan_rows(path: &str, text: &[u8], name: &str) -> Vec<(Value, usize, usize)> {
    let table = if path.starts_with("superpowers/") {
        Vec::new()
    } else {
        query::table_rows(text)
    };
    if !table.is_empty() {
        return table
            .into_iter()
            .map(|r| {
                let done = usize::from(r.status == "done");
                (row(&r.id, &r.status, r.title.as_deref(), done, 1), done, 1)
            })
            .collect();
    }
    let form = if path.starts_with("superpowers/") {
        Form::Task
    } else {
        Form::Unit
    };
    tasks(text, form, name)
        .into_iter()
        .map(|t| {
            (
                row(&t.id, t.status, t.title.as_deref(), t.done, t.total),
                t.done,
                t.total,
            )
        })
        .collect()
}

fn row(id: &str, status: &str, title: Option<&str>, done: usize, total: usize) -> Value {
    let mut v = json!({"id": id, "status": status, "done": done, "total": total});
    if let Some(title) = title {
        v["title"] = json!(title);
    }
    v
}
