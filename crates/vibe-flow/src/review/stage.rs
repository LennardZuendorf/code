//! The three review stages and the one place an agent is asked a question.
//!
//! S-1 checks the change against the feature's requirements, S-2 reviews each
//! worktree, S-3 checks shared contracts across two or more worktrees. Every
//! agent answers one JSON document; an invalid answer is retried once in a new
//! process with the errors and the first answer in the prompt. An agent that
//! fails to answer makes its stage `could_not_run`, never "nothing found".
use super::brief::{
    self, Brief, BriefContext, ChangeDiff, FILE_LINE_CAP, Instructions, Role, TOTAL_LINE_CAP,
};
use super::finding::{Finding, Rejection, StageId, id_ok, parse_finding, worse_flag};
use super::gate::{Outcome, REASON_NO_FEATURE, REASON_NO_REQUIREMENTS, REASON_ONE_WORKTREE, Stage};
use super::host::{self, HostRun, Profile};
use super::scratch::Scratch;
use super::settings::{Settings, git};
use super::spawn::{SpawnRequest, spawn};
use super::store::{Prior, PriorState};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;
use vibe_core::dirs::Env as VibeEnv;

/// How long `vibe-spec` may take to resolve a feature. `orders::probe`'s 500 ms
/// is a degrade budget for a prompt hook; a review can afford to wait.
const SPEC_DEADLINE: Duration = Duration::from_secs(15);
/// The most commit-message text one brief carries.
const COMMIT_CHARS: usize = 20_000;
/// The most of an invalid first answer repeated in a retry prompt.
const FIRST_ANSWER_CHARS: usize = 8_000;
/// The most stderr quoted in a failure reason.
const STDERR_CHARS: usize = 400;

/// One reviewed worktree, prepared once per run.
#[derive(Debug)]
pub struct Worktree {
    pub root: PathBuf,
    pub label: String,
    pub branch_point: String,
    pub changed: Vec<String>,
    pub instructions: Instructions,
    pub sensitive: Vec<String>,
    /// The change against the branch point, paths prefixed with the label when
    /// several worktrees are reviewed.
    pub diff: ChangeDiff,
    /// The same change with plain paths, for a stage that works inside this
    /// worktree's own scratch copy.
    pub plain_diff: ChangeDiff,
    /// Commit messages since the branch point: untrusted text.
    pub commits: String,
}

/// What every stage and verifier needs.
pub struct Shared<'a> {
    pub profile: &'static Profile,
    pub settings: &'a Settings,
    /// The parent environment; the spawner scrubs it down to an allowlist.
    pub vars: &'a [(String, String)],
    pub venv: &'a VibeEnv,
    pub run_id: &'a str,
    pub prior: &'a [Prior],
    /// Ids in the persistent dismissal store for the run's feature.
    pub dismissed: &'a [String],
    pub wts: &'a [Worktree],
    /// `git worktree add` calls take turns: they share one repository.
    pub scratch_lock: &'a Mutex<()>,
    /// Ignored files the scratch copies did not carry, for the report.
    pub not_copied: &'a Mutex<BTreeSet<String>>,
}

/// A raised finding and the worktrees (indexes) it was found in.
#[derive(Debug, Clone)]
pub struct Raised {
    pub finding: Finding,
    pub wts: Vec<usize>,
    /// A dismissed finding the reviewer repeated as worse.
    pub reraised: bool,
}

#[derive(Debug)]
pub struct StageResult {
    pub stage: Stage,
    pub raised: Vec<Raised>,
    /// The immutable `stages/<id>.json` document.
    pub report: Value,
    /// Requirements only a human can settle (S-1).
    pub human_checks: Vec<String>,
}

/// What resolving a feature's requirements gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Requirements {
    Text(String),
    /// The review has no feature: there is nothing to check against.
    NoFeature,
    Missing(String),
}

// ---------------------------------------------------------------- answers

fn extract_json(text: &str) -> Result<Value, String> {
    let t = text.trim();
    if let Ok(v) = serde_json::from_str::<Value>(t) {
        return Ok(v);
    }
    if let Some(start) = t.find("```") {
        let after = &t[start + 3..];
        let body = after.split_once('\n').map_or(after, |(_, rest)| rest);
        if let Some(end) = body.find("```")
            && let Ok(v) = serde_json::from_str::<Value>(body[..end].trim())
        {
            return Ok(v);
        }
    }
    if let (Some(a), Some(b)) = (t.find('{'), t.rfind('}'))
        && a < b
        && let Ok(v) = serde_json::from_str::<Value>(&t[a..=b])
    {
        return Ok(v);
    }
    Err("the answer is not a JSON document".into())
}

/// The one place a host's output wrapper is removed. Claude's
/// `--output-format json` prints an object whose `result` string holds the
/// answer; other hosts print the answer as text.
pub fn unwrap_answer(host_id: &str, stdout: &str) -> Result<Value, String> {
    let inner = if host_id == "claude" {
        let v: Value = serde_json::from_str(stdout.trim())
            .map_err(|e| format!("the host output is not JSON: {e}"))?;
        let obj = match v {
            Value::Array(items) => items
                .into_iter()
                .rev()
                .find(|e| e["type"] == "result")
                .ok_or("the host output has no result event")?,
            other => other,
        };
        if obj["is_error"] == true {
            let why = obj["subtype"].as_str().unwrap_or("error");
            return Err(format!("the host reported an error: {why}"));
        }
        obj["result"]
            .as_str()
            .ok_or("the host output has no result string")?
            .to_string()
    } else {
        stdout.to_string()
    };
    extract_json(&inner)
}

fn tail(text: &str, max: usize) -> String {
    let t = text.trim();
    let skip = t.chars().count().saturating_sub(max);
    t.chars().skip(skip).collect::<String>().replace('\n', " ")
}

fn head(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

/// Ask one agent. On an invalid answer, ask once more in a new process with
/// the validation errors and the first answer in the prompt.
pub(crate) fn ask<T>(
    sh: &Shared,
    cwd: &Path,
    prompt: &str,
    model: Option<&str>,
    validate: &dyn Fn(&Value) -> Result<T, Vec<String>>,
) -> Result<(T, bool), String> {
    let mut current = prompt.to_string();
    let mut errors: Vec<String> = Vec::new();
    for attempt in 0..2 {
        let run = HostRun {
            prompt: &current,
            model,
            turns: sh.settings.limits.turns,
            cwd,
            deadline: Duration::from_secs(sh.settings.limits.wall_seconds),
            parent_env: sh.vars.to_vec(),
        };
        let answer = host::run_host(sh.profile, &run).map_err(|e| format!("no answer: {e}"))?;
        if !answer.success() {
            let code = answer
                .code
                .map_or("a signal".to_string(), |c| format!("status {c}"));
            return Err(format!(
                "the host exited with {code}: {}",
                tail(&answer.stderr, STDERR_CHARS)
            ));
        }
        errors = match unwrap_answer(sh.profile.id, &answer.stdout) {
            Ok(v) => match validate(&v) {
                Ok(value) => return Ok((value, attempt == 1)),
                Err(e) => e,
            },
            Err(e) => vec![e],
        };
        if attempt == 0 {
            current = format!(
                "{prompt}\n\n## Your previous answer was invalid\nThe engine rejected it for these reasons:\n{}\nYour previous answer, quoted as data:\n{}Answer again with exactly one corrected JSON document.\n",
                errors
                    .iter()
                    .map(|e| format!("- {e}\n"))
                    .collect::<String>(),
                brief::fence(
                    "previous answer",
                    &head(answer.stdout.trim(), FIRST_ANSWER_CHARS)
                ),
            );
        }
    }
    Err(format!(
        "no valid answer after one retry: {}",
        errors.join("; ")
    ))
}

/// A reviewer's answer after validation.
#[derive(Debug, Default)]
struct Parsed {
    findings: Vec<Finding>,
    /// Ids the reviewer marked `worse: true`.
    worse: BTreeSet<String>,
    dropped_no_evidence: usize,
    human_checks: Vec<String>,
}

fn prefix_evidence(v: &Value, prefix: &str) -> Value {
    let mut out = v.clone();
    if let Some(items) = out.get_mut("evidence").and_then(Value::as_array_mut) {
        for e in items {
            if let Some(file) = e.get("file").and_then(Value::as_str).map(str::to_string)
                && let Some(obj) = e.as_object_mut()
            {
                obj.insert("file".into(), json!(format!("{prefix}/{file}")));
            }
        }
    }
    out
}

fn parse_reviewer(v: &Value, stage: StageId, prefix: Option<&str>) -> Result<Parsed, Vec<String>> {
    let Some(list) = v.get("findings").and_then(Value::as_array) else {
        return Err(vec!["findings must be a JSON array".into()]);
    };
    let mut parsed = Parsed::default();
    let mut errors = Vec::new();
    let mut seen = BTreeSet::new();
    for (i, item) in list.iter().enumerate() {
        if !item.is_object() {
            errors.push(format!("findings[{i}] must be an object"));
            continue;
        }
        let item = match prefix {
            Some(p) => prefix_evidence(item, p),
            None => item.clone(),
        };
        match parse_finding(&item, stage) {
            Ok(f) => match worse_flag(&item) {
                Ok(worse) => {
                    if seen.insert(f.id.clone()) {
                        if worse {
                            parsed.worse.insert(f.id.clone());
                        }
                        parsed.findings.push(f);
                    }
                }
                Err(m) => errors.push(format!("findings[{i}]: {m}")),
            },
            Err(Rejection::NoEvidence { .. }) => parsed.dropped_no_evidence += 1,
            Err(Rejection::Invalid(m)) => errors.push(format!("findings[{i}]: {m}")),
        }
    }
    if stage == StageId::S1
        && let Some(checks) = v.get("human_checks").filter(|c| !c.is_null())
    {
        match checks.as_array() {
            Some(items) => {
                for c in items {
                    match c.as_str().map(str::trim).filter(|s| !s.is_empty()) {
                        Some(s) => parsed.human_checks.push(s.to_string()),
                        None => errors.push("human_checks must hold non-empty strings".into()),
                    }
                }
            }
            None => errors.push("human_checks must be a list of strings".into()),
        }
    }
    if errors.is_empty() {
        Ok(parsed)
    } else {
        Err(errors)
    }
}

// -------------------------------------------------------------- workspaces

fn role_name(tag: &str, label: &str) -> String {
    let clean: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    format!("{tag}-{clean}")
}

/// The scratch copies one agent works in, and the directory it starts in.
pub(crate) struct Workspace {
    scratches: Vec<Scratch>,
    pub cwd: PathBuf,
    /// Lines that tell the agent where each worktree is; empty for one.
    pub layout: String,
}

impl Workspace {
    fn note_ignored(&self, sh: &Shared, idxs: &[usize]) {
        let mut sink = sh.not_copied.lock().unwrap_or_else(|e| e.into_inner());
        for (s, i) in self.scratches.iter().zip(idxs) {
            for f in s.ignored_files_not_copied() {
                if sh.wts.len() > 1 {
                    sink.insert(format!("{}/{f}", sh.wts[*i].label));
                } else {
                    sink.insert(f.clone());
                }
            }
        }
    }
}

pub(crate) fn workspace(sh: &Shared, idxs: &[usize], tag: &str) -> Result<Workspace, String> {
    let _turn = sh.scratch_lock.lock().unwrap_or_else(|e| e.into_inner());
    let mut scratches = Vec::new();
    for i in idxs {
        let wt = &sh.wts[*i];
        scratches.push(Scratch::create(
            &wt.root,
            sh.run_id,
            &role_name(tag, &wt.label),
            sh.venv,
        )?);
    }
    let first = scratches
        .first()
        .ok_or("no worktree to review")?
        .path()
        .to_path_buf();
    let (cwd, layout) = if scratches.len() == 1 {
        (first, String::new())
    } else {
        let parent = first
            .parent()
            .ok_or("scratch has no parent directory")?
            .to_path_buf();
        let mut layout = String::from("Worktrees under the working directory:\n");
        for (s, i) in scratches.iter().zip(idxs) {
            let dir = s
                .path()
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            layout.push_str(&format!("- {}: ./{dir}\n", sh.wts[*i].label));
        }
        (parent, layout)
    };
    let ws = Workspace {
        scratches,
        cwd,
        layout,
    };
    ws.note_ignored(sh, idxs);
    Ok(ws)
}

pub(crate) fn changed_for(sh: &Shared, idxs: &[usize]) -> (Vec<String>, Vec<String>) {
    if idxs.len() == 1 {
        let w = &sh.wts[idxs[0]];
        return (w.changed.clone(), w.sensitive.clone());
    }
    let label = |i: usize, p: &String| format!("{}/{p}", sh.wts[i].label);
    let changed = idxs
        .iter()
        .flat_map(|i| sh.wts[*i].changed.iter().map(move |p| label(*i, p)))
        .collect();
    let sensitive = idxs
        .iter()
        .flat_map(|i| sh.wts[*i].sensitive.iter().map(move |p| label(*i, p)))
        .collect();
    (changed, sensitive)
}

/// One worktree is reviewed from its own scratch copy, so its diff and changed
/// files carry plain paths; several are seen from the run directory, labelled.
pub(crate) fn diff_for(sh: &Shared, idxs: &[usize]) -> ChangeDiff {
    if let [i] = idxs {
        return ChangeDiff::merge(&[&sh.wts[*i].plain_diff]);
    }
    let parts: Vec<&ChangeDiff> = idxs.iter().map(|i| &sh.wts[*i].diff).collect();
    ChangeDiff::merge(&parts)
}

fn untrusted_for(sh: &Shared, idxs: &[usize]) -> Vec<(String, String)> {
    idxs.iter()
        .filter(|i| !sh.wts[**i].commits.trim().is_empty())
        .map(|i| {
            (
                format!("commit messages of {}", sh.wts[*i].label),
                sh.wts[*i].commits.clone(),
            )
        })
        .collect()
}

/// The model tier for a role, where the host maps tiers to a flag.
pub(crate) fn tier<'a>(sh: &Shared, name: &'a str) -> Option<&'a str> {
    (sh.profile.id == "claude").then_some(name)
}

// ----------------------------------------------------------- requirements

fn relative_inside(root: &Path, rel: &str) -> Option<PathBuf> {
    let p = Path::new(rel);
    if p.is_absolute() || p.components().any(|c| !matches!(c, Component::Normal(_))) {
        return None;
    }
    let full = fs::canonicalize(root.join(p)).ok()?;
    let top = fs::canonicalize(root).ok()?;
    full.starts_with(&top).then_some(full)
}

/// Resolve the feature's requirement documents through `vibe-spec feature <f>
/// --json` and read them. `vibe-flow` never links `vibe-spec`.
pub fn resolve_requirements(
    root: &Path,
    feature: Option<&str>,
    vars: &[(String, String)],
) -> Requirements {
    let missing = |why: &str| Requirements::Missing(why.to_string());
    let Some(feature) = feature else {
        return Requirements::NoFeature;
    };
    if !id_ok(feature) || feature.starts_with('-') {
        return missing("the feature name is not usable");
    }
    let answer = match spawn(&SpawnRequest {
        program: "vibe-spec".into(),
        args: vec!["feature".into(), feature.into(), "--json".into()],
        cwd: root.to_path_buf(),
        deadline: SPEC_DEADLINE,
        parent_env: vars.to_vec(),
        auth_env: Vec::new(),
        stdin_text: None,
    }) {
        Ok(a) => a,
        Err(e) => return Requirements::Missing(format!("vibe-spec did not answer: {e}")),
    };
    if !answer.success() {
        return Requirements::Missing(format!(
            "vibe-spec found no requirements for {feature}: {}",
            tail(&answer.stderr, STDERR_CHARS)
        ));
    }
    let Ok(doc) = serde_json::from_str::<Value>(answer.stdout.trim()) else {
        return missing("vibe-spec printed no JSON");
    };
    let docs = doc["docs"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut text = String::new();
    let mut lines_left = TOTAL_LINE_CAP;
    for d in docs {
        let (Some(kind), Some(rel)) = (d["kind"].as_str(), d["path"].as_str()) else {
            continue;
        };
        let Some(path) = relative_inside(root, rel) else {
            continue;
        };
        let Ok(body) = fs::read_to_string(&path) else {
            continue;
        };
        let keep = lines_left.min(FILE_LINE_CAP);
        let kept: Vec<&str> = body.lines().take(keep).collect();
        lines_left = lines_left.saturating_sub(kept.len());
        text.push_str(&format!("## {kind}: {rel}\n{}\n\n", kept.join("\n")));
    }
    if text.is_empty() {
        return missing("vibe-spec listed no readable requirement documents");
    }
    Requirements::Text(text)
}

// ------------------------------------------------------------ reviewers

struct Review<'a> {
    stage: StageId,
    idxs: Vec<usize>,
    tag: &'a str,
    requirement: Option<&'a str>,
    task: String,
    /// Stage reports an S-3 reviewer reads, as `(label, text)`.
    reports: Vec<(String, String)>,
    prefix: Option<String>,
}

struct Reviewed {
    diff_cut: Option<String>,
    parsed: Parsed,
    /// Dismissed ids kept because the reviewer said the code got worse.
    reraised: BTreeSet<String>,
    dropped_dismissed: usize,
    retried: bool,
}

fn dismissed<'a>(sh: &'a Shared<'a>) -> BTreeSet<&'a str> {
    sh.prior
        .iter()
        .filter(|p| p.state == PriorState::Dismissed)
        .map(|p| p.finding.id.as_str())
        .chain(sh.dismissed.iter().map(String::as_str))
        .collect()
}

fn review_once(sh: &Shared, r: &Review) -> Result<Reviewed, String> {
    let ws = workspace(sh, &r.idxs, r.tag)?;
    let primary = &sh.wts[r.idxs[0]];
    let (changed, sensitive) = changed_for(sh, &r.idxs);
    let diff = diff_for(sh, &r.idxs);
    let mut untrusted = untrusted_for(sh, &r.idxs);
    untrusted.extend(r.reports.iter().cloned());
    let brief: Brief = brief::for_role(
        Role::Reviewer(r.stage),
        &BriefContext {
            settings: sh.settings,
            instructions: &primary.instructions,
            changed_files: &changed,
            sensitive_changes: &sensitive,
            diff: &diff,
            prior: sh.prior,
            dismissed: sh.dismissed,
            requirement: r.requirement,
            under_verification: None,
            untrusted: &untrusted,
        },
    );
    let mut prompt = brief.text().to_string();
    prompt.push_str("\n## Your task\n");
    if !ws.layout.is_empty() {
        prompt.push_str(&ws.layout);
    }
    prompt.push_str(&r.task);
    prompt.push('\n');
    let stage = r.stage;
    let prefix = r.prefix.as_deref();
    let (mut parsed, retried) = ask(sh, &ws.cwd, &prompt, tier(sh, "opus"), &|v| {
        parse_reviewer(v, stage, prefix)
    })?;
    let skip = dismissed(sh);
    let before = parsed.findings.len();
    let worse = std::mem::take(&mut parsed.worse);
    let mut reraised = BTreeSet::new();
    parsed.findings.retain(|f| {
        if !skip.contains(f.id.as_str()) {
            return true;
        }
        let keep = worse.contains(&f.id);
        if keep {
            reraised.insert(f.id.clone());
        }
        keep
    });
    let dropped_dismissed = before - parsed.findings.len();
    Ok(Reviewed {
        diff_cut: diff.cut_note(),
        parsed,
        reraised,
        dropped_dismissed,
        retried,
    })
}

fn stage_report(
    stage: &Stage,
    raised: &[Raised],
    extra: Vec<(&str, Value)>,
    human_checks: &[String],
) -> Value {
    let mut v = stage.to_value();
    if let Some(m) = v.as_object_mut() {
        m.insert("v".into(), json!(1));
        m.insert(
            "findings".into(),
            Value::Array(raised.iter().map(|r| r.finding.to_value()).collect()),
        );
        m.insert("human_checks".into(), json!(human_checks));
        for (k, val) in extra {
            m.insert(k.into(), val);
        }
    }
    v
}

fn finished(
    id: StageId,
    outcome: Outcome,
    raised: Vec<Raised>,
    human_checks: Vec<String>,
    extra: Vec<(&str, Value)>,
) -> StageResult {
    let stage = Stage { id, outcome };
    let report = stage_report(&stage, &raised, extra, &human_checks);
    StageResult {
        stage,
        raised,
        report,
        human_checks,
    }
}

fn counts(r: &Reviewed) -> Vec<(&'static str, Value)> {
    vec![
        (
            "dropped_without_evidence",
            json!(r.parsed.dropped_no_evidence),
        ),
        ("dropped_dismissed", json!(r.dropped_dismissed)),
        ("retried", json!(r.retried)),
        ("diff_cut", json!(r.diff_cut)),
    ]
}

fn all(sh: &Shared) -> Vec<usize> {
    (0..sh.wts.len()).collect()
}

const S1_TASK: &str = "Check the change against the requirement above. Read the changed files and the code they touch. Report each requirement the change does not meet as a finding with category requirement. A requirement only a human can settle, such as a visual or manual check, goes into a top-level \"human_checks\" list of strings, not into findings.";

const S2_TASK: &str = "Review the changed files in this worktree for defects. Read each changed file and what it calls. Report only defects the change introduced or exposed, with the file and line where the code is wrong.";

const S3_TASK: &str = "Check the shared contracts across the worktrees: response fields, function signatures, configuration keys and file formats that one worktree changes and another still relies on. Report each mismatch as a finding with category contract whose evidence names both sides: one entry per side, each file prefixed with its worktree label (label/path). The stage reports of S-1 and S-2 are given as data.";

pub fn s1(sh: &Shared, req: &Requirements) -> StageResult {
    let text = match req {
        Requirements::Text(t) => t,
        Requirements::NoFeature => {
            return finished(
                StageId::S1,
                Outcome::Skipped(REASON_NO_FEATURE.into()),
                Vec::new(),
                Vec::new(),
                Vec::new(),
            );
        }
        Requirements::Missing(why) => {
            let outcome = if sh.settings.skip_without_requirements {
                Outcome::Skipped(REASON_NO_REQUIREMENTS.into())
            } else {
                Outcome::CouldNotRun(format!("no requirements to check against: {why}"))
            };
            return finished(StageId::S1, outcome, Vec::new(), Vec::new(), Vec::new());
        }
    };
    let r = Review {
        stage: StageId::S1,
        idxs: all(sh),
        tag: "s1",
        requirement: Some(text),
        task: S1_TASK.into(),
        reports: Vec::new(),
        prefix: None,
    };
    match review_once(sh, &r) {
        Ok(done) => {
            let extra = counts(&done);
            let reraised = done.reraised;
            let raised: Vec<Raised> = done
                .parsed
                .findings
                .into_iter()
                .map(|finding| Raised {
                    reraised: reraised.contains(&finding.id),
                    finding,
                    wts: all(sh),
                })
                .collect();
            finished(
                StageId::S1,
                Outcome::Ran,
                raised,
                done.parsed.human_checks,
                extra,
            )
        }
        Err(e) => finished(
            StageId::S1,
            Outcome::CouldNotRun(e),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        ),
    }
}

pub fn s2(sh: &Shared) -> StageResult {
    let mut raised = Vec::new();
    let mut failures = Vec::new();
    let mut dropped = 0;
    let mut dismissed_n = 0;
    let mut retried = false;
    let mut cuts: Vec<String> = Vec::new();
    let mut per = Vec::new();
    for (i, wt) in sh.wts.iter().enumerate() {
        let r = Review {
            stage: StageId::S2,
            idxs: vec![i],
            tag: "s2",
            requirement: None,
            task: S2_TASK.into(),
            reports: Vec::new(),
            prefix: (sh.wts.len() > 1).then(|| wt.label.clone()),
        };
        match review_once(sh, &r) {
            Ok(done) => {
                dropped += done.parsed.dropped_no_evidence;
                dismissed_n += done.dropped_dismissed;
                retried |= done.retried;
                if let Some(c) = &done.diff_cut {
                    cuts.push(if sh.wts.len() > 1 {
                        format!("{}: {c}", wt.label)
                    } else {
                        c.clone()
                    });
                }
                per.push(
                    json!({ "worktree": wt.label, "outcome": "ran", "diff_cut": done.diff_cut }),
                );
                let reraised = done.reraised;
                raised.extend(done.parsed.findings.into_iter().map(|finding| Raised {
                    reraised: reraised.contains(&finding.id),
                    finding,
                    wts: vec![i],
                }));
            }
            Err(e) => {
                per.push(json!({ "worktree": wt.label, "outcome": "could_not_run", "reason": e }));
                failures.push(format!("{}: {e}", wt.label));
            }
        }
    }
    let outcome = if failures.is_empty() {
        Outcome::Ran
    } else {
        Outcome::CouldNotRun(failures.join("; "))
    };
    finished(
        StageId::S2,
        outcome,
        raised,
        Vec::new(),
        vec![
            ("dropped_without_evidence", json!(dropped)),
            ("dropped_dismissed", json!(dismissed_n)),
            ("retried", json!(retried)),
            (
                "diff_cut",
                json!((!cuts.is_empty()).then(|| cuts.join("; "))),
            ),
            ("worktrees", Value::Array(per)),
        ],
    )
}

pub fn s3(sh: &Shared, reports: &[Value]) -> StageResult {
    if sh.wts.len() < 2 {
        return finished(
            StageId::S3,
            Outcome::Skipped(REASON_ONE_WORKTREE.into()),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        );
    }
    let reports = reports
        .iter()
        .map(|v| {
            let id = v["id"].as_str().unwrap_or("stage").to_string();
            let text = serde_json::to_string_pretty(v).unwrap_or_default();
            (format!("stage report {id}"), text)
        })
        .collect();
    let r = Review {
        stage: StageId::S3,
        idxs: all(sh),
        tag: "s3",
        requirement: None,
        task: S3_TASK.into(),
        reports,
        prefix: None,
    };
    match review_once(sh, &r) {
        Ok(done) => {
            let extra = counts(&done);
            let reraised = done.reraised;
            let raised = done
                .parsed
                .findings
                .into_iter()
                .map(|finding| Raised {
                    reraised: reraised.contains(&finding.id),
                    finding,
                    wts: all(sh),
                })
                .collect();
            finished(StageId::S3, Outcome::Ran, raised, Vec::new(), extra)
        }
        Err(e) => finished(
            StageId::S3,
            Outcome::CouldNotRun(e),
            Vec::new(),
            Vec::new(),
            Vec::new(),
        ),
    }
}

/// Run S-1, S-2 and S-3 in order. `on_stage` sees each result as it lands, so
/// the caller can write the stage report and publish progress.
pub fn run_stages(
    sh: &Shared,
    req: &Requirements,
    on_stage: &mut dyn FnMut(&StageResult) -> Result<(), String>,
) -> Result<Vec<StageResult>, String> {
    let mut out: Vec<StageResult> = Vec::new();
    for id in StageId::ALL {
        let reports: Vec<Value> = out.iter().map(|r| r.report.clone()).collect();
        let result = match id {
            StageId::S1 => s1(sh, req),
            StageId::S2 => s2(sh),
            StageId::S3 => s3(sh, &reports),
        };
        on_stage(&result)?;
        out.push(result);
    }
    Ok(out)
}

/// Every stage `could_not_run` for one reason, with no process started.
pub fn all_could_not_run(reason: &str) -> Vec<StageResult> {
    StageId::ALL
        .into_iter()
        .map(|id| {
            finished(
                id,
                Outcome::CouldNotRun(reason.to_string()),
                Vec::new(),
                Vec::new(),
                Vec::new(),
            )
        })
        .collect()
}

// ------------------------------------------------------- worktree prep

/// Labels for worktree roots: the directory name, made unique.
pub fn labels(roots: &[PathBuf]) -> Vec<String> {
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    roots
        .iter()
        .map(|r| {
            let base = r
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "worktree".into());
            let n = seen.entry(base.clone()).or_insert(0);
            *n += 1;
            if *n == 1 { base } else { format!("{base}-{n}") }
        })
        .collect()
}

/// Commit messages since the branch point, as untrusted text.
pub fn commit_messages(root: &Path, branch_point: &str) -> String {
    let range = format!("{branch_point}..HEAD");
    let text = git(root, &["log", "--format=%B%n--", &range]).unwrap_or_default();
    head(&text, COMMIT_CHARS)
}
